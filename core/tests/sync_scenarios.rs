//! Sync in situations real people get into. The random simulator (src/sync/sim.rs) covers
//! crashes and flaky storage; these name the cases one by one.
use reader_core::sync::folder::FolderStore;
use reader_core::sync::session::{position_value, Outcome, Session};
use std::path::PathBuf;

const DAY: u64 = 86_400_000;
const NOW: u64 = 1_765_000_000_000; // December 2025

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ur-scenario-{name}-{}", std::process::id()));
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

#[test]
fn a_device_with_its_clock_years_ahead_cannot_freeze_a_position() {
    let d = temp("clock-ahead");
    let store = FolderStore::new(d.join("cloud"));
    let broken = Session::open(d.join("broken.txt"), "broken").unwrap();
    let phone = Session::open(d.join("phone.txt"), "phone").unwrap();
    let ten_years = 3_650 * DAY;
    broken.set("pos/id:b", Some("2 0.10000"), NOW + ten_years);
    sync(&broken, &store, NOW + ten_years);
    sync(&phone, &store, NOW);
    assert_eq!(phone.get("pos/id:b").as_deref(), Some("2 0.10000"));
    // The phone reads on, with a correct clock. Its newer page must win everywhere.
    phone.set("pos/id:b", Some("9 0.50000"), NOW + 60_000);
    sync(&phone, &store, NOW + 60_000);
    sync(&broken, &store, NOW + ten_years + 1);
    assert_eq!(phone.get("pos/id:b").as_deref(), Some("9 0.50000"));
    assert_eq!(broken.get("pos/id:b").as_deref(), Some("9 0.50000"));
}

#[test]
fn a_device_with_its_clock_at_1970_still_syncs() {
    let d = temp("clock-1970");
    let store = FolderStore::new(d.join("cloud"));
    let old = Session::open(d.join("old.txt"), "old").unwrap();
    let phone = Session::open(d.join("phone.txt"), "phone").unwrap();
    phone.set("pos/id:b", Some("1 0.00000"), NOW);
    sync(&phone, &store, NOW);
    sync(&old, &store, 0);
    old.set("pos/id:b", Some("5 0.25000"), 1_000); // reads on, clock says 1970
    sync(&old, &store, 2_000);
    sync(&phone, &store, NOW + 1);
    assert_eq!(phone.get("pos/id:b").as_deref(), Some("5 0.25000"), "the later edit wins although its clock is wrong");
}

#[test]
fn two_devices_offline_for_weeks_keep_both_books() {
    let d = temp("offline");
    let store = FolderStore::new(d.join("cloud"));
    let laptop = Session::open(d.join("laptop.txt"), "laptop").unwrap();
    let ereader = Session::open(d.join("ereader.txt"), "ereader").unwrap();
    sync(&laptop, &store, NOW);
    sync(&ereader, &store, NOW);
    // Three weeks without a connection: each reads a different book, and both read book "c".
    for day in 0..21 {
        let t = NOW + day * DAY;
        laptop.set("pos/id:a", Some(&position_value(day as u32, 0.5)), t);
        ereader.set("pos/id:b", Some(&position_value(day as u32, 0.25)), t + 1_000);
        laptop.set("pos/id:c", Some(&position_value(1, day as f64 / 21.0)), t + 2_000);
    }
    ereader.set("pos/id:c", Some("30 0.90000"), NOW + 21 * DAY); // read c last, on the e-reader
    sync(&laptop, &store, NOW + 22 * DAY);
    sync(&ereader, &store, NOW + 22 * DAY + 1);
    sync(&laptop, &store, NOW + 22 * DAY + 2);
    for s in [&laptop, &ereader] {
        assert_eq!(s.get("pos/id:a"), Some(position_value(20, 0.5)));
        assert_eq!(s.get("pos/id:b"), Some(position_value(20, 0.25)));
        assert_eq!(s.get("pos/id:c").as_deref(), Some("30 0.90000"), "the most recent reading wins");
    }
}

#[test]
fn a_removed_position_stays_removed_on_every_device() {
    let d = temp("delete");
    let store = FolderStore::new(d.join("cloud"));
    let a = Session::open(d.join("a.txt"), "a").unwrap();
    let b = Session::open(d.join("b.txt"), "b").unwrap();
    a.set("pos/id:x", Some("3 0.50000"), NOW);
    sync(&a, &store, NOW);
    sync(&b, &store, NOW + 1);
    b.set("pos/id:x", None, NOW + 10);
    sync(&b, &store, NOW + 11);
    sync(&a, &store, NOW + 12);
    assert_eq!(a.get("pos/id:x"), None);
    // Many syncs and tidy-ups later, the old value doesn't come back from an old file.
    for i in 0..40 {
        sync(&a, &store, NOW + 100 + i);
        sync(&b, &store, NOW + 200 + i);
    }
    let late = Session::open(d.join("late.txt"), "late").unwrap();
    sync(&late, &store, NOW + 1_000);
    assert_eq!(late.get("pos/id:x"), None);
}

#[test]
fn many_devices_one_library() {
    let d = temp("many");
    let store = FolderStore::new(d.join("cloud"));
    let devices: Vec<Session> = (0..8).map(|i| Session::open(d.join(format!("d{i}.txt")), &format!("device-{i}")).unwrap()).collect();
    for round in 0..10u64 {
        for (i, s) in devices.iter().enumerate() {
            s.set(&format!("pos/id:book{}", (i as u64 + round) % 12), Some(&position_value(round as u32, 0.5)), NOW + round * 1_000 + i as u64);
            sync(s, &store, NOW + round * 1_000 + i as u64);
        }
    }
    for s in &devices {
        sync(s, &store, NOW + 100_000);
    }
    let first = devices[0].values();
    assert!(devices.iter().all(|s| s.values() == first));
    assert_eq!(first.len(), 12);
}
