//! The library's details cache (core/src/shelf.rs) with real books, and how fast it is.
mod common;
use common::*;
use reader_core::shelf;
use std::time::Instant;

#[test]
fn a_big_library_shows_at_once_after_the_first_launch() {
    let d = std::env::temp_dir().join(format!("ur-shelf-big-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let books = d.join("books");
    std::fs::create_dir_all(&books).unwrap();
    let cache = d.join("cache");
    let n = 300;
    for i in 0..n {
        std::fs::write(books.join(format!("{i:04}.epub")), novel(&format!("Book {i}"), 3, 600)).unwrap();
    }
    let paths: Vec<_> = (0..n).map(|i| books.join(format!("{i:04}.epub"))).collect();
    let first = Instant::now();
    let infos: Vec<_> = paths.iter().map(|p| shelf::info(&cache, p)).collect();
    let first = first.elapsed();
    assert!(infos.iter().all(|i| i.ok));
    assert_eq!(infos[7].title, "Book 7");
    // Later launches only read the small files. The goal is 5,000 books in under a second;
    // the limit here is looser for shared CI machines (Windows file opening is slow there).
    let again = Instant::now();
    let kept: Vec<_> = paths.iter().map(|p| shelf::info(&cache, p)).collect();
    let again = again.elapsed();
    assert_eq!(kept, infos);
    let per_book = again.as_secs_f64() / n as f64;
    assert!(per_book * 5000.0 < 2.0, "{:.1} ms for 5,000 books (first launch {first:?} for {n})", per_book * 5000.0 * 1000.0);
    let _ = std::fs::remove_dir_all(&d);
}
