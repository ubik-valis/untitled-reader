//! Cross-platform end-to-end test: one sync folder is passed from real Windows to Linux to macOS
//! and back to Windows (`.github/workflows/cross-platform.yml`). Each machine reads what the
//! others wrote, checks it, and adds its own changes, through the same core every app uses.
//! This proves the files are the same on every system: names, line endings, text encoding,
//! case, path separators and clocks.
//!
//! Run one step with `CROSS_DIR=<folder> CROSS_STEP=<step> cargo test --test cross_platform --
//! --ignored`. The folder holds `cloud/` (the shared sync folder) and `state-<device>/` (each
//! device's own state, as the app keeps it). `relay_on_one_machine` runs all four steps here.
//! Scenarios X1–X6 in docs/SYNC-SCENARIOS.md.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reader_core::reading;
use reader_core::sync::folder::FolderStore;
use reader_core::sync::session::{Outcome, Session};

const BOOK_A: &str = "id:urn:uuid:4f1c2d3e-aaaa-4bbb-8ccc-000000000001";
const BOOK_B: &str = "id:http://www.gutenberg.org/84";
/// A book whose key has non-ASCII letters (an EPUB without an identifier, keyed by its file name).
const BOOK_C: &str = "file:Grüße aus Köln – Über Straßen.epub";

/// Times in milliseconds: each step is later than the one before, like real use.
const T0: u64 = 1_797_200_000_000;

struct Device {
    name: &'static str,
    id: &'static str,
}

const WINDOWS: Device = Device { name: "windows", id: "1d3b1a2c-0000-4000-8000-00000000a001" };
const LINUX: Device = Device { name: "linux", id: "1d3b1a2c-0000-4000-8000-00000000a002" };
const MAC: Device = Device { name: "mac", id: "1d3b1a2c-0000-4000-8000-00000000a003" };

fn open(dir: &Path, d: &Device) -> Session {
    Session::open(dir.join(format!("state-{}", d.name)).join("sync-state.txt"), d.id).expect("open the device's sync state")
}

fn sync(s: &Session, dir: &Path, now: u64) -> BTreeMap<String, String> {
    match s.run(&FolderStore::new(dir.join("cloud")), now) {
        Outcome::Done(_) => s.values(),
        other => panic!("sync failed: {other:?}"),
    }
}

/// Every file in the shared folder: only this app's own names, never a temporary file left over.
fn check_cloud(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let root = dir.join("cloud");
    walk(&root, &root, &mut names);
    for n in &names {
        let file = n.rsplit('/').next().unwrap();
        let ours = n.starts_with("devices/") && file.len() == 29 && file.ends_with(".seg") && file[..8].bytes().all(|b| b.is_ascii_digit()) && file.as_bytes()[8] == b'-' && file[9..25].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let foreign = n.starts_with("other-app/") || n.contains("conflicted copy") || n.ends_with("desktop.ini");
        assert!(ours || foreign, "unexpected file in the sync folder: {n}");
    }
    names
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, out);
        } else {
            out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
}

fn pos(v: &BTreeMap<String, String>, book: &str) -> Option<String> {
    v.get(&format!("pos/{book}")).cloned()
}

/// Step 1, Windows: a new library. Reads two books, picks Night, sets a weekly goal and reads
/// for 25 minutes late in the evening.
fn windows_first(dir: &Path) {
    let s = open(dir, &WINDOWS);
    s.set(&format!("pos/{BOOK_A}"), Some("3 0.25000"), T0);
    s.set(&format!("pos/{BOOK_C}"), Some("1 0.10000"), T0 + 1);
    s.set("setting/theme", Some("night"), T0 + 2);
    s.set("goal/time", Some("week 60"), T0 + 3);
    s.set("goal/rhythm", Some("days"), T0 + 4);
    reading::record(&s, "2026-12-14", 23, BOOK_A, 25 * 60, T0 + 5);
    // A Windows sync client's own file in the folder: must be left alone.
    std::fs::create_dir_all(dir.join("cloud")).unwrap();
    std::fs::write(dir.join("cloud").join("desktop.ini"), "[.ShellClassInfo]\r\n").unwrap();
    let v = sync(&s, dir, T0 + 10);
    assert_eq!(v.get("setting/theme").map(String::as_str), Some("night"));
    let files = check_cloud(dir);
    assert!(files.iter().any(|f| f.starts_with(&format!("devices/{}/", WINDOWS.id))), "{files:?}");
}

/// Step 2, Linux: joins the same folder. Sees everything from Windows, reads on in book A,
/// starts book B, reads 20 minutes the next morning, and adds a conflict copy as a sync client
/// would.
fn linux_second(dir: &Path) {
    let s = open(dir, &LINUX);
    let v = sync(&s, dir, T0 + 60_000);
    assert_eq!(pos(&v, BOOK_A).as_deref(), Some("3 0.25000"), "Windows' place in book A");
    assert_eq!(pos(&v, BOOK_C).as_deref(), Some("1 0.10000"), "a non-ASCII book key survives");
    assert_eq!(v.get("setting/theme").map(String::as_str), Some("night"));
    assert_eq!(v.get("goal/time").map(String::as_str), Some("week 60"));
    s.set(&format!("pos/{BOOK_A}"), Some("4 0.50000"), T0 + 70_000);
    s.set(&format!("pos/{BOOK_B}"), Some("2 0.75000"), T0 + 70_001);
    reading::record(&s, "2026-12-15", 8, BOOK_B, 20 * 60, T0 + 70_002);
    sync(&s, dir, T0 + 80_000);
    // Dropbox-style conflict copy of one of Linux' own files, with different content.
    let mine = dir.join("cloud").join("devices").join(LINUX.id);
    let seg = std::fs::read_dir(&mine).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "seg")).unwrap();
    let copy = seg.with_file_name(format!("{} (Anna's conflicted copy 2026-12-15).seg", seg.file_stem().unwrap().to_string_lossy()));
    std::fs::write(copy, b"UR-SEGMENT garbage that must never be read\n").unwrap();
    check_cloud(dir);
}

/// Step 3, macOS: a third device. Sees both, switches the theme to Nordic, deletes book C's
/// place (the book was removed) and checks the reading summary adds up both devices.
fn mac_third(dir: &Path) {
    let s = open(dir, &MAC);
    let v = sync(&s, dir, T0 + 120_000);
    assert_eq!(pos(&v, BOOK_A).as_deref(), Some("4 0.50000"), "Linux' later place wins");
    assert_eq!(pos(&v, BOOK_B).as_deref(), Some("2 0.75000"));
    let sum = reading::summary(&v, "2026-12-15").unwrap();
    assert_eq!(sum.week, 45 * 60, "25 minutes on Windows + 20 on Linux, same week");
    assert_eq!(sum.today, 20 * 60);
    assert_eq!(sum.rhythm.count, 2, "read on two days in a row, on two systems");
    assert_eq!(sum.message, "This week: 45 of 60 minutes.");
    s.set("setting/theme", Some("nordic"), T0 + 130_000);
    s.set(&format!("pos/{BOOK_C}"), None, T0 + 130_001);
    reading::record(&s, "2026-12-15", 20, BOOK_B, 16 * 60, T0 + 130_002);
    sync(&s, dir, T0 + 140_000);
    check_cloud(dir);
}

/// Step 4, Windows again, with the state it kept from step 1: gets every change, and the
/// weekly goal is reached from three systems' reading.
fn windows_last(dir: &Path) {
    let s = open(dir, &WINDOWS);
    let v = sync(&s, dir, T0 + 200_000);
    assert_eq!(pos(&v, BOOK_A).as_deref(), Some("4 0.50000"));
    assert_eq!(pos(&v, BOOK_B).as_deref(), Some("2 0.75000"));
    assert_eq!(pos(&v, BOOK_C), None, "the Mac removed book C's place");
    assert_eq!(v.get("setting/theme").map(String::as_str), Some("nordic"));
    assert!(!v.keys().chain(v.values()).any(|x| x.contains("garbage")), "a conflict copy was read");
    let sum = reading::summary(&v, "2026-12-15").unwrap();
    assert_eq!(sum.week, 61 * 60);
    assert_eq!(sum.message, "Weekly goal reached.");
    let files = check_cloud(dir);
    for d in [&WINDOWS, &LINUX, &MAC] {
        assert!(files.iter().any(|f| f.starts_with(&format!("devices/{}/", d.id)) && f.ends_with(".seg")), "{} wrote nothing: {files:?}", d.name);
    }
    assert!(files.iter().any(|f| f == "desktop.ini"), "a sync client's file was removed");
}


fn run_step(dir: &Path, step: &str) {
    match step {
        "windows-1" => windows_first(dir),
        "linux-2" => linux_second(dir),
        "mac-3" => mac_third(dir),
        "windows-4" => windows_last(dir),
        other => panic!("unknown CROSS_STEP {other}"),
    }
}

/// One step on this machine, from the workflow.
#[test]
#[ignore = "run by .github/workflows/cross-platform.yml with CROSS_DIR and CROSS_STEP"]
fn relay_step() {
    let dir = PathBuf::from(std::env::var("CROSS_DIR").expect("CROSS_DIR"));
    let step = std::env::var("CROSS_STEP").expect("CROSS_STEP");
    std::fs::create_dir_all(&dir).unwrap();
    run_step(&dir, &step);
    println!("{step}: ok, {} files in the sync folder", check_cloud(&dir).len());
}

/// All four steps on one machine, in every normal test run.
#[test]
fn relay_on_one_machine() {
    let dir = std::env::temp_dir().join(format!("ur-cross-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for step in ["windows-1", "linux-2", "mac-3", "windows-4"] {
        run_step(&dir, step);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
