//! End-to-end sync through simulated cloud providers: the scenarios in docs/SYNC-SCENARIOS.md.
//!
//! Each device has its own local folder, as on a real computer, and a simulated sync client
//! (OneDrive, Dropbox, iCloud, Google Drive, Nextcloud, Syncthing) copies files between that
//! folder and "the cloud": late, in random order, half-written, as placeholders, with its own
//! conflict copies and housekeeping files, and with deleted files coming back from the trash.
//! The app only sees its local folder, exactly as in real life. WebDAV servers are simulated in
//! memory with the behaviours of real ones (SabreDAV/Nextcloud, nginx, busy, offline).

use reader_core::sync::folder::FolderStore;
use reader_core::sync::session::{Outcome, Session};
use reader_core::sync::setup::{self, Check, Env, Os};
use reader_core::sync::webdav::{Http, Request, Response, WebDavStore};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

const NOW: u64 = 1_765_000_000_000;
const MINUTE: u64 = 60_000;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ur-cloud-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    /// True in `percent` of cases.
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

// ---------------------------------------------------------------------------------------------
// Simulated sync clients

#[derive(Clone, Copy)]
struct Profile {
    name: &'static str,
    /// The name this client gives a conflict copy of `stem.ext`.
    conflict: fn(&str, &str) -> String,
    /// Files the client keeps in synced folders.
    housekeeping: &'static [&'static str],
    /// iCloud: files arrive as `.name.icloud` placeholders first.
    placeholders: bool,
}

const PROFILES: [Profile; 6] = [
    Profile { name: "OneDrive", conflict: |s, e| format!("{s}-LAPTOP.{e}"), housekeeping: &["desktop.ini"], placeholders: false },
    Profile { name: "Dropbox", conflict: |s, e| format!("{s} (Anna's conflicted copy 2026-12-14).{e}"), housekeeping: &[".dropbox", ".dropbox.cache/x"], placeholders: false },
    Profile { name: "iCloud Drive", conflict: |s, e| format!("{s} 2.{e}"), housekeeping: &[".DS_Store", "Icon\r"], placeholders: true },
    Profile { name: "Google Drive", conflict: |s, e| format!("{s} (1).{e}"), housekeeping: &["desktop.ini", ".tmp.drivedownload/x"], placeholders: false },
    Profile { name: "Nextcloud", conflict: |s, e| format!("{s} (conflicted copy 2026-12-14 101112).{e}"), housekeeping: &[".sync_1a2b3c.db", ".owncloudsync.log"], placeholders: false },
    Profile {
        name: "Syncthing",
        conflict: |s, e| format!("{s}.sync-conflict-20261214-101112-ABCDEFG.{e}"),
        housekeeping: &[".stfolder/x", ".stignore", ".syncthing.00000001-x.seg.tmp"],
        placeholders: false,
    },
];

#[derive(Clone, Copy, Default)]
struct Chaos {
    /// Percent of files a client leaves for a later round.
    lag: u64,
    /// Percent of downloads that arrive cut short first.
    half_written: u64,
    /// Percent of rounds in which a conflict copy appears.
    conflicts: u64,
    /// Percent of rounds in which someone restores deleted files from the trash.
    restore: u64,
}

const ALL_CHAOS: Chaos = Chaos { lag: 50, half_written: 10, conflicts: 20, restore: 10 };

/// The cloud: path → bytes, as the provider's servers hold it.
type Cloud = BTreeMap<String, Vec<u8>>;

struct Client {
    root: PathBuf,
    /// Paths this client has seen both here and in the cloud (to tell new from deleted).
    known: BTreeSet<String>,
    /// Files written cut short, to be finished next round.
    partial: BTreeSet<String>,
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn placeholder(p: &str) -> String {
    match p.rsplit_once('/') {
        Some((d, n)) => format!("{d}/.{n}.icloud"),
        None => format!(".{p}.icloud"),
    }
}

fn real_name(local: &str) -> Option<String> {
    let (d, n) = local.rsplit_once('/').map_or(("", local), |(d, n)| (d, n));
    let n = n.strip_prefix('.')?.strip_suffix(".icloud")?;
    Some(if d.is_empty() { n.to_string() } else { format!("{d}/{n}") })
}

impl Client {
    fn new(root: PathBuf) -> Client {
        std::fs::create_dir_all(&root).unwrap();
        Client { root, known: BTreeSet::new(), partial: BTreeSet::new() }
    }

    fn write(&self, p: &str, bytes: &[u8]) {
        let f = self.root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, bytes).unwrap();
    }

    fn remove(&self, p: &str) {
        let _ = std::fs::remove_file(self.root.join(p));
        let _ = std::fs::remove_file(self.root.join(placeholder(p)));
    }

    /// One round of the client's work. `trash` collects what deletions removed from the cloud.
    fn pump(&mut self, cloud: &mut Cloud, trash: &mut Vec<(String, Vec<u8>)>, profile: &Profile, chaos: &Chaos, rng: &mut Rng) {
        // Finish files written cut short last time.
        for p in std::mem::take(&mut self.partial) {
            if let Some(b) = cloud.get(&p) {
                self.write(&p, b);
            }
        }
        let mut local = Vec::new();
        walk(&self.root, &self.root, &mut local);
        let mut here: BTreeSet<String> = BTreeSet::new();
        let mut waiting: BTreeSet<String> = BTreeSet::new();
        for p in local {
            match real_name(&p).filter(|_| profile.placeholders) {
                Some(real) => {
                    waiting.insert(real.clone());
                    here.insert(real);
                }
                None => {
                    here.insert(p);
                }
            }
        }
        // Up: new local files go to the cloud; local deletions remove them there.
        for p in &here {
            if !self.known.contains(p) && !cloud.contains_key(p) && !waiting.contains(p) && !rng.chance(chaos.lag) {
                cloud.insert(p.clone(), std::fs::read(self.root.join(p)).unwrap());
                self.known.insert(p.clone());
            }
        }
        for p in self.known.clone() {
            if !here.contains(&p) {
                if let Some(b) = cloud.remove(&p) {
                    trash.push((p.clone(), b));
                }
                self.known.remove(&p);
            }
        }
        // Down: deletions elsewhere remove local files; new cloud files arrive.
        for p in self.known.clone() {
            if !cloud.contains_key(&p) {
                self.remove(&p);
                self.known.remove(&p);
            }
        }
        for (p, b) in cloud.iter() {
            if here.contains(p) {
                if waiting.contains(p) && !rng.chance(chaos.lag) {
                    // The placeholder is downloaded now.
                    let _ = std::fs::remove_file(self.root.join(placeholder(p)));
                    self.write(p, b);
                }
                self.known.insert(p.clone());
                continue;
            }
            if self.known.contains(p) || rng.chance(chaos.lag) {
                continue;
            }
            if profile.placeholders && rng.chance(50) {
                self.write(&placeholder(p), b"");
            } else if b.len() > 4 && rng.chance(chaos.half_written) {
                self.write(p, &b[..b.len() / 2]);
                self.partial.insert(p.clone());
            } else {
                self.write(p, b);
            }
            self.known.insert(p.clone());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// A small world: devices, their folders and clients, one cloud

struct Device {
    session: Session,
    store: FolderStore,
    client: Client,
}

struct World {
    dir: PathBuf,
    profile: Profile,
    chaos: Chaos,
    rng: Rng,
    cloud: Cloud,
    trash: Vec<(String, Vec<u8>)>,
    devices: Vec<Device>,
    /// Files that aren't ours (the clients' own files, conflict copies): never to be touched.
    foreign: BTreeMap<String, Vec<u8>>,
    clock: u64,
}

const KEYS: [&str; 6] = ["pos/id:urn:uuid:b1", "pos/id:urn:uuid:b2", "pos/file:Ünïcode book (1).epub", "pos/id:b4", "pos/id:b5", "setting/theme"];

impl World {
    fn new(name: &str, profile: Profile, chaos: Chaos, seed: u64, devices: usize) -> World {
        let dir = temp(&format!("{name}-{}-{seed}", profile.name.replace(' ', "")));
        let mut w = World { dir, profile, chaos, rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), cloud: Cloud::new(), trash: vec![], devices: vec![], foreign: BTreeMap::new(), clock: NOW };
        for h in profile.housekeeping {
            // Windows has no names with control characters (iCloud's `Icon\r` exists only on a Mac).
            if cfg!(windows) && h.contains('\r') {
                continue;
            }
            w.foreign.insert((*h).to_string(), b"client data".to_vec());
            w.cloud.insert((*h).to_string(), b"client data".to_vec());
        }
        // The person's own files next to the sync folder's contents.
        w.foreign.insert("Notes.txt".into(), b"my notes".to_vec());
        w.cloud.insert("Notes.txt".into(), b"my notes".to_vec());
        for _ in 0..devices {
            w.add_device();
        }
        w
    }

    fn add_device(&mut self) -> usize {
        let i = self.devices.len();
        let id = format!("{:08x}-0000-4000-8000-{:012x}", self.rng.next() as u32, i);
        let local = self.dir.join(format!("device{i}"));
        let session = Session::open(self.dir.join(format!("state{i}.txt")), &id).unwrap();
        self.devices.push(Device { session, store: FolderStore::new(&local), client: Client::new(local) });
        i
    }

    fn pump(&mut self, i: usize) {
        let d = &mut self.devices[i];
        d.client.pump(&mut self.cloud, &mut self.trash, &self.profile, &self.chaos, &mut self.rng);
    }

    fn sync(&mut self, i: usize) -> Outcome {
        self.clock += MINUTE;
        let d = &self.devices[i];
        d.session.run(&d.store, self.clock + i as u64)
    }

    fn sync_ok(&mut self, i: usize) {
        match self.sync(i) {
            Outcome::Done(_) => {}
            other => panic!("{}: device {i} sync failed: {}", self.profile.name, other.json()),
        }
    }

    /// A conflict copy of one of our files, made by the client. Its content is our file with
    /// every key renamed, so if it were ever read the wrong keys would show up everywhere.
    fn conflict_copy(&mut self) {
        let ours: Vec<String> = self.cloud.keys().filter(|p| p.starts_with("devices/") && p.ends_with(".seg")).cloned().collect();
        if ours.is_empty() {
            return;
        }
        let p = &ours[self.rng.below(ours.len() as u64) as usize];
        let (stem, _) = p.rsplit_once('.').unwrap();
        let copy = (self.profile.conflict)(stem, "seg");
        let bytes = String::from_utf8_lossy(&self.cloud[p]).replace("pos/", "pos/ghost-").replace("setting/", "setting/ghost-").into_bytes();
        self.foreign.insert(copy.clone(), bytes.clone());
        self.cloud.insert(copy, bytes);
    }

    fn restore_from_trash(&mut self) {
        for (p, b) in std::mem::take(&mut self.trash) {
            self.cloud.entry(p).or_insert(b);
        }
    }

    /// Random reading, syncing and client work.
    fn live(&mut self, rounds: usize) {
        for round in 0..rounds {
            let i = self.rng.below(self.devices.len() as u64) as usize;
            for _ in 0..1 + self.rng.below(3) {
                let key = KEYS[self.rng.below(KEYS.len() as u64) as usize];
                let value = if key.starts_with("setting/") { ["paper", "sepia", "night", "nordic"][self.rng.below(4) as usize].to_string() } else { format!("{} 0.{:05}", self.rng.below(40), self.rng.below(100_000)) };
                self.clock += 1_000;
                self.devices[i].session.set(key, Some(&value), self.clock);
            }
            if self.rng.chance(60) {
                self.sync_ok(i);
            }
            for j in 0..self.devices.len() {
                if self.rng.chance(70) {
                    self.pump(j);
                }
            }
            if self.rng.chance(self.chaos.conflicts) {
                self.conflict_copy();
            }
            if round % 7 == 6 && self.rng.chance(self.chaos.restore) {
                self.restore_from_trash();
            }
        }
    }

    /// Everyone online, clients caught up, a few syncs each.
    fn settle(&mut self) {
        self.chaos = Chaos::default();
        for _ in 0..4 {
            for i in 0..self.devices.len() {
                self.pump(i);
                self.sync_ok(i);
                self.pump(i);
            }
            for i in 0..self.devices.len() {
                self.pump(i);
            }
        }
    }

    fn check(&self) {
        let name = self.profile.name;
        let first = self.devices[0].session.values();
        for (i, d) in self.devices.iter().enumerate() {
            let v = d.session.values();
            assert_eq!(v, first, "{name}: device {i} differs from device 0");
            assert!(!v.keys().any(|k| k.contains("ghost-")), "{name}: a conflict copy was read: {v:?}");
        }
        // N1: everything that isn't ours is still there, unchanged, in the cloud and on every device.
        for (p, b) in &self.foreign {
            assert_eq!(self.cloud.get(p), Some(b), "{name}: {p:?} was changed or removed in the cloud");
        }
        // Ours: only well-formed names in device folders (L10).
        for p in self.cloud.keys().filter(|p| !self.foreign.contains_key(*p)) {
            let parts: Vec<&str> = p.split('/').collect();
            assert!(parts.len() == 3 && parts[0] == "devices", "{name}: unexpected file {p}");
            let n = parts[2];
            let (stem, ext) = n.split_at(25);
            assert!(ext == ".seg" && stem.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-'), "{name}: bad name {n}");
        }
    }
}

fn run_every_provider(name: &str, chaos: Chaos, seeds: u64, rounds: usize) {
    for profile in PROFILES {
        for seed in 1..=seeds {
            let mut w = World::new(name, profile, chaos, seed, 3);
            w.live(rounds);
            w.settle();
            w.check();
            let _ = std::fs::remove_dir_all(&w.dir);
        }
    }
}

#[test]
fn conflict_copies_from_every_client_are_ignored() {
    run_every_provider("conflicts", Chaos { conflicts: 40, ..Chaos::default() }, 12, 40);
}

#[test]
fn slow_and_out_of_order_clients_still_converge() {
    run_every_provider("slow", Chaos { lag: 70, ..Chaos::default() }, 12, 50);
}

#[test]
fn files_restored_from_the_trash_change_nothing() {
    run_every_provider("trash", Chaos { restore: 100, lag: 20, ..Chaos::default() }, 12, 50);
}

#[test]
fn half_written_files_are_skipped() {
    run_every_provider("half", Chaos { half_written: 40, ..Chaos::default() }, 12, 40);
}

#[test]
fn only_our_own_files_are_touched_with_every_provider() {
    run_every_provider("everything", ALL_CHAOS, 25, 60);
}

#[test]
fn segment_names_are_lower_case_and_short() {
    // `check` asserts the names; this runs it once more with many devices.
    for profile in PROFILES {
        let mut w = World::new("names", profile, Chaos::default(), 7, 6);
        w.live(30);
        w.settle();
        w.check();
    }
}

#[test]
fn icloud_placeholders_are_waited_for() {
    let icloud = PROFILES[2];
    for seed in 1..=30 {
        let mut w = World::new("icloud", icloud, Chaos { lag: 60, ..Chaos::default() }, seed, 2);
        w.live(30);
        w.settle();
        w.check();
    }
}

#[test]
fn files_not_downloaded_yet_are_retried() {
    // A device sees a placeholder, syncs (waits), then the file arrives and the next sync reads it.
    let icloud = PROFILES[2];
    let mut w = World::new("ondemand", icloud, Chaos::default(), 1, 2);
    w.devices[0].session.set("pos/id:b1", Some("7 0.25000"), NOW);
    w.sync_ok(0);
    w.pump(0);
    // Device 1's client only puts placeholders down this time.
    let ours: Vec<String> = w.cloud.keys().filter(|p| p.starts_with("devices/")).cloned().collect();
    for p in &ours {
        w.devices[1].client.write(&placeholder(p), b"");
        w.devices[1].client.known.insert(p.clone());
    }
    match w.sync(1) {
        Outcome::Done(r) => assert!(r.waiting > 0, "placeholders should be waited for"),
        o => panic!("{}", o.json()),
    }
    assert_eq!(w.devices[1].session.get("pos/id:b1"), None);
    w.pump(1); // downloads them
    w.sync_ok(1);
    assert_eq!(w.devices[1].session.get("pos/id:b1").as_deref(), Some("7 0.25000"));
}

#[test]
fn apple_icloud_container_needs_no_setup() {
    // The app's iCloud container is a folder like any other, with placeholders: two devices
    // that never configured anything meet there.
    let mut w = World::new("container", PROFILES[2], Chaos { lag: 30, ..Chaos::default() }, 3, 2);
    w.devices[0].session.set("pos/id:anna", Some("12 0.28000"), NOW);
    w.sync_ok(0);
    w.settle();
    assert_eq!(w.devices[1].session.get("pos/id:anna").as_deref(), Some("12 0.28000"));
    w.check();
}

#[test]
fn a_new_device_gets_everything_through_every_provider() {
    for profile in PROFILES {
        let mut w = World::new("newdevice", profile, ALL_CHAOS, 11, 2);
        w.live(80);
        w.settle();
        let late = w.add_device();
        w.settle();
        assert_eq!(w.devices[late].session.values(), w.devices[0].session.values(), "{}", profile.name);
        w.check();
    }
}

#[test]
fn the_later_page_turn_wins_through_every_provider() {
    for profile in PROFILES {
        let mut w = World::new("later", profile, Chaos { lag: 40, ..Chaos::default() }, 5, 2);
        w.devices[0].session.set("pos/id:same", Some("3 0.10000"), NOW + 10 * MINUTE);
        w.devices[1].session.set("pos/id:same", Some("4 0.90000"), NOW + 11 * MINUTE);
        w.settle();
        for d in &w.devices {
            assert_eq!(d.session.get("pos/id:same").as_deref(), Some("4 0.90000"), "{}", profile.name);
        }
    }
}

#[test]
fn moving_to_another_provider_keeps_everything() {
    let mut old = World::new("move-old", PROFILES[1], Chaos::default(), 2, 2);
    old.live(40);
    old.settle();
    let before = old.devices[0].session.values();
    // Both devices choose a new, empty place (what the app does when the place changes).
    let new_dir = temp("move-new");
    for (i, d) in old.devices.iter().enumerate() {
        d.session.join_library();
        match d.session.run(&FolderStore::new(&new_dir), NOW + 10_000 * MINUTE + i as u64) {
            Outcome::Done(_) => {}
            o => panic!("{}", o.json()),
        }
    }
    let fresh = Session::open(temp("move-fresh").join("state.txt"), "fresh-device").unwrap();
    match fresh.run(&FolderStore::new(&new_dir), NOW + 10_001 * MINUTE) {
        Outcome::Done(_) => {}
        o => panic!("{}", o.json()),
    }
    assert_eq!(fresh.values(), before);
}

// ---------------------------------------------------------------------------------------------
// WebDAV servers

#[derive(Default)]
struct Dav {
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    folders: RefCell<BTreeSet<String>>,
    /// nginx, rclone: replace files even with `If-None-Match: *`.
    replaces: bool,
    /// Percent of requests answered "busy" (429 or 503).
    busy: Cell<u64>,
    /// Can't be reached at all.
    offline: Cell<bool>,
    rng: RefCell<u64>,
    password: &'static str,
}

const DAV_BASE: &str = "https://dav.test/files/anna/Reader/";

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap(), 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn dad(p: &str) -> &str {
    p.trim_end_matches('/').rsplit_once('/').map_or("", |(a, _)| a)
}

impl Dav {
    fn new(password: &'static str) -> Dav {
        let d = Dav { password, rng: RefCell::new(0x2545_F491_4F6C_DD1D), ..Dav::default() };
        d.folders.borrow_mut().insert("/files".into());
        d.folders.borrow_mut().insert("/files/anna".into());
        d
    }
    fn roll(&self, percent: u64) -> bool {
        let mut r = self.rng.borrow_mut();
        *r ^= *r << 13;
        *r ^= *r >> 7;
        *r ^= *r << 17;
        *r % 100 < percent
    }
}

impl Http for &Dav {
    fn send(&self, r: &Request) -> Result<Response, String> {
        if self.offline.get() {
            return Err("The server can't be reached".into());
        }
        let ok = |status: u16| Ok(Response { status, body: vec![] });
        if self.roll(self.busy.get()) {
            return ok(if self.roll(50) { 429 } else { 503 });
        }
        let auth = r.headers.iter().find(|(k, _)| *k == "Authorization").map(|(_, v)| v.clone()).unwrap_or_default();
        let expected = format!("anna:{}", self.password);
        let b64 = |s: &str| {
            const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::new();
            for c in s.as_bytes().chunks(3) {
                let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
                for i in 0..4 {
                    out.push(if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
                }
            }
            out
        };
        if auth != format!("Basic {}", b64(&expected)) {
            return ok(401);
        }
        let path = decode(r.url.strip_prefix("https://dav.test").ok_or("bad url")?).trim_end_matches('/').to_string();
        match r.method {
            "PROPFIND" => {
                if !self.folders.borrow().contains(&path) {
                    return ok(404);
                }
                let item = |p: &str, dir: bool| format!("<d:response><d:href>{}{}</d:href><d:propstat><d:prop><d:resourcetype>{}</d:resourcetype></d:prop></d:propstat></d:response>", enc(p), if dir { "/" } else { "" }, if dir { "<d:collection/>" } else { "" });
                let mut xml = format!(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">{}"#, item(&path, true));
                for f in self.folders.borrow().iter().filter(|f| dad(f) == path) {
                    xml.push_str(&item(f, true));
                }
                for f in self.files.borrow().keys().filter(|f| dad(f) == path) {
                    xml.push_str(&item(f, false));
                }
                xml.push_str("</d:multistatus>");
                Ok(Response { status: 207, body: xml.into_bytes() })
            }
            "GET" => match self.files.borrow().get(&path) {
                Some(b) => Ok(Response { status: 200, body: b.clone() }),
                None => ok(404),
            },
            "PUT" => {
                if !self.folders.borrow().contains(dad(&path)) {
                    return ok(409);
                }
                let only_new = r.headers.iter().any(|(k, v)| *k == "If-None-Match" && v == "*");
                if only_new && !self.replaces && self.files.borrow().contains_key(&path) {
                    return ok(412);
                }
                let existed = self.files.borrow_mut().insert(path, r.body.clone()).is_some();
                ok(if existed { 204 } else { 201 })
            }
            "MKCOL" => {
                if self.folders.borrow().contains(&path) {
                    return ok(405);
                }
                if !self.folders.borrow().contains(dad(&path)) {
                    return ok(409);
                }
                self.folders.borrow_mut().insert(path);
                ok(201)
            }
            "DELETE" => match self.files.borrow_mut().remove(&path) {
                Some(_) => ok(204),
                None => ok(404),
            },
            m => panic!("unexpected {m}"),
        }
    }
}

fn dav_store<'a>(d: &'a Dav, password: &str) -> WebDavStore<&'a Dav> {
    WebDavStore::new(DAV_BASE, "anna", password, d).unwrap()
}

fn dav_converges(server: &Dav, seed: u64) {
    let dir = temp(&format!("dav-{seed}-{}", server.replaces));
    let sessions: Vec<Session> = (0..3).map(|i| Session::open(dir.join(format!("s{i}.txt")), &format!("dev-{i}")).unwrap()).collect();
    let mut rng = Rng(seed | 1);
    let mut clock = NOW;
    for _ in 0..60 {
        let i = rng.below(3) as usize;
        clock += MINUTE;
        sessions[i].set(KEYS[rng.below(KEYS.len() as u64) as usize], Some(&format!("{} 0.{:05}", rng.below(40), rng.below(100_000))), clock);
        if rng.chance(60) {
            match sessions[i].run(&dav_store(server, "pw"), clock) {
                Outcome::Done(_) => {}
                Outcome::Failed(m) => assert!(server.busy.get() > 0 || server.offline.get(), "unexpected failure: {m}"),
                Outcome::LibraryChanged => panic!("library changed"),
            }
        }
    }
    server.busy.set(0);
    server.offline.set(false);
    for _ in 0..2 {
        for (i, s) in sessions.iter().enumerate() {
            clock += MINUTE;
            match s.run(&dav_store(server, "pw"), clock + i as u64) {
                Outcome::Done(_) => {}
                o => panic!("{}", o.json()),
            }
        }
    }
    for s in &sessions[1..] {
        assert_eq!(s.values(), sessions[0].values());
    }
}

#[test]
fn webdav_server_that_replaces_files_still_converges() {
    for seed in 1..=20 {
        dav_converges(&Dav { replaces: true, ..Dav::new("pw") }, seed);
        dav_converges(&Dav::new("pw"), seed);
    }
}

#[test]
fn a_busy_or_offline_server_loses_nothing() {
    for seed in 1..=20 {
        let busy = Dav::new("pw");
        busy.busy.set(30);
        dav_converges(&busy, seed);
    }
    // A week offline: syncs fail with a plain message, then catch up.
    let server = Dav::new("pw");
    let dir = temp("offline");
    let a = Session::open(dir.join("a.txt"), "dev-a").unwrap();
    let b = Session::open(dir.join("b.txt"), "dev-b").unwrap();
    a.set("pos/id:x", Some("1 0.10000"), NOW);
    assert!(matches!(a.run(&dav_store(&server, "pw"), NOW), Outcome::Done(_)));
    server.offline.set(true);
    for day in 1..=7 {
        a.set("pos/id:x", Some(&format!("{day} 0.50000")), NOW + day * 86_400_000);
        match a.run(&dav_store(&server, "pw"), NOW + day * 86_400_000) {
            Outcome::Failed(m) => assert_eq!(m, "The server can't be reached"),
            o => panic!("{}", o.json()),
        }
    }
    server.offline.set(false);
    server.busy.set(100);
    match a.run(&dav_store(&server, "pw"), NOW + 8 * 86_400_000) {
        Outcome::Failed(m) => assert!(m.contains("busy"), "{m}"),
        o => panic!("{}", o.json()),
    }
    server.busy.set(0);
    assert!(matches!(a.run(&dav_store(&server, "pw"), NOW + 8 * 86_400_000), Outcome::Done(_)));
    assert!(matches!(b.run(&dav_store(&server, "pw"), NOW + 8 * 86_400_000), Outcome::Done(_)));
    assert_eq!(b.get("pos/id:x").as_deref(), Some("7 0.50000"));
}

// ---------------------------------------------------------------------------------------------
// Setup: presets, the connection test, finding folders

#[test]
fn every_preset_makes_a_valid_address() {
    for p in setup::PRESETS {
        let server = if p.id == "webdav" { "https://nas.example.com:5006/Reader" } else { "cloud.example.com" };
        let user = if p.id == "hetzner" { "u123456" } else { "anna@example.com" };
        let address = p.address_for(server, user).unwrap_or_else(|e| panic!("{}: {e}", p.id));
        assert!(address.starts_with("https://") && address.ends_with('/'), "{}: {address}", p.id);
        if p.id != "webdav" {
            assert!(address.ends_with("/Reader/"), "{}: sync must use its own folder: {address}", p.id);
        }
        WebDavStore::new(&address, user, "pw", &Dav::new("pw")).unwrap_or_else(|_| panic!("{}: address refused: {address}", p.id));
    }
    let json = setup::presets_json();
    assert!(json.starts_with('[') && json.contains("\"id\":\"nextcloud\"") && json.contains("\"needsServer\":true"));
}

#[test]
fn the_connection_test_explains_what_is_wrong() {
    let server = Dav::new("right-password");
    match setup::check_store(&dav_store(&server, "wrong-password"), "dev-a", 1) {
        Check::Problem(m) => {
            assert!(m.contains("didn't accept the user name or password"), "{m}");
            assert!(!m.contains("wrong-password"), "a password must never appear in a message");
        }
        c => panic!("{c:?}"),
    }
    assert!(server.files.borrow().is_empty(), "nothing may be written with a wrong password");
    // Plain http to the internet is refused before anything is sent.
    assert!(WebDavStore::new("http://cloud.example.com/Reader/", "anna", "pw", &server).is_err());
    let offline = Dav::new("pw");
    offline.offline.set(true);
    match setup::check_store(&dav_store(&offline, "pw"), "dev-a", 1) {
        Check::Problem(m) => assert!(m.contains("can't be reached"), "{m}"),
        c => panic!("{c:?}"),
    }
    let full = Dav::new("pw");
    full.busy.set(100);
    match setup::check_store(&dav_store(&full, "pw"), "dev-a", 1) {
        Check::Problem(m) => assert!(m.contains("busy"), "{m}"),
        c => panic!("{c:?}"),
    }
}

#[test]
fn the_connection_test_accepts_servers_that_replace_files() {
    let sabre = Dav::new("pw");
    assert_eq!(setup::check_store(&dav_store(&sabre, "pw"), "dev-a", 1), Check::Works { create_only: true });
    let nginx = Dav { replaces: true, ..Dav::new("pw") };
    assert_eq!(setup::check_store(&dav_store(&nginx, "pw"), "dev-a", 1), Check::Works { create_only: false });
    // The test cleans up after itself: only the empty device folder is left.
    assert!(sabre.files.borrow().is_empty() && nginx.files.borrow().is_empty());
    let folder = temp("check-folder");
    assert_eq!(setup::check_store(&FolderStore::new(&folder), "dev-a", 2), Check::Works { create_only: true });
    let mut left = Vec::new();
    walk(&folder, &folder, &mut left);
    assert!(left.is_empty(), "left behind: {left:?}");
}

#[cfg(unix)]
#[test]
fn the_folder_test_finds_read_only_folders() {
    use std::os::unix::fs::PermissionsExt;
    let folder = temp("readonly");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Some CI containers run as root, which can write anyway: then there's nothing to test.
    if std::fs::write(folder.join("probe"), b"x").is_ok() {
        let _ = std::fs::remove_file(folder.join("probe"));
        return;
    }
    match setup::check_store(&FolderStore::new(&folder), "dev-a", 3) {
        Check::Problem(m) => assert!(m.starts_with("Couldn't write to this place"), "{m}"),
        c => panic!("{c:?}"),
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A made-up computer for the folder finder.
#[derive(Default)]
struct FakeEnv {
    vars: HashMap<String, String>,
    files: HashMap<PathBuf, String>,
    dirs: BTreeSet<PathBuf>,
}

impl FakeEnv {
    fn var(mut self, k: &str, v: &str) -> Self {
        self.vars.insert(k.into(), v.into());
        self
    }
    fn file(mut self, p: &str, text: &str) -> Self {
        self.files.insert(PathBuf::from(p), text.into());
        self
    }
    fn dir(mut self, p: &str) -> Self {
        self.dirs.insert(PathBuf::from(p));
        self
    }
}

impl Env for FakeEnv {
    fn var(&self, name: &str) -> Option<String> {
        self.vars.get(name).cloned()
    }
    fn read(&self, path: &Path) -> Option<String> {
        self.files.get(path).cloned()
    }
    fn is_dir(&self, path: &Path) -> bool {
        self.dirs.contains(path)
    }
    fn names(&self, path: &Path) -> Vec<String> {
        self.dirs.iter().filter(|d| d.parent() == Some(path)).filter_map(|d| d.file_name()?.to_str().map(String::from)).collect()
    }
}

fn names(found: &[setup::Found]) -> Vec<(&'static str, String)> {
    found.iter().map(|f| (f.provider, f.path.to_string_lossy().replace('\\', "/"))).collect()
}

#[test]
fn windows_finds_onedrive_dropbox_google_drive_icloud_nextcloud_syncthing() {
    let env = FakeEnv::default()
        .var("USERPROFILE", r"C:\Users\anna")
        .var("APPDATA", r"C:\Users\anna\AppData\Roaming")
        .var("LOCALAPPDATA", r"C:\Users\anna\AppData\Local")
        .var("OneDrive", r"C:\Users\anna\OneDrive")
        .var("OneDriveConsumer", r"C:\Users\anna\OneDrive")
        .var("OneDriveCommercial", r"C:\Users\anna\OneDrive - Firma GmbH")
        .dir(r"C:\Users\anna\OneDrive")
        .dir(r"C:\Users\anna\OneDrive - Firma GmbH")
        .dir(r"C:\Users\anna\iCloudDrive")
        .file(r"C:\Users\anna\AppData\Local\Dropbox\info.json", r#"{"personal": {"path": "C:\\Users\\anna\\Dropbox", "host": 123, "is_team": false}}"#)
        .dir(r"C:\Users\anna\Dropbox")
        .dir(r"G:\My Drive")
        .file(r"C:\Users\anna\AppData\Roaming\Nextcloud\nextcloud.cfg", "[Accounts]\n0\\Folders\\1\\localPath=C:/Users/anna/Nextcloud/\n0\\Folders\\1\\paused=false\n")
        .dir("C:/Users/anna/Nextcloud")
        .file(r"C:\Users\anna\AppData\Local\Syncthing\config.xml", r#"<configuration><folder id="abcd-1234" label="Bücher &amp; mehr" path="C:\Users\anna\Sync" type="sendreceive"></folder></configuration>"#)
        .dir(r"C:\Users\anna\Sync");
    let found = setup::find_folders(Os::Windows, &env);
    let got = names(&found);
    assert_eq!(
        got,
        vec![
            ("onedrive", "C:/Users/anna/OneDrive".to_string()),
            ("onedrive-business", "C:/Users/anna/OneDrive - Firma GmbH".to_string()),
            ("icloud", "C:/Users/anna/iCloudDrive".to_string()),
            ("dropbox", "C:/Users/anna/Dropbox".to_string()),
            ("googledrive", "G:/My Drive".to_string()),
            ("nextcloud", "C:/Users/anna/Nextcloud".to_string()),
            ("syncthing", "C:/Users/anna/Sync".to_string()),
        ]
    );
    assert_eq!(found.last().unwrap().name, "Syncthing: Bücher & mehr");
    let json = setup::found_json(&found);
    assert!(json.contains(r#""name":"OneDrive","root":"C:\\Users\\anna\\OneDrive","path":"C:\\Users\\anna\\OneDrive"#), "{json}");
    // Nothing installed: nothing found, nothing invented.
    assert!(setup::find_folders(Os::Windows, &FakeEnv::default().var("USERPROFILE", r"C:\Users\ben")).is_empty());
    // A folder named in a config file that doesn't exist (any more) isn't offered.
    let stale = FakeEnv::default().var("USERPROFILE", r"C:\Users\ben").var("OneDriveConsumer", r"C:\Users\ben\OneDrive");
    assert!(setup::find_folders(Os::Windows, &stale).is_empty());
}

#[test]
fn mac_finds_icloud_onedrive_google_drive_dropbox_box() {
    let env = FakeEnv::default()
        .var("HOME", "/Users/anna")
        .dir("/Users/anna/Library/Mobile Documents/com~apple~CloudDocs")
        .dir("/Users/anna/Library/CloudStorage")
        .dir("/Users/anna/Library/CloudStorage/OneDrive-Personal")
        .dir("/Users/anna/Library/CloudStorage/OneDrive-FirmaGmbH")
        .dir("/Users/anna/Library/CloudStorage/GoogleDrive-anna@example.com")
        .dir("/Users/anna/Library/CloudStorage/GoogleDrive-anna@example.com/Meine Ablage")
        .dir("/Users/anna/Library/CloudStorage/Dropbox")
        .dir("/Users/anna/Library/CloudStorage/Box-Box");
    let found = setup::find_folders(Os::Mac, &env);
    let got = names(&found);
    let providers: Vec<&str> = got.iter().map(|(p, _)| *p).collect();
    assert_eq!(providers, ["icloud", "onedrive", "onedrive-business", "googledrive", "dropbox", "box"]);
    assert_eq!(got[3].1, "/Users/anna/Library/CloudStorage/GoogleDrive-anna@example.com/Meine Ablage");
}

#[test]
fn linux_finds_dropbox_nextcloud_syncthing_pcloud() {
    let env = FakeEnv::default()
        .var("HOME", "/home/anna")
        .file("/home/anna/.dropbox/info.json", r#"{"personal":{"path":"/home/anna/Dropbox"},"business":{"path":"/home/anna/Dropbox (Firma)"}}"#)
        .dir("/home/anna/Dropbox")
        .dir("/home/anna/Dropbox (Firma)")
        .file("/home/anna/.config/Nextcloud/nextcloud.cfg", "[Accounts]\n0\\FoldersWithPlaceholders\\1\\localPath=/home/anna/Nextcloud/\n")
        .dir("/home/anna/Nextcloud")
        .dir("/home/anna/pCloudDrive")
        .file("/home/anna/.local/state/syncthing/config.xml", r#"<folder id="x" path="/home/anna/Sync" label=""></folder><folder id="y" path="" label="broken"></folder>"#)
        .dir("/home/anna/Sync");
    let found = setup::find_folders(Os::Linux, &env);
    let got = names(&found);
    assert_eq!(
        got,
        vec![
            ("dropbox", "/home/anna/Dropbox".to_string()),
            ("dropbox", "/home/anna/Dropbox (Firma)".to_string()),
            ("nextcloud", "/home/anna/Nextcloud".to_string()),
            ("pcloud", "/home/anna/pCloudDrive".to_string()),
            ("syncthing", "/home/anna/Sync".to_string()),
        ]
    );
}
