//! What the apps use: one replica, kept in a file on the device, safe to use from several
//! threads. A sync may take seconds on a slow network; edits made meanwhile wait in a queue
//! instead of blocking the page turn, and are applied when the sync is done.
//!
//! Keys the apps share (so every platform reads the others' values):
//! - `pos/<book>` = `"<spine index> <progression 0…1>"`, `<book>` from [`book_key`];
//! - `setting/theme` = `paper`, `sepia`, `night` or `nordic`. Text size is not synced: it depends on the
//!   screen.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::replica::{Replica, Report, SyncError};
use super::segment::{escape, fnv1a, unescape};
use super::store::{Store, StoreError};

pub const THEME_KEY: &str = "setting/theme";

/// The key for a book's reading position: its own identifier when it has one, so the same book
/// is recognised on every device; otherwise its file name.
pub fn book_key(identifier: &str, file_name: &str) -> String {
    let id = identifier.trim();
    if id.is_empty() { format!("pos/file:{file_name}") } else { format!("pos/id:{id}") }
}

/// A position as stored: `"<spine> <progression>"`.
pub fn position_value(spine: u32, progression: f64) -> String {
    format!("{spine} {:.5}", progression.clamp(0.0, 1.0))
}

pub fn parse_position(v: &str) -> Option<(u32, f64)> {
    let (s, p) = v.split_once(' ')?;
    let p: f64 = p.parse().ok()?;
    p.is_finite().then_some((s.parse().ok()?, p.clamp(0.0, 1.0)))
}

enum Edit {
    Set(String, Option<String>, u64),
    SetIfAbsent(String, String, u64),
}

impl Edit {
    /// One journal line: `S\t<time>\t<key>\t<value>`, `D\t<time>\t<key>` or `I\t<time>\t<key>\t<value>`.
    fn line(&self) -> String {
        match self {
            Edit::Set(k, Some(v), t) => format!("S\t{t}\t{}\t{}\n", escape(k), escape(v)),
            Edit::Set(k, None, t) => format!("D\t{t}\t{}\n", escape(k)),
            Edit::SetIfAbsent(k, v, t) => format!("I\t{t}\t{}\t{}\n", escape(k), escape(v)),
        }
    }

    fn parse(line: &str) -> Option<Edit> {
        let f: Vec<&str> = line.split('\t').collect();
        let t = f.get(1)?.parse().ok()?;
        match (f[0], f.len()) {
            ("S", 4) => Some(Edit::Set(unescape(f[2])?, Some(unescape(f[3])?), t)),
            ("D", 3) => Some(Edit::Set(unescape(f[2])?, None, t)),
            ("I", 4) => Some(Edit::SetIfAbsent(unescape(f[2])?, unescape(f[3])?, t)),
            _ => None,
        }
    }
}

/// After this many journal lines the whole state is written again and the journal starts over.
/// Every sync writes the whole state again on its own background thread and starts a new
/// journal. A page turn does that only when the journal got this long, which takes months of
/// reading with sync off: writing the state is slow on some systems (600 ms seen on Windows CI),
/// and a page turn runs on the app's main thread. Replaying 50,000 lines at start takes about a
/// tenth of a second.
const JOURNAL_LIMIT: usize = 50_000;

/// Edits since the state file was last written, one line each, so a page turn appends a line
/// instead of rewriting the whole state (which grows with the library). The first line names
/// the state file it continues (`UR-JOURNAL 1\t<checksum of the state file>`); a journal that
/// doesn't match, such as one left by a crash right after the state was written, is ignored.
struct Journal {
    path: PathBuf,
    lines: usize,
    /// Kept open between page turns; opened again after the journal starts over.
    file: Option<std::fs::File>,
}

impl Journal {
    fn append(&mut self, line: &str) -> std::io::Result<()> {
        use std::io::Write;
        if self.file.is_none() {
            self.file = Some(std::fs::OpenOptions::new().append(true).open(&self.path)?);
        }
        let r = self.file.as_mut().expect("opened above").write_all(line.as_bytes());
        if r.is_err() {
            self.file = None;
        }
        r
    }
}

/// Keys `device/<id>` hold each device's kind, for the device list.
pub const DEVICE_PREFIX: &str = "device/";
const DEVICE_NAME_MAX: usize = 40;

/// "Just now", "5 min ago", "3 h ago", "Yesterday", "4 days ago" (times in milliseconds).
pub fn ago(now: u64, then: u64) -> String {
    let min = now.saturating_sub(then) / 60_000;
    match min {
        0 => "Just now".into(),
        1..=59 => format!("{min} min ago"),
        60..=1439 => format!("{} h ago", min / 60),
        1440..=2879 => "Yesterday".into(),
        _ => format!("{} days ago", min / 1440),
    }
}

pub struct Session {
    path: PathBuf,
    replica: Mutex<Replica>,
    queue: Mutex<Vec<Edit>>,
    journal: Mutex<Journal>,
}

/// The result of [`Session::run`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(Report),
    /// The folder or server holds another library now; ask the user, then
    /// [`Session::join_library`] or turn sync off.
    LibraryChanged,
    Failed(String),
}

impl Outcome {
    pub fn is_done(&self) -> bool {
        matches!(self, Outcome::Done(_))
    }

    /// `{"ok":true,"read":1,"written":2,"waiting":0,"newerApp":false,"devices":2}` or
    /// `{"ok":false,"error":"libraryChanged"|"storage"|"address","message":"…"}`.
    pub fn json(&self) -> String {
        match self {
            Outcome::Done(r) => format!(
                "{{\"ok\":true,\"read\":{},\"written\":{},\"waiting\":{},\"newerApp\":{},\"devices\":{}}}",
                r.read, r.written, r.waiting, r.newer_app, r.devices
            ),
            Outcome::LibraryChanged => r#"{"ok":false,"error":"libraryChanged","message":"This folder holds a different library."}"#.into(),
            Outcome::Failed(m) => format!("{{\"ok\":false,\"error\":\"storage\",\"message\":{}}}", crate::json::quote(m)),
        }
    }
}

impl Session {
    /// Opens the replica kept at `state` (a file in the app's own storage), or starts a new one
    /// for `device` (a random lowercase UUID the app made once).
    ///
    /// A damaged state file (cut short by a full disk, a bad backup, edited by hand) is kept next
    /// to it as `<name>.damaged` and sync starts again: the next sync reads everything back from
    /// the cloud, this device's own earlier files included. Only edits that were never sent are
    /// lost; the simulator checks that nothing the cloud has is.
    pub fn open(state: impl Into<PathBuf>, device: &str) -> Result<Session, String> {
        let path = state.into();
        let journal_path = path.with_extension("journal");
        let fresh = || Replica::new(device).ok_or_else(|| "Bad device name".to_string());
        let mut replay = Vec::new();
        let replica = match std::fs::read(&path) {
            Ok(bytes) => match std::str::from_utf8(&bytes).ok().and_then(Replica::load) {
                Some(r) => {
                    replay = read_journal(&journal_path, fnv1a(&bytes));
                    r
                }
                None => {
                    let mut aside = path.clone().into_os_string();
                    aside.push(".damaged");
                    std::fs::rename(&path, &aside).map_err(|e| format!("The sync state is damaged and can't be moved aside: {e}"))?;
                    fresh()?
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fresh()?,
            Err(e) => return Err(e.to_string()),
        };
        let session = Session {
            path,
            replica: Mutex::new(replica),
            queue: Mutex::new(replay),
            journal: Mutex::new(Journal { path: journal_path, lines: 0, file: None }),
        };
        // Apply what the journal kept and start a clean state file and journal from there.
        {
            let mut j = session.journal.lock().unwrap_or_else(|e| e.into_inner());
            let mut r = session.lock();
            session.apply_queue(&mut r);
            session.save_all(&r, &mut j).map_err(|e| format!("The sync state can't be saved: {e}"))?;
        }
        Ok(session)
    }

    pub fn device(&self) -> String {
        self.lock().device().to_string()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Replica> {
        self.replica.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Set (or with `None` delete) a value. `time` is when the user made the change, in
    /// milliseconds since 1970. Never blocks for long.
    pub fn set(&self, key: &str, value: Option<&str>, time: u64) {
        self.edit(Edit::Set(key.to_string(), value.map(str::to_string), time));
    }

    /// Bring in a value the app had before sync was on (see [`Replica::import`]): it never
    /// replaces a newer value from another device. `time` is when it was made, 0 if unknown.
    pub fn set_if_absent(&self, key: &str, value: &str, time: u64) {
        self.edit(Edit::SetIfAbsent(key.to_string(), value.to_string(), time));
    }

    fn edit(&self, e: Edit) {
        let mut j = self.journal.lock().unwrap_or_else(|e| e.into_inner());
        // Kept on disk at once (one appended line), so a crash or a killed app loses nothing.
        let kept = j.append(&e.line()).is_ok();
        j.lines += 1;
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).push(e);
        // If no sync is running, apply now; otherwise the sync applies it when done.
        if let Ok(mut r) = self.replica.try_lock() {
            self.apply_queue(&mut r);
            if !kept || j.lines >= JOURNAL_LIMIT {
                let _ = self.save_all(&r, &mut j);
            }
        }
    }

    fn apply_queue(&self, r: &mut Replica) -> bool {
        let edits: Vec<Edit> = std::mem::take(&mut *self.queue.lock().unwrap_or_else(|e| e.into_inner()));
        let changed = !edits.is_empty();
        for e in edits {
            match e {
                Edit::Set(k, Some(v), t) => {
                    if r.get(&k) != Some(v.as_str()) {
                        r.set(&k, &v, t);
                    }
                }
                Edit::Set(k, None, t) => {
                    if r.get(&k).is_some() {
                        r.delete(&k, t);
                    }
                }
                Edit::SetIfAbsent(k, v, t) => {
                    r.import(&k, &v, t);
                }
            }
        }
        changed
    }

    /// The current value, including edits still waiting for a sync to finish.
    pub fn get(&self, key: &str) -> Option<String> {
        {
            let q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            for e in q.iter().rev() {
                if let Edit::Set(k, v, _) = e
                    && k == key
                {
                    return v.clone();
                }
            }
        }
        self.lock().get(key).map(str::to_string)
    }

    pub fn values(&self) -> BTreeMap<String, String> {
        self.lock().values()
    }

    /// Values whose keys start with `prefix`, including edits still waiting for a sync to finish.
    pub fn values_with_prefix(&self, prefix: &str) -> BTreeMap<String, String> {
        // Waiting edits first: one applied in between is then already in the replica.
        let waiting: Vec<(String, Option<String>)> = self
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(|e| match e {
                Edit::Set(k, v, _) if k.starts_with(prefix) => Some((k.clone(), v.clone())),
                _ => None,
            })
            .collect();
        let mut out = self.lock().values_with_prefix(prefix);
        for (k, v) in waiting {
            match v {
                Some(v) => out.insert(k, v),
                None => out.remove(&k),
            };
        }
        out
    }

    /// Names this device for the others' device lists: its kind only ("iPhone", "Mac",
    /// "Windows PC"), never the person's own device name. Written only when it changes.
    pub fn name_device(&self, kind: &str, now: u64) {
        let kind: String = kind.chars().filter(|c| !c.is_control()).take(DEVICE_NAME_MAX).collect();
        let key = format!("{DEVICE_PREFIX}{}", self.device());
        if !kind.trim().is_empty() && self.get(&key).as_deref() != Some(kind.as_str()) {
            self.set(&key, Some(&kind), now);
        }
    }

    /// The devices sharing this library, this one first, then the most recently active:
    /// `[{"name":"Mac","last":1765700000000,"ago":"2 h ago","self":false},…]`. `last` is the
    /// newest change a device made (a page turn, a highlight), as far as this device has synced.
    pub fn devices_json(&self, now: u64) -> String {
        let me = self.device();
        let (authors, names) = {
            let r = self.lock();
            (r.authors(), r.values_with_prefix(DEVICE_PREFIX))
        };
        let mut list: Vec<(bool, u64, String)> = authors
            .into_iter()
            .map(|(device, last)| {
                let name = names
                    .get(&format!("{DEVICE_PREFIX}{device}"))
                    .map(|n| n.chars().filter(|c| !c.is_control()).take(DEVICE_NAME_MAX).collect::<String>())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "Another device".into());
                (device == me, last, name)
            })
            .collect();
        list.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut out = String::from("[");
        for (i, (mine, last, name)) in list.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            out.push_str(&crate::json::quote(name));
            out.push_str(&format!(",\"last\":{last},\"ago\":"));
            out.push_str(&crate::json::quote(&ago(now, *last)));
            out.push_str(&format!(",\"self\":{mine}}}"));
        }
        out.push(']');
        out
    }

    /// Sync with `store`, then tidy up this device's files now and then. Blocks: call it off the
    /// main thread.
    pub fn run(&self, store: &dyn Store, now: u64) -> Outcome {
        let mut r = self.lock();
        self.apply_queue(&mut r);
        let result = r.sync(store, now);
        if result.is_ok() {
            let _ = r.compact(store, now, 16);
        }
        let saved = {
            let mut j = self.journal.lock().unwrap_or_else(|e| e.into_inner());
            self.apply_queue(&mut r);
            self.save_all(&r, &mut j)
        };
        match (result, saved) {
            (Ok(report), Ok(())) => Outcome::Done(report),
            (Ok(_), Err(e)) => Outcome::Failed(format!("The sync state can't be saved: {e}")),
            (Err(SyncError::LibraryChanged), _) => Outcome::LibraryChanged,
            (Err(SyncError::Store(e)), _) => Outcome::Failed(describe(&e)),
        }
    }

    /// After [`Outcome::LibraryChanged`], when the user chooses to sync with this folder.
    pub fn join_library(&self) {
        // Same order as `run` (replica, then journal), so the two can't wait on each other.
        let mut r = self.lock();
        let mut j = self.journal.lock().unwrap_or_else(|e| e.into_inner());
        self.apply_queue(&mut r);
        r.join_library();
        let _ = self.save_all(&r, &mut j);
    }

    /// Writes the whole state, then a new journal that continues it. Call with the journal
    /// locked and every queued edit applied.
    fn save_all(&self, r: &Replica, j: &mut Journal) -> std::io::Result<()> {
        let text = r.save();
        j.file = None; // the journal file is replaced below
        write_atomically(&self.path, text.as_bytes())?;
        write_atomically(&j.path, format!("UR-JOURNAL 1\t{:016x}\n", fnv1a(text.as_bytes())).as_bytes())?;
        j.lines = 0;
        Ok(())
    }
}

/// The edits in the journal at `path`, if it continues the state file with checksum `state`.
/// A last line cut short (power lost while writing) is left out.
fn read_journal(path: &Path, state: u64) -> Vec<Edit> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut lines = text.split_inclusive('\n');
    if lines.next() != Some(format!("UR-JOURNAL 1\t{state:016x}\n").as_str()) {
        return Vec::new();
    }
    lines.filter_map(|l| l.strip_suffix('\n')).map_while(Edit::parse).collect()
}


fn describe(e: &StoreError) -> String {
    match e {
        StoreError::Io(m) => m.clone(),
        other => other.to_string(),
    }
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::folder::FolderStore;

    #[test]
    fn keys_and_positions() {
        assert_eq!(book_key(" urn:isbn:123 ", "a.epub"), "pos/id:urn:isbn:123");
        assert_eq!(book_key("", "a b.epub"), "pos/file:a b.epub");
        assert_eq!(parse_position(&position_value(3, 0.25)), Some((3, 0.25)));
        assert_eq!(parse_position("x"), None);
        assert_eq!(parse_position("1 NaN"), None);
    }

    #[test]
    fn a_damaged_state_file_starts_again_without_losing_synced_values() {
        let d = std::env::temp_dir().join(format!("ur-damaged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let store = FolderStore::new(d.join("cloud"));
        let state = d.join("phone.txt");
        {
            let phone = Session::open(&state, "phone").unwrap();
            for b in 0..40 {
                phone.set(&format!("pos/id:book{b}"), Some(&position_value(b, 0.5)), 1_000 + b as u64);
                assert!(matches!(phone.run(&store, 2_000 + b as u64), Outcome::Done(_)));
            }
        }
        for damage in [&b"UR-REPLICA 1\ndevice\tphone\nclock\t12"[..], b"\xff\xfe garbage", b""] {
            std::fs::write(&state, damage).unwrap();
            let phone = Session::open(&state, "phone").expect("a damaged state file must not stop the app");
            assert!(d.join("phone.txt.damaged").exists(), "the damaged file is kept for inspection");
            // Syncing and tidying up many times reads back, and keeps, what this device wrote before.
            for round in 0..20 {
                assert!(matches!(phone.run(&store, 10_000 + round), Outcome::Done(_)));
            }
            for b in 0..40 {
                assert_eq!(phone.get(&format!("pos/id:book{b}")), Some(position_value(b, 0.5)), "book {b}");
            }
        }
        let late = Session::open(d.join("late.txt"), "late").unwrap();
        assert!(matches!(late.run(&store, 50_000), Outcome::Done(_)));
        assert_eq!(late.values().len(), 40, "a device joining later still sees everything");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn each_device_is_listed_with_its_kind_and_last_change() {
        let d = std::env::temp_dir().join(format!("ur-devices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let store = FolderStore::new(d.join("cloud"));
        let min = 60_000;
        let phone = Session::open(d.join("phone.txt"), "phone").unwrap();
        let mac = Session::open(d.join("mac.txt"), "mac").unwrap();
        let old = Session::open(d.join("old.txt"), "old").unwrap();
        phone.name_device("iPhone", 1_000 * min);
        phone.set("pos/id:a", Some("1 0.5"), 1_010 * min);
        mac.name_device("Mac", 900 * min);
        mac.set("pos/id:a", Some("2 0.5"), 1_100 * min);
        old.set("pos/id:b", Some("0 0.1"), 10 * min); // an older app: no name
        for s in [&phone, &mac, &old, &phone] {
            assert!(s.run(&store, 0).is_done());
        }
        // Naming again with the same kind writes nothing.
        phone.name_device("iPhone", 1_200 * min);
        assert_eq!(phone.lock().pending(), 0);
        let Some(crate::json::Value::Arr(items)) = crate::json::parse(&phone.devices_json(1_160 * min)) else { panic!() };
        let row = |i: usize| (items[i].str("name").unwrap(), items[i].str("ago").unwrap(), items[i].get("self") == Some(&crate::json::Value::Bool(true)));
        assert_eq!(items.len(), 3);
        assert_eq!(row(0), ("iPhone", "2 h ago", true));
        assert_eq!(row(1), ("Mac", "1 h ago", false));
        assert_eq!(row(2), ("Another device", "19 h ago", false));
        assert_eq!(ago(3_000 * min, 1_000 * min), "Yesterday");
        // A kind is plain text, kept short.
        mac.name_device("Mac\n\"x\"", 1_300 * min);
        assert_eq!(mac.get("device/mac").as_deref(), Some("Mac\"x\""));
        mac.name_device(&"y".repeat(500), 1_301 * min);
        assert_eq!(mac.get("device/mac").unwrap().len(), 40);
        assert_eq!(ago(10 * min, 20 * min), "Just now");
        assert_eq!(ago(5 * 1440 * min, 0), "5 days ago");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn edits_survive_a_killed_app_without_rewriting_the_state() {
        let d = std::env::temp_dir().join(format!("ur-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let state = d.join("s.txt");
        {
            let s = Session::open(&state, "phone").unwrap();
            let size = std::fs::metadata(&state).unwrap().len();
            for i in 0..100u32 {
                s.set(&format!("pos/id:b{}", i % 10), Some(&position_value(i, 0.5)), 1_000 + i as u64);
            }
            s.set("pos/id:b3", None, 5_000);
            s.set_if_absent("pos/id:old", "1 0.10000", 0);
            assert_eq!(std::fs::metadata(&state).unwrap().len(), size, "page turns must not rewrite the state file");
        } // the app is killed here: nothing more is written
        // Power lost while writing the last line: it is cut short.
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(d.join("s.journal")).unwrap();
            f.write_all(b"S\t9999\tpos/id:b1\t7 0.9").unwrap();
        }
        let s = Session::open(&state, "phone").unwrap();
        assert_eq!(s.get("pos/id:b9"), Some(position_value(99, 0.5)));
        assert_eq!(s.get("pos/id:b3"), None);
        assert_eq!(s.get("pos/id:b1"), Some(position_value(91, 0.5)), "a cut-short line is left out");
        assert_eq!(s.get("pos/id:old").as_deref(), Some("1 0.10000"));
        drop(s);
        // A crash right after the state was written but before the journal started over: the
        // old journal no longer matches and is not applied twice.
        let s = Session::open(&state, "phone").unwrap();
        let before = s.values();
        s.set("pos/id:b2", Some("2 0.20000"), 6_000);
        let journal = std::fs::read(d.join("s.journal")).unwrap();
        let Outcome::Done(_) = s.run(&FolderStore::new(d.join("cloud")), 7_000) else { panic!() };
        drop(s);
        std::fs::write(d.join("s.journal"), journal).unwrap();
        let s = Session::open(&state, "phone").unwrap();
        assert_eq!(s.get("pos/id:b2").as_deref(), Some("2 0.20000"));
        assert_eq!(s.values().len(), before.len());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn two_apps_sync_and_keep_their_state() {
        let d = std::env::temp_dir().join(format!("ur-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let store = FolderStore::new(d.join("cloud"));
        let phone = Session::open(d.join("phone.txt"), "phone").unwrap();
        let laptop = Session::open(d.join("laptop.txt"), "laptop").unwrap();
        laptop.set_if_absent("pos/id:x", "1 0.10000", 500); // known before sync was on
        phone.set("pos/id:x", Some("4 0.50000"), 1_000);
        phone.set(THEME_KEY, Some("night"), 1_000);
        assert!(matches!(phone.run(&store, 2_000), Outcome::Done(_)));
        let Outcome::Done(report) = laptop.run(&store, 3_000) else { panic!() };
        assert_eq!(report.devices, 2);
        assert_eq!(laptop.get(THEME_KEY).as_deref(), Some("night"));
        // The laptop's older position, known before sync was on, doesn't replace the phone's.
        assert_eq!(laptop.get("pos/id:x").as_deref(), Some("4 0.50000"));
        assert!(matches!(phone.run(&store, 4_000), Outcome::Done(_)));
        assert_eq!(phone.get("pos/id:x").as_deref(), Some("4 0.50000"));
        // An import for a book nobody has read elsewhere does go out.
        laptop.set_if_absent("pos/id:y", "2 0.30000", 0);
        laptop.run(&store, 5_000);
        phone.run(&store, 6_000);
        assert_eq!(phone.get("pos/id:y").as_deref(), Some("2 0.30000"));
        // State survives a restart.
        drop(phone);
        let again = Session::open(d.join("phone.txt"), "ignored").unwrap();
        assert_eq!(again.device(), "phone");
        assert_eq!(again.get(THEME_KEY).as_deref(), Some("night"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
