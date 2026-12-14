//! One device's copy of the synced values, and the sync step.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::hlc::{Clock, Hlc, valid_device};
use super::segment::{self, Change, ParseError, Segment, change_line, escape, parse_change, unescape};
use super::store::{Store, StoreError};

const DEVICES: &str = "devices";

/// A value as this device knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    change: Change,
    /// Made here and not yet written to the store.
    pending: bool,
    /// Brought in by [`Replica::import`]: loses to any newer change, even while unsent.
    imported: bool,
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Files read and applied.
    pub read: usize,
    /// Changes written.
    pub written: usize,
    /// Files that weren't complete or downloaded yet; they are read on a later sync.
    pub waiting: usize,
    /// Another device uses a newer app version; its files are skipped until this app updates.
    pub newer_app: bool,
    /// Devices that have written to the store, this one included.
    pub devices: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncError {
    /// The folder holds a different library than before, or none any more (the user picked
    /// another folder, or it was emptied). Sync stays paused until the user decides.
    LibraryChanged,
    Store(StoreError),
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SyncError::LibraryChanged => write!(f, "The sync folder holds a different library"),
            SyncError::Store(e) => write!(f, "Sync storage: {e}"),
        }
    }
}

impl From<StoreError> for SyncError {
    fn from(e: StoreError) -> Self {
        SyncError::Store(e)
    }
}

/// Mistakes the simulator puts back on purpose, to show that it would catch them.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Bugs {
    pub keep_local_without_new_stamp: bool,
    pub forget_changes_when_write_fails: bool,
    pub delete_before_summary: bool,
    pub accept_incomplete_files: bool,
    pub compact_without_reading_own_files: bool,
}

/// This device's synced values. The platform keeps it with [`save`](Replica::save) after every
/// change and every sync, and restores it with [`load`](Replica::load).
#[derive(Clone, Debug)]
pub struct Replica {
    device: String,
    clock: Clock,
    entries: BTreeMap<String, Entry>,
    /// Number for this device's next file.
    seq: u64,
    /// Files already applied.
    seen: BTreeSet<String>,
    /// This device has a file in the store.
    joined: bool,
    /// The last listing showed this device's folder (for counting devices).
    listed_self: bool,
    #[cfg(test)]
    pub(crate) bugs: Bugs,
}

impl Replica {
    /// A new, empty replica. `device` is this installation's own name (a random UUID in
    /// lowercase), never shared with another device.
    pub fn new(device: &str) -> Option<Replica> {
        valid_device(device).then(|| Replica {
            device: device.to_string(),
            clock: Clock::new(device),
            entries: BTreeMap::new(),
            seq: 1,
            seen: BTreeSet::new(),
            joined: false,
            listed_self: false,
            #[cfg(test)]
            bugs: Bugs::default(),
        })
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    /// True if the key has a value or was deleted.
    pub fn has_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).and_then(|e| e.change.value.as_deref())
    }

    /// Every value, by key.
    pub fn values(&self) -> BTreeMap<String, String> {
        self.entries.iter().filter_map(|(k, e)| e.change.value.clone().map(|v| (k.clone(), v))).collect()
    }

    /// Values whose keys start with `prefix`, by key.
    pub fn values_with_prefix(&self, prefix: &str) -> BTreeMap<String, String> {
        self.entries
            .range(prefix.to_string()..)
            .take_while(|(k, _)| k.starts_with(prefix))
            .filter_map(|(k, e)| e.change.value.clone().map(|v| (k.clone(), v)))
            .collect()
    }

    /// Changes made here and not yet written to the store.
    pub fn pending(&self) -> usize {
        self.entries.values().filter(|e| e.pending).count()
    }

    /// Set a value. `now` is the device's time in milliseconds. False if the key or value is
    /// too long or the key empty.
    pub fn set(&mut self, key: &str, value: &str, now: u64) -> bool {
        self.edit(key, Some(value.to_string()), now)
    }

    /// Delete a value. Nothing of the old value is kept.
    pub fn delete(&mut self, key: &str, now: u64) -> bool {
        self.edit(key, None, now)
    }

    fn edit(&mut self, key: &str, value: Option<String>, now: u64) -> bool {
        if !segment::valid_change(key, value.as_deref()) {
            return false;
        }
        let base = self.entries.get(key).map(|e| e.change.hlc.clone());
        let hlc = self.clock.tick(now);
        self.entries.insert(key.to_string(), Entry { change: Change { hlc, base, key: key.to_string(), value }, pending: true, imported: false });
        true
    }

    /// Bring in a value the app had before sync was on, if no device has one for this key.
    /// It keeps `time` (when it was really made; 0 if unknown), so any newer change from another
    /// device wins, unlike a normal edit.
    pub fn import(&mut self, key: &str, value: &str, time: u64) -> bool {
        if self.entries.contains_key(key) || !segment::valid_change(key, Some(value)) {
            return false;
        }
        let hlc = Hlc { wall: time, counter: 0, device: self.device.clone() };
        self.entries.insert(key.to_string(), Entry { change: Change { hlc, base: None, key: key.to_string(), value: Some(value.to_string()) }, pending: true, imported: true });
        true
    }

    /// Read what the other devices wrote, then write this device's new changes.
    pub fn sync(&mut self, store: &dyn Store, now: u64) -> Result<Report, SyncError> {
        self.check_library(store)?;
        let mut report = Report::default();
        self.listed_self = false;
        self.pull(store, now, &mut report)?;
        let listed_self = self.listed_self;
        report.written = self.push(store)?;
        if !listed_self && self.joined {
            report.devices += 1; // this device's first file was just written
        }
        Ok(report)
    }

    /// Once this device has written a file, its folder must still hold one. If it doesn't, the
    /// app now points at another library or the folder was emptied: pause instead of mixing.
    fn check_library(&mut self, store: &dyn Store) -> Result<(), SyncError> {
        if self.joined && !store.list(&format!("{DEVICES}/{}", self.device))?.iter().any(|n| is_segment_name(n)) {
            return Err(SyncError::LibraryChanged);
        }
        Ok(())
    }

    /// After [`SyncError::LibraryChanged`], when the user chooses to sync with the folder as it is
    /// now: this device's values are written there again and merged with what's there.
    pub fn join_library(&mut self) {
        self.joined = false;
        self.seen.clear();
        for e in self.entries.values_mut() {
            if e.change.hlc.device == self.device {
                e.pending = true;
            }
        }
    }

    fn pull(&mut self, store: &dyn Store, now: u64, report: &mut Report) -> Result<(), SyncError> {
        for device in store.list(DEVICES)? {
            if !valid_device(&device) {
                continue;
            }
            report.devices += 1;
            self.listed_self |= device == self.device;
            let dir = format!("{DEVICES}/{device}");
            let names = store.list(&dir)?;
            // Forget files that are gone (replaced by a summary), so this list doesn't grow.
            let prefix = format!("{dir}/");
            self.seen.retain(|p| !p.starts_with(&prefix) || names.iter().any(|n| p[prefix.len()..] == **n));
            for name in names {
                if !is_segment_name(&name) {
                    continue;
                }
                let path = format!("{dir}/{name}");
                if self.seen.contains(&path) {
                    continue;
                }
                let bytes = match store.read(&path) {
                    Ok(b) => b,
                    Err(StoreError::NotFound | StoreError::NotReady) => {
                        report.waiting += 1;
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                };
                match segment::parse(&bytes) {
                    Ok(seg) if seg.device == device => {
                        for c in seg.changes {
                            self.apply(c, now);
                        }
                        self.seen.insert(path);
                        report.read += 1;
                    }
                    // Someone else's file in this device's folder: never applied.
                    Ok(_) | Err(ParseError::Invalid(_)) => {
                        self.seen.insert(path);
                    }
                    Err(ParseError::Newer(_)) => report.newer_app = true,
                    Err(ParseError::Incomplete) => {
                        #[cfg(test)]
                        if self.bugs.accept_incomplete_files {
                            self.seen.insert(path);
                        }
                        report.waiting += 1;
                    }
                }
            }
        }
        Ok(())
    }

    /// The newest change wins. One exception keeps a device's own unsent edit: if the incoming
    /// change was made without knowing it, the edit is kept and stamped anew, so that it also
    /// wins on every other device once written.
    fn apply(&mut self, incoming: Change, now: u64) {
        self.clock.observe(&incoming.hlc);
        let Some(local) = self.entries.get_mut(&incoming.key) else {
            self.entries.insert(incoming.key.clone(), Entry { change: incoming, pending: false, imported: false });
            return;
        };
        if order(&incoming) <= order(&local.change) {
            return;
        }
        let knew_local = incoming.base.as_ref().is_some_and(|b| *b >= local.change.hlc);
        if local.pending && !knew_local && !local.imported {
            #[cfg(test)]
            if self.bugs.keep_local_without_new_stamp {
                return;
            }
            local.change.base = Some(incoming.hlc.clone());
            local.change.hlc = self.clock.tick(now);
        } else {
            *local = Entry { change: incoming, pending: false, imported: false };
        }
    }

    fn push(&mut self, store: &dyn Store) -> Result<usize, SyncError> {
        let changes: Vec<Change> = self.entries.values().filter(|e| e.pending).map(|e| e.change.clone()).collect();
        // The first sync writes a file even with nothing to say, so this device has one there.
        if changes.is_empty() && self.joined {
            return Ok(0);
        }
        let n = changes.len();
        self.write_own(store, changes)?;
        Ok(n)
    }

    /// Write a new file of this device's, under a name never used before. Marks its changes
    /// as written once the store confirms; if the outcome is unknown they stay pending and go
    /// out again with the next file (copies are harmless).
    fn write_own(&mut self, store: &dyn Store, changes: Vec<Change>) -> Result<String, SyncError> {
        let bytes = segment::encode(&Segment { device: self.device.clone(), changes: changes.clone() });
        let mut result = Err(SyncError::Store(StoreError::AlreadyExists));
        // The name carries a checksum of the content: a device restored from an old state may
        // count from an old number again, but a name never comes back with other content, so
        // another device that read a file under this name has missed nothing.
        let sum = segment::fnv1a(&bytes);
        for _ in 0..5 {
            let name = format!("{:08}-{sum:016x}.seg", self.seq);
            self.seq += 1;
            let path = format!("{DEVICES}/{}/{name}", self.device);
            match store.create(&path, &bytes) {
                Ok(()) => {
                    self.joined = true;
                    self.seen.insert(path.clone());
                    result = Ok(path);
                    break;
                }
                Err(StoreError::AlreadyExists) => {
                    // After a crash this device may write the same file again: then it's there
                    // already, and the changes count as written.
                    if store.read(&path).is_ok_and(|b| b == bytes) {
                        self.joined = true;
                        self.seen.insert(path.clone());
                        result = Ok(path);
                        break;
                    }
                    // Otherwise count on from this device's highest number.
                    let dir = format!("{DEVICES}/{}", self.device);
                    if let Ok(names) = store.list(&dir) {
                        let top = names.iter().filter(|n| is_segment_name(n)).filter_map(|n| n.split('-').next()?.parse::<u64>().ok()).max().unwrap_or(0);
                        self.seq = self.seq.max(top + 1);
                    }
                    continue;
                }
                Err(e) => {
                    result = Err(e.into());
                    break;
                }
            }
        }
        #[cfg(test)]
        let forget = self.bugs.forget_changes_when_write_fails;
        #[cfg(not(test))]
        let forget = false;
        if result.is_ok() || forget {
            for c in &changes {
                if let Some(e) = self.entries.get_mut(&c.key)
                    && e.change.hlc == c.hlc
                {
                    e.pending = false;
                    e.imported = false;
                }
            }
        }
        result
    }

    /// Replace this device's own files by one summary file, once it has at least `min_files`.
    /// Old files are deleted only after the summary is written. Returns the number deleted.
    pub fn compact(&mut self, store: &dyn Store, now: u64, min_files: usize) -> Result<usize, SyncError> {
        self.check_library(store)?;
        let dir = format!("{DEVICES}/{}", self.device);
        let names: Vec<String> = store.list(&dir)?.into_iter().filter(|n| is_segment_name(n)).collect();
        if names.len() < min_files.max(2) {
            return Ok(0);
        }
        // Only files whose changes this replica holds may go. After a crash it may not know a
        // file it wrote itself: read it first. A file of its own that is cut short holds nothing
        // anyone can read, so it may go too; one not downloaded yet stays.
        let mut old = Vec::new();
        for name in names {
            let path = format!("{dir}/{name}");
            #[cfg(test)]
            let skip = self.bugs.compact_without_reading_own_files;
            #[cfg(not(test))]
            let skip = false;
            if !skip && !self.seen.contains(&path) {
                match store.read(&path) {
                    Ok(bytes) => match segment::parse(&bytes) {
                        Ok(seg) if seg.device == self.device => {
                            for c in seg.changes {
                                self.apply(c, now);
                            }
                        }
                        Err(ParseError::Newer(_)) => continue,
                        _ => {}
                    },
                    Err(StoreError::NotFound | StoreError::NotReady) => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            old.push(path);
        }
        // Every value whose newest change is this device's: anything older has been replaced by
        // a change that is kept in its own device's files.
        let own: Vec<Change> = self.entries.values().filter(|e| e.change.hlc.device == self.device).map(|e| e.change.clone()).collect();
        #[cfg(test)]
        let early = self.bugs.delete_before_summary;
        #[cfg(not(test))]
        let early = false;
        let mut deleted = 0;
        if early {
            deleted += self.delete_files(store, &old)?;
        }
        // Always written, even empty: the folder must keep one file of this device's.
        let summary = self.write_own(store, own)?;
        // The summary may turn out to be a file that was there already: it stays.
        old.retain(|p| *p != summary);
        if !early {
            deleted += self.delete_files(store, &old)?;
        }
        Ok(deleted)
    }

    fn delete_files(&mut self, store: &dyn Store, paths: &[String]) -> Result<usize, SyncError> {
        let mut n = 0;
        for p in paths {
            match store.delete(p) {
                Ok(()) | Err(StoreError::NotFound) => {
                    self.seen.remove(p);
                    n += 1;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(n)
    }

    /// This replica as text, for the platform to keep on the device.
    pub fn save(&self) -> String {
        let mut out = format!(
            "UR-REPLICA 1\ndevice\t{}\nclock\t{}\t{}\nseq\t{}\njoined\t{}\n",
            self.device,
            self.clock.wall,
            self.clock.counter,
            self.seq,
            u8::from(self.joined)
        );
        for e in self.entries.values() {
            let flags = u8::from(e.pending) | u8::from(e.imported) << 1;
            out.push_str(&format!("E\t{flags}\t{}\n", change_line(&e.change)));
        }
        for s in &self.seen {
            out.push_str(&format!("seen\t{}\n", escape(s)));
        }
        out
    }

    pub fn load(text: &str) -> Option<Replica> {
        let mut lines = text.lines();
        if lines.next()? != "UR-REPLICA 1" {
            return None;
        }
        let device = lines.next()?.strip_prefix("device\t")?;
        let mut r = Replica::new(device)?;
        let clock: Vec<&str> = lines.next()?.strip_prefix("clock\t")?.split('\t').collect();
        r.clock.wall = clock.first()?.parse().ok()?;
        r.clock.counter = clock.get(1)?.parse().ok()?;
        r.seq = lines.next()?.strip_prefix("seq\t")?.parse().ok()?;
        r.joined = lines.next()?.strip_prefix("joined\t")? == "1";
        for line in lines {
            if let Some(rest) = line.strip_prefix("E\t") {
                let (flags, change) = rest.split_once('\t')?;
                let flags: u8 = flags.parse().ok()?;
                let change = parse_change(change)?;
                r.entries.insert(change.key.clone(), Entry { change, pending: flags & 1 != 0, imported: flags & 2 != 0 });
            } else {
                r.seen.insert(unescape(line.strip_prefix("seen\t")?)?);
            }
        }
        Some(r)
    }
}

/// Order of two changes to the same value: by stamp, then by value, so even two changes with
/// the same stamp (a device restored from a backup) end the same way everywhere.
fn order(c: &Change) -> (&Hlc, Option<&str>) {
    (&c.hlc, c.value.as_deref())
}

/// Only names this app writes: `00000012-0123456789abcdef.seg`. Everything else in a device's
/// folder (conflict copies made by cloud clients, their own files, half-downloaded files) is
/// ignored and never deleted.
pub(crate) fn is_segment_name(n: &str) -> bool {
    let b = n.as_bytes();
    b.len() == 29
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'-'
        && b[9..25].iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
        && &b[25..] == b".seg"
}
