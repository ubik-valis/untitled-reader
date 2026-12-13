//! A deterministic simulator: several devices edit, sync, tidy up, crash and lose their state,
//! through a cloud folder that is slow, out of date and unreliable, for thousands of random
//! seeds. At the end every device, and a new device that joins last, must hold the same values.
//! Mistakes put back on purpose (see `Bugs`) must be caught.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::replica::{Bugs, Replica};
use super::store::{Store, StoreError};

/// A small, fixed random number generator (xorshift64*), so every seed replays exactly.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

struct File {
    bytes: Vec<u8>,
    /// Who wrote it (sees it at once).
    owner: usize,
    created: u64,
    /// Until then, readers get only the first half (still uploading or downloading).
    complete_at: u64,
    /// Cut short for good (the write broke off).
    torn: bool,
    deleted_at: Option<u64>,
}

struct Cloud {
    files: BTreeMap<String, File>,
    now: u64,
    rng: Rng,
    faults: bool,
    /// Longest time a change takes to reach another device.
    max_delay: u64,
}

impl Cloud {
    fn delay(&self, path: &str, observer: usize) -> u64 {
        if self.max_delay == 0 {
            return 0;
        }
        let h = super::segment::fnv1a(format!("{path}#{observer}").as_bytes());
        h % (self.max_delay + 1)
    }
    fn visible(&self, path: &str, f: &File, observer: usize) -> bool {
        let d = if f.owner == observer { 0 } else { self.delay(path, observer) };
        let shown = self.now >= f.created + d;
        let gone = f.deleted_at.is_some_and(|t| f.owner == observer || self.now >= t + d);
        shown && !gone
    }
    fn fault(&mut self, percent: u64) -> bool {
        self.faults && self.rng.chance(percent)
    }
}

/// One device's view of the cloud.
#[derive(Clone)]
struct View {
    cloud: Rc<RefCell<Cloud>>,
    device: usize,
}

impl Store for View {
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError> {
        let mut c = self.cloud.borrow_mut();
        if c.fault(3) {
            return Err(StoreError::Io("list failed".into()));
        }
        let prefix = format!("{dir}/");
        let mut names: Vec<String> = c
            .files
            .iter()
            .filter(|(p, f)| p.starts_with(&prefix) && c.visible(p, f, self.device))
            .map(|(p, _)| p[prefix.len()..].split('/').next().unwrap().to_string())
            .collect();
        names.dedup();
        Ok(names)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, StoreError> {
        let mut c = self.cloud.borrow_mut();
        if c.fault(3) {
            return Err(StoreError::Io("read failed".into()));
        }
        let now = c.now;
        match c.files.get(path) {
            Some(f) if c.visible(path, f, self.device) => {
                if f.torn || (now < f.complete_at && f.owner != self.device) {
                    Ok(f.bytes[..f.bytes.len() / 2].to_vec())
                } else {
                    Ok(f.bytes.clone())
                }
            }
            _ => Err(StoreError::NotFound),
        }
    }

    fn create(&self, path: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let mut c = self.cloud.borrow_mut();
        if c.files.get(path).is_some_and(|f| f.deleted_at.is_none()) {
            return Err(StoreError::AlreadyExists);
        }
        let roll = if c.faults { c.rng.below(100) } else { 99 };
        if roll < 8 {
            return Err(StoreError::Io("write failed, nothing written".into()));
        }
        let now = c.now;
        let slow = if c.faults && c.rng.chance(10) { c.rng.below(40) } else { 0 };
        let torn = roll < 12;
        c.files.insert(path.to_string(), File { bytes: bytes.to_vec(), owner: self.device, created: now, complete_at: now + slow, torn, deleted_at: None });
        if roll < 16 {
            // Cut short (8..12) or written in full (12..16), but the answer was lost.
            return Err(StoreError::Io("connection lost".into()));
        }
        Ok(())
    }

    fn delete(&self, path: &str) -> Result<(), StoreError> {
        let mut c = self.cloud.borrow_mut();
        if c.fault(3) {
            return Err(StoreError::Io("delete failed".into()));
        }
        let now = c.now;
        match c.files.get_mut(path) {
            Some(f) if f.deleted_at.is_none() => {
                f.deleted_at = Some(now);
                Ok(())
            }
            _ => Err(StoreError::NotFound),
        }
    }
}

struct Device {
    replica: Replica,
    /// What the app last kept on disk; a crash goes back to it.
    saved: String,
    /// How wrong this device's clock is, in milliseconds.
    skew: i64,
}

const KEYS: [&str; 5] = ["pos/book one.epub", "pos/book-two.epub", "setting/theme", "setting/font_size", "pos/third"];

/// Runs one seed. Returns a description of what went wrong, if anything.
fn run(seed: u64, bugs: Bugs) -> Result<(), String> {
    let mut rng = Rng::new(seed);
    let cloud = Rc::new(RefCell::new(Cloud { files: BTreeMap::new(), now: 1_000_000, rng: Rng::new(seed ^ 0xABCD), faults: true, max_delay: rng.below(60) }));
    let n = 2 + rng.below(3) as usize;
    let mut devices: Vec<Device> = (0..n)
        .map(|i| {
            let mut replica = Replica::new(&format!("dev-{i}")).unwrap();
            replica.bugs = bugs;
            let saved = replica.save();
            // Some clocks are hours off, in either direction.
            let skew = if rng.chance(30) { rng.below(20_000_000) as i64 - 10_000_000 } else { rng.below(2_000) as i64 };
            Device { replica, saved, skew }
        })
        .collect();
    let view = |i: usize| View { cloud: cloud.clone(), device: i };
    let time = |d: &Device, now: u64| (now as i64 + d.skew).max(0) as u64;
    let steps = 150 + rng.below(250);

    for step in 0..steps {
        let now = {
            let mut c = cloud.borrow_mut();
            c.now += 1 + c.rng.below(5);
            c.now
        };
        let i = rng.below(n as u64) as usize;
        let d = &mut devices[i];
        let t = time(d, now);
        match rng.below(100) {
            0..=44 => {
                let key = KEYS[rng.below(KEYS.len() as u64) as usize];
                if rng.chance(5) {
                    // A value from before sync was on, with an old or unknown time.
                    d.replica.import(key, &format!("old{step}-d{i}"), rng.below(2) * t / 2);
                } else if rng.chance(10) {
                    d.replica.delete(key, t);
                } else {
                    d.replica.set(key, &format!("v{step}-d{i}"), t);
                }
                d.saved = d.replica.save(); // the app keeps every edit at once
            }
            45..=79 => {
                if d.replica.sync(&view(i), t).is_ok() {
                    if rng.chance(15) {
                        // Killed right after syncing, before keeping the result.
                        d.replica = Replica::load(&d.saved).ok_or("saved state didn't load")?;
                        d.replica.bugs = bugs;
                    } else {
                        d.saved = d.replica.save();
                    }
                }
            }
            80..=89 => {
                if d.replica.compact(&view(i), t, 3).is_ok() {
                    d.saved = d.replica.save();
                }
            }
            90..=94 => d.saved = d.replica.save(),
            _ if rng.chance(20) => {
                // The state file is lost or damaged (disk full, restored backup): the app keeps the
                // damaged file aside and starts again under the same device name. Unsent edits are
                // gone, but nothing the cloud already has may be lost, for anyone.
                d.replica = Replica::new(&format!("dev-{i}")).unwrap();
                d.replica.bugs = bugs;
                d.saved = d.replica.save();
            }
            _ => {
                // The app is killed: back to what it last kept.
                d.replica = Replica::load(&d.saved).ok_or("saved state didn't load")?;
                d.replica.bugs = bugs;
            }
        }
    }

    // Heal: the cloud catches up and stops failing; everyone syncs until nothing changes.
    {
        let mut c = cloud.borrow_mut();
        c.faults = false;
        c.now += 10_000;
        c.max_delay = 0;
    }
    for round in 0..4 {
        for (i, d) in devices.iter_mut().enumerate() {
            let now = cloud.borrow().now;
            let t = time(d, now);
            d.replica.sync(&view(i), t).map_err(|e| format!("sync after healing, round {round}: {e}"))?;
        }
    }
    let first = devices[0].replica.values();
    for (i, d) in devices.iter().enumerate() {
        if d.replica.pending() != 0 {
            return Err(format!("device {i} still has unsent changes"));
        }
        if d.replica.values() != first {
            let lines = |r: &Replica| r.save().lines().filter(|l| l.starts_with("E\t")).collect::<Vec<_>>().join("\n    ");
            if std::env::var("SYNC_SIM_DEBUG").is_ok() {
                for (p, f) in &cloud.borrow().files {
                    let text = String::from_utf8_lossy(&f.bytes);
                    if text.contains("book one") {
                        eprintln!("{p} owner={} created={} complete={} torn={} deleted={:?}\n{}", f.owner, f.created, f.complete_at, f.torn, f.deleted_at, text.lines().filter(|l| l.contains("book one")).collect::<Vec<_>>().join("\n"));
                    }
                }
                eprintln!("dev-{i} seen:\n{}", d.replica.save().lines().filter(|l| l.starts_with("seen")).collect::<Vec<_>>().join("\n"));
            }
            return Err(format!("device {i} differs:\n  dev-0:\n    {}\n  dev-{i}:\n    {}", lines(&devices[0].replica), lines(&d.replica)));
        }
        // Keeping and restoring loses nothing.
        if Replica::load(&d.replica.save()).map(|r| r.values()) != Some(d.replica.values()) {
            return Err(format!("device {i} changed when saved and loaded"));
        }
    }
    // A new device that joins last sees the same values, from the files alone.
    let mut late = Replica::new("late-joiner").unwrap();
    let now = cloud.borrow().now;
    late.sync(&view(99), now).map_err(|e| format!("late joiner: {e}"))?;
    if late.values() != first {
        return Err(format!("late joiner differs:\n  others: {first:?}\n  joiner: {:?}", late.values()));
    }
    Ok(())
}

fn seeds() -> u64 {
    std::env::var("SYNC_SIM_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(3_000)
}

#[test]
#[ignore]
fn one_seed() {
    let seed = std::env::var("SYNC_SIM_SEED").unwrap().parse().unwrap();
    run(seed, Bugs::default()).unwrap();
}

#[test]
fn every_device_ends_with_the_same_values() {
    for seed in 0..seeds() {
        if let Err(e) = run(seed, Bugs::default()) {
            panic!("seed {seed}: {e}");
        }
    }
}

/// Each mistake must make at least one seed fail, or the simulator isn't testing enough.
#[test]
fn the_simulator_catches_planted_mistakes() {
    let planted = [
        ("keep a local edit without a new stamp", Bugs { keep_local_without_new_stamp: true, ..Bugs::default() }),
        ("forget changes when a write fails", Bugs { forget_changes_when_write_fails: true, ..Bugs::default() }),
        ("delete old files before the summary is written", Bugs { delete_before_summary: true, ..Bugs::default() }),
        ("accept files that are cut short", Bugs { accept_incomplete_files: true, ..Bugs::default() }),
        ("tidy up without reading own unread files", Bugs { compact_without_reading_own_files: true, ..Bugs::default() }),
    ];
    for (name, bugs) in planted {
        let caught = (0..3_000).find(|&seed| run(seed, bugs).is_err());
        assert!(caught.is_some(), "the simulator didn't notice: {name}");
        eprintln!("{name}: caught by seed {}", caught.unwrap());
    }
}
