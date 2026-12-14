//! Speed budgets. Each test fails if the work takes longer than its budget, which is set well
//! above what a slow CI machine needs, so a failure means something got much slower.
//! Run in release mode:  cargo test --release --test performance -- --ignored --nocapture
mod common;
use common::*;
use reader_core::sync::folder::FolderStore;
use reader_core::sync::session::{position_value, Outcome, Session};
use reader_core::sync::Replica;
use reader_core::{Book, Settings};
use std::time::{Duration, Instant};

const ORIGIN: &str = "readerbook://book";

/// Runs `f` several times and returns the fastest time, so one hiccup doesn't fail the test.
fn best<T>(runs: usize, mut f: impl FnMut() -> T) -> Duration {
    (0..runs)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(f());
            t.elapsed()
        })
        .min()
        .unwrap()
}

fn budget(what: &str, took: Duration, limit_ms: u64) {
    println!("{what}: {:.2} ms (budget {limit_ms} ms)", took.as_secs_f64() * 1000.0);
    assert!(took <= Duration::from_millis(limit_ms), "{what} took {took:?}, budget {limit_ms} ms");
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("ur-perf-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
#[ignore]
fn opening_and_reading_a_long_novel() {
    let bytes = novel("Long", 60, 5_000); // 300,000 words
    budget("open a 300,000-word book", best(5, || Book::open_bytes(bytes.clone(), ORIGIN).unwrap()), 50);
    let book = Book::open_bytes(bytes, ORIGIN).unwrap();
    let hrefs: Vec<String> = book.meta.spine.iter().map(|s| s.href.clone()).collect();
    let mut slowest = Duration::ZERO;
    let all = Instant::now();
    for h in &hrefs {
        let t = Instant::now();
        book.resource(h).unwrap();
        slowest = slowest.max(t.elapsed());
    }
    budget("prepare all 60 chapters", all.elapsed(), 1_500);
    budget("slowest single chapter", slowest, 100);
    // Changing the text size makes every chapter new; turning to the next one must stay quick.
    book.set_settings(Settings { font_size: 24.0, ..Settings::default() });
    budget("first chapter after a settings change", best(3, || book.resource(&hrefs[30]).unwrap()), 100);
}

#[test]
#[ignore]
fn one_enormous_chapter() {
    let bytes = novel("One", 1, 250_000);
    let book = Book::open_bytes(bytes, ORIGIN).unwrap();
    let href = book.meta.spine[0].href.clone();
    budget("prepare a 250,000-word chapter", best(3, || book.resource(&href).unwrap()), 1_000);
}

#[test]
#[ignore]
fn a_book_with_thousands_of_chapters() {
    let bytes = novel("Many", 2_000, 100);
    budget("open a book with 2,000 chapters", best(3, || Book::open_bytes(bytes.clone(), ORIGIN).unwrap()), 300);
    let book = Book::open_bytes(bytes, ORIGIN).unwrap();
    budget("status line deep in the book", best(5, || book.status_json(1_999, 1, 2, 0.5)), 5);
}

#[test]
#[ignore]
fn syncing_a_library_of_ten_thousand_books() {
    let d = temp("library");
    let store = FolderStore::new(d.join("cloud"));
    let big = Session::open(d.join("big.txt"), "big").unwrap();
    let now = 1_765_000_000_000;
    let t = Instant::now();
    let mut slowest = Duration::ZERO;
    for b in 0..10_000u32 {
        let one = Instant::now();
        big.set(&format!("pos/id:urn:uuid:book-{b:05}"), Some(&position_value(b % 40, 0.5)), now + b as u64);
        slowest = slowest.max(one.elapsed());
    }
    budget("record 10,000 positions", t.elapsed(), 4_000);
    // A page turn runs on the app's main thread and must never be noticeable: the whole state is
    // written again by sync on its own thread, not by page turns.
    budget("slowest single page turn", slowest, 100);
    let t = Instant::now();
    big.set("pos/id:urn:uuid:book-00007", Some("3 0.33000"), now + 15_000);
    budget("one page turn in a 10,000-book library", t.elapsed(), 10);
    let t = Instant::now();
    assert!(matches!(big.run(&store, now + 20_000), Outcome::Done(_)));
    budget("first sync of 10,000 positions", t.elapsed(), 3_000);

    // The everyday case: one page turned, in a big library.
    big.set("pos/id:urn:uuid:book-00042", Some("7 0.75000"), now + 30_000);
    let t = Instant::now();
    assert!(matches!(big.run(&store, now + 30_001), Outcome::Done(_)));
    budget("sync one change in a 10,000-book library", t.elapsed(), 500);

    let late = Session::open(d.join("late.txt"), "late").unwrap();
    let t = Instant::now();
    assert!(matches!(late.run(&store, now + 40_000), Outcome::Done(_)));
    budget("a new device reads 10,000 positions", t.elapsed(), 3_000);
    assert_eq!(late.values().len(), 10_000);
    let size: u64 = std::fs::read_dir(d.join("cloud/devices/big")).unwrap().map(|e| e.unwrap().metadata().unwrap().len()).sum();
    println!("cloud files for 10,000 positions: {} KB", size / 1024);
    assert!(size < 4 * 1024 * 1024, "sync files too large: {size} bytes");

    let state = std::fs::read_to_string(d.join("late.txt")).unwrap();
    budget("load the state of a 10,000-book library", best(3, || Replica::load(&state).unwrap()), 300);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
#[ignore]
fn tidying_up_hundreds_of_files() {
    let d = temp("compact");
    let store = FolderStore::new(d.join("cloud"));
    let mut r = Replica::new("busy").unwrap();
    let now = 1_765_000_000_000;
    for i in 0..300u64 {
        r.set(&format!("pos/id:{}", i % 50), &format!("{i} 0.5"), now + i);
        r.sync(&store, now + i).unwrap();
    }
    let t = Instant::now();
    let removed = r.compact(&store, now + 1_000, 16).unwrap();
    budget("tidy up 300 files", t.elapsed(), 3_000);
    println!("removed {removed} files");
    assert!(removed >= 250);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
#[ignore]
fn a_book_with_five_thousand_highlights() {
    use reader_core::annotations::{self, New};
    let d = temp("highlights");
    let store = FolderStore::new(d.join("cloud"));
    let s = Session::open(d.join("a.txt"), "a").unwrap();
    let now = 1_765_000_000_000;
    let mut slowest = Duration::ZERO;
    let t = Instant::now();
    for i in 0..5_000u64 {
        let n = New {
            spine: (i % 40) as u32,
            start: i * 50,
            end: i * 50 + 30,
            progression: 0.5,
            quote: format!("quote number {i} from a long book"),
            color: "yellow".into(),
            note: if i % 5 == 0 { format!("a note on {i}") } else { String::new() },
            ..Default::default()
        };
        let one = Instant::now();
        annotations::add(&s, "id:big", &n, now + i).unwrap();
        slowest = slowest.max(one.elapsed());
    }
    budget("add 5,000 highlights", t.elapsed(), 6_000);
    budget("slowest single highlight", slowest, 100);
    budget("list 5,000 highlights", best(3, || annotations::list(&s, "id:big").len()), 500);
    let t = Instant::now();
    let answer = annotations::apply(&s, None, "id:big", 7, r#"{"op":"list"}"#, now + 10_000);
    budget("the page's list answer for one chapter", t.elapsed(), 300);
    assert!(answer.contains("quote number 7 "));
    let t = Instant::now();
    assert!(matches!(s.run(&store, now + 20_000), Outcome::Done(_)));
    budget("first sync of 5,000 highlights", t.elapsed(), 4_000);
    let b = Session::open(d.join("b.txt"), "b").unwrap();
    let t = Instant::now();
    assert!(matches!(b.run(&store, now + 30_000), Outcome::Done(_)));
    budget("a new device reads 5,000 highlights", t.elapsed(), 4_000);
    assert_eq!(annotations::list(&b, "id:big").len(), 5_000);
    let _ = std::fs::remove_dir_all(&d);
}
