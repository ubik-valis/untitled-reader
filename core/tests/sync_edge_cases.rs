//! Sync where things go wrong or get strange: cloned devices, damaged files in the cloud,
//! limits, odd text, highlights changed on two devices at once, a sync folder that vanishes,
//! and long random runs on many devices. Every test checks that nothing is lost and that all
//! devices end up agreeing.

use reader_core::annotations::{self, New};
use reader_core::sync::folder::FolderStore;
use reader_core::sync::session::{Outcome, Session};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const NOW: u64 = 1_765_000_000_000;
const MIN: u64 = 60_000;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ur-edge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn sync(s: &Session, store: &FolderStore, now: u64) {
    match s.run(store, now) {
        Outcome::Done(_) => {}
        other => panic!("sync failed: {}", other.json()),
    }
}

fn device(d: &Path, name: &str) -> Session {
    Session::open(d.join(format!("{name}.txt")), name).unwrap()
}

/// Sync everyone twice, so every change has reached every device.
fn settle(all: &[&Session], store: &FolderStore, now: u64) {
    for round in 0..2 {
        for s in all {
            sync(s, store, now + round);
        }
    }
}

fn all_agree(all: &[&Session]) -> BTreeMap<String, String> {
    let first = all[0].values();
    for s in &all[1..] {
        assert_eq!(s.values(), first, "device {} disagrees with {}", s.device(), all[0].device());
    }
    first
}

#[test]
fn a_device_restored_from_a_backup_of_another_loses_nothing() {
    // A new phone restored from the old phone's backup starts with the same sync state, so the
    // same device id. Both keep reading; every change must still reach the laptop.
    let d = temp("clone");
    let store = FolderStore::new(d.join("cloud"));
    let old = device(&d, "phone");
    old.set("pos/id:a", Some("1 0.10000"), NOW);
    sync(&old, &store, NOW);
    std::fs::copy(d.join("phone.txt"), d.join("restored.txt")).unwrap();
    let _ = std::fs::copy(d.join("phone.journal"), d.join("restored.journal"));
    let new = Session::open(d.join("restored.txt"), "phone").unwrap();
    let laptop = device(&d, "laptop");

    old.set("pos/id:old-only", Some("3 0.30000"), NOW + MIN);
    new.set("pos/id:new-only", Some("4 0.40000"), NOW + MIN);
    sync(&old, &store, NOW + 2 * MIN);
    sync(&new, &store, NOW + 2 * MIN);
    for round in 0..3 {
        for s in [&old, &new, &laptop] {
            let _ = s.run(&store, NOW + (3 + round) * MIN);
        }
    }
    assert_eq!(laptop.get("pos/id:old-only").as_deref(), Some("3 0.30000"), "the old phone's change was lost");
    assert_eq!(laptop.get("pos/id:new-only").as_deref(), Some("4 0.40000"), "the restored phone's change was lost");
}

#[test]
fn damaged_files_in_the_cloud_are_skipped_and_the_rest_arrives() {
    let d = temp("damaged");
    let cloud = d.join("cloud");
    let store = FolderStore::new(&cloud);
    let a = device(&d, "a");
    let b = device(&d, "b");
    a.set("pos/id:x", Some("1 0.50000"), NOW);
    sync(&a, &store, NOW);
    // Someone (or a broken client) writes junk with a proper-looking name, and empties another.
    let dir = cloud.join("devices/evil");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("00000001-0123456789abcdef.seg"), b"UR-SYNC 1\x00\xff garbage \n\n\n").unwrap();
    std::fs::write(dir.join("00000002-fedcba9876543210.seg"), b"").unwrap();
    std::fs::write(dir.join("not-a-segment.txt"), b"hello").unwrap();
    let r = b.run(&store, NOW + MIN);
    assert!(r.is_done(), "junk files must not stop sync: {}", r.json());
    assert_eq!(b.get("pos/id:x").as_deref(), Some("1 0.50000"));
    assert!(b.values().keys().all(|k| k.starts_with("pos/") || k.starts_with("ann/") || k.starts_with("setting/") || k.starts_with("lib")),
        "nothing from the junk was applied: {:?}", b.values());
}

#[test]
fn a_flipped_byte_in_a_real_segment_is_noticed() {
    let d = temp("flip");
    let cloud = d.join("cloud");
    let store = FolderStore::new(&cloud);
    let a = device(&d, "a");
    a.set("pos/id:x", Some("7 0.70000"), NOW);
    sync(&a, &store, NOW);
    let seg = std::fs::read_dir(cloud.join("devices/a")).unwrap().next().unwrap().unwrap().path();
    let mut bytes = std::fs::read(&seg).unwrap();
    let i = bytes.iter().rposition(|&c| c == b'7').unwrap();
    bytes[i] = b'9';
    std::fs::write(&seg, bytes).unwrap();
    let b = device(&d, "b");
    let _ = b.run(&store, NOW + MIN);
    assert_ne!(b.get("pos/id:x").as_deref(), Some("9 0.70000"), "a damaged value must never be taken as real");
}

#[test]
fn keys_and_values_past_the_limits_are_refused_not_stored_half() {
    let d = temp("limits");
    let store = FolderStore::new(d.join("cloud"));
    let a = device(&d, "a");
    let b = device(&d, "b");
    let long_key = format!("ann/{}", "k".repeat(600));
    let long_value = "v".repeat(70 * 1024);
    a.set(&long_key, Some("x"), NOW);
    a.set("ann/id:book/ok/note", Some(&long_value), NOW);
    a.set("pos/id:fine", Some("1 0.00000"), NOW);
    let r = a.run(&store, NOW);
    assert!(r.is_done(), "{}", r.json());
    settle(&[&a, &b], &store, NOW + MIN);
    assert_eq!(b.get("pos/id:fine").as_deref(), Some("1 0.00000"), "normal values still sync");
    assert_eq!(b.get(&long_key), None, "an over-long key must not travel");
    if let Some(v) = b.get("ann/id:book/ok/note") {
        assert_eq!(v, long_value, "a value is never cut short");
    }
}

#[test]
fn any_text_survives_the_trip() {
    let d = temp("text");
    let store = FolderStore::new(d.join("cloud"));
    let a = device(&d, "a");
    let b = device(&d, "b");
    let samples = [
        "line one\nline two\r\nline three",
        "tabs\tand\ttabs",
        "Ünïcödé – 本 📚 عربى עברית",
        "\u{200b}zero width\u{feff}",
        "trailing spaces   ",
        "   leading spaces",
        "back\\slash and \"quotes\" and 'apostrophes'",
        "UR-SYNC 1 looks like a header",
        "",
    ];
    for (i, s) in samples.iter().enumerate() {
        a.set(&format!("ann/id:b/n{i}/note"), Some(s), NOW + i as u64);
    }
    a.set("ann/id:b/key with spaces and ü/note", Some("k"), NOW);
    settle(&[&a, &b], &store, NOW + MIN);
    for (i, s) in samples.iter().enumerate() {
        assert_eq!(b.get(&format!("ann/id:b/n{i}/note")).as_deref(), Some(*s), "sample {i} changed on the way");
    }
    assert_eq!(b.get("ann/id:b/key with spaces and ü/note").as_deref(), Some("k"));
}

fn highlight(quote: &str) -> New {
    New { spine: 2, start: 10, end: 20, progression: 0.1, quote: quote.into(), color: "yellow".into(), ..Default::default() }
}

#[test]
fn a_highlight_changed_on_two_devices_keeps_both_changes() {
    // The phone recolours it while the laptop, offline, writes a note: both survive.
    let d = temp("ann-merge");
    let store = FolderStore::new(d.join("cloud"));
    let phone = device(&d, "phone");
    let laptop = device(&d, "laptop");
    let id = annotations::add(&phone, "id:book", &highlight("a sentence"), NOW).unwrap();
    settle(&[&phone, &laptop], &store, NOW);
    annotations::set_color(&phone, "id:book", &id, "blue", NOW + MIN);
    annotations::set_note(&laptop, "id:book", &id, "my thought", NOW + 2 * MIN);
    settle(&[&phone, &laptop], &store, NOW + 3 * MIN);
    for s in [&phone, &laptop] {
        let list = annotations::list(s, "id:book");
        let a = list.iter().find(|a| a.id == id).expect("highlight kept");
        assert_eq!((a.color.as_str(), a.note.as_str()), ("blue", "my thought"), "on {}", s.device());
    }
}

#[test]
fn a_highlight_deleted_on_one_device_and_edited_on_another_ends_the_same_everywhere() {
    let d = temp("ann-race");
    let store = FolderStore::new(d.join("cloud"));
    let a = device(&d, "a");
    let b = device(&d, "b");
    let c = device(&d, "c");
    let id = annotations::add(&a, "id:book", &highlight("contested"), NOW).unwrap();
    settle(&[&a, &b, &c], &store, NOW);
    annotations::delete(&a, "id:book", &id, NOW + MIN);
    annotations::set_note(&b, "id:book", &id, "edited while deleted elsewhere", NOW + 2 * MIN);
    settle(&[&a, &b, &c], &store, NOW + 3 * MIN);
    all_agree(&[&a, &b, &c]);
    // The note written last is never silently lost: either the highlight is live with it, or
    // it sits in Recently deleted with it, where it can be restored.
    let l = annotations::list(&c, "id:book");
    let h = l.iter().find(|x| x.id == id).expect("kept, live or in Recently deleted");
    assert_eq!(h.note, "edited while deleted elsewhere");
}

#[test]
fn a_vanished_sync_folder_fails_politely_and_recovers() {
    let d = temp("vanish");
    let cloud = d.join("cloud");
    let store = FolderStore::new(&cloud);
    let a = device(&d, "a");
    a.set("pos/id:x", Some("1 0.10000"), NOW);
    sync(&a, &store, NOW);
    // The cloud client removes the folder (signed out, or the drive was unplugged).
    std::fs::remove_dir_all(&cloud).unwrap();
    std::fs::write(&cloud, b"now a file, not a folder").unwrap();
    a.set("pos/id:x", Some("2 0.20000"), NOW + MIN);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| a.run(&store, NOW + MIN)));
    let r = r.expect("no panic");
    assert!(!r.is_done(), "sync can't succeed without its folder");
    assert_eq!(a.get("pos/id:x").as_deref(), Some("2 0.20000"), "the local change is kept");
    // The folder comes back empty. That looks like a different library, so the app asks first
    // (it could be the wrong folder); once the person says yes, the device fills it again.
    std::fs::remove_file(&cloud).unwrap();
    std::fs::create_dir_all(&cloud).unwrap();
    assert!(matches!(a.run(&store, NOW + 2 * MIN), Outcome::LibraryChanged));
    a.join_library();
    sync(&a, &store, NOW + 2 * MIN);
    let b = device(&d, "b");
    settle(&[&a, &b], &store, NOW + 3 * MIN);
    assert_eq!(b.get("pos/id:x").as_deref(), Some("2 0.20000"));
}

#[cfg(unix)]
#[test]
fn a_read_only_sync_folder_fails_politely() {
    use std::os::unix::fs::PermissionsExt;
    let d = temp("ro");
    let cloud = d.join("cloud");
    std::fs::create_dir_all(&cloud).unwrap();
    std::fs::set_permissions(&cloud, std::fs::Permissions::from_mode(0o555)).unwrap();
    let store = FolderStore::new(&cloud);
    let a = device(&d, "a");
    a.set("pos/id:x", Some("1 0.10000"), NOW);
    let r = a.run(&store, NOW);
    std::fs::set_permissions(&cloud, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !r.is_done() {
        let msg = r.json();
        assert!(!msg.is_empty());
    }
    assert_eq!(a.get("pos/id:x").as_deref(), Some("1 0.10000"));
}

/// Six devices make random changes (places, highlights, notes, deletes) and sync in random
/// order, with compaction kicking in. In the end all agree, and each key holds the value of its
/// last edit.
#[test]
fn many_devices_random_edits_random_order_all_agree() {
    let d = temp("random");
    let store = FolderStore::new(d.join("cloud"));
    let names = ["mac", "iphone", "ipad", "windows", "linux", "android"];
    let devices: Vec<Session> = names.iter().map(|n| device(&d, n)).collect();
    let mut seed = 0x2545f4914f6cdd1du64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut last: BTreeMap<String, (u64, Option<String>)> = BTreeMap::new();
    let mut t = NOW;
    for step in 0..1500 {
        t += 1 + rnd() % 5_000;
        let who = (rnd() % devices.len() as u64) as usize;
        let s = &devices[who];
        match rnd() % 10 {
            0..=5 => {
                let key = format!("pos/id:book{}", rnd() % 12);
                let v = format!("{} 0.{:05}", rnd() % 40, rnd() % 100_000);
                s.set(&key, Some(&v), t);
                last.insert(key, (t, Some(v)));
            }
            6..=7 => {
                let key = format!("ann/id:book{}/h{}/note", rnd() % 3, rnd() % 8);
                let v = format!("note {step} from {}", names[who]);
                s.set(&key, Some(&v), t);
                last.insert(key, (t, Some(v)));
            }
            8 => {
                let key = format!("ann/id:book{}/h{}/note", rnd() % 3, rnd() % 8);
                // People delete only what they see; deleting nothing changes nothing.
                if s.get(&key).is_some() {
                    s.set(&key, None, t);
                    last.insert(key, (t, None));
                }
            }
            _ => {
                let _ = s.run(&store, t);
            }
        }
    }
    let all: Vec<&Session> = devices.iter().collect();
    settle(&all, &store, t + MIN);
    let values = all_agree(&all);
    for (k, (_, v)) in &last {
        assert_eq!(values.get(k), v.as_ref(), "{k}: the last edit must win");
    }
    // Compaction kept the folder small.
    let files: usize = std::fs::read_dir(d.join("cloud/devices"))
        .unwrap()
        .map(|e| std::fs::read_dir(e.unwrap().path()).unwrap().count())
        .sum();
    assert!(files < 6 * 20, "{files} files left after compaction");
}
