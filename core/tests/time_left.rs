//! Time left in the status line: the reading speed learnt from page turns (core/src/pace.rs).
//! One test function, because the speed is one per app (a global) and tests run in parallel.
mod common;
use common::*;
use reader_core::{pace, Book};
use std::time::{Duration, Instant};

const ORIGIN: &str = "readerbook://book";

fn status(json: &str) -> String {
    reader_core::json::parse(json).unwrap().str("status").unwrap().to_string()
}

#[test]
fn time_left_is_learnt_from_page_turns() {
    pace::set("");
    let book = Book::open_bytes(novel("Pace", 3, 9000), ORIGIN).unwrap();
    let words = book.chapter_words(0);
    assert!((2900.0..3200.0).contains(&words), "{words}");
    let pages = 10;
    let per_page = words / pages as f64;
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);

    // Learning: pages left, and redrawing the same page doesn't count as a turn.
    let s = status(&book.status_json_at(0, 0, pages, 0.0, at(0)));
    assert_eq!(s, "9 pages left in chapter · 0%");
    book.status_json_at(0, 0, pages, 0.0, at(5));
    book.status_json_at(0, 0, pages, 0.0, at(30));
    // Turns of 75 s each: the first page was shown at 0 s, so 75 s on it, not 45.
    for p in 1..=5 {
        book.status_json_at(0, p, pages, p as f64 / pages as f64, at(75 * p as u64));
    }
    let learnt = pace::current();
    assert_eq!(learnt.samples, 5);
    let expected = per_page / 1.25;
    assert!((learnt.wpm - expected).abs() < 1.0, "{} vs {expected}", learnt.wpm);
    // Now time: 4 pages left at 75 s = 5 min.
    let s = status(&book.status_json_at(0, 6, pages, 0.6, at(75 * 6)));
    assert!(s.starts_with("5 min left in chapter · "), "{s}");

    // Not samples: going back, jumping ahead, a flick, a long pause, a new layout.
    let before = pace::current();
    book.status_json_at(0, 5, pages, 0.5, at(1000));
    book.status_json_at(0, 8, pages, 0.8, at(1100));
    book.status_json_at(0, 9, pages, 0.9, at(1101));
    book.status_json_at(1, 0, 12, 0.0, at(5000));
    book.status_json_at(1, 1, 14, 0.1, at(5060));
    assert_eq!(pace::current(), before);
    // The last page of a chapter to the first of the next is a turn.
    book.status_json_at(1, 13, 14, 1.0, at(6000));
    book.status_json_at(2, 0, 10, 0.0, at(6060));
    assert_eq!(pace::current().samples, before.samples + 1);

    // Kept by the app and given back after a restart.
    let kept = pace::get();
    pace::set("");
    assert!(status(&book.status_json_at(2, 0, 10, 0.0, at(7000))).starts_with("9 pages left"));
    pace::set(&kept);
    assert!(status(&book.status_json_at(2, 0, 10, 0.0, at(7001))).contains("min left in chapter"));
    pace::set("");
}
