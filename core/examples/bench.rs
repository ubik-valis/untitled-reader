//! Measure the core's part of opening a long book: `cargo run --release --example bench [out.epub]`.
//!
//! Builds a 300,000-word EPUB (made-up text, 40 chapters), writes it to `out.epub` if a path is
//! given (the sample the apps open), then times opening it from disk and preparing the first
//! chapter, and reports the process's peak memory.

#[path = "../tests/common/mod.rs"]
mod common;

use reader_core::Book;
use std::time::Instant;

fn peak_rss_mb() -> f64 {
    #[cfg(unix)]
    {
        #[repr(C)]
        struct Timeval {
            sec: i64,
            usec: i64,
        }
        #[repr(C)]
        struct Rusage {
            utime: Timeval,
            stime: Timeval,
            maxrss: i64,
            rest: [i64; 13],
        }
        unsafe extern "C" {
            fn getrusage(who: i32, usage: *mut Rusage) -> i32;
        }
        let mut u: Rusage = unsafe { std::mem::zeroed() };
        unsafe { getrusage(0, &mut u) };
        // Bytes on macOS, kilobytes on Linux.
        if cfg!(target_os = "macos") { u.maxrss as f64 / 1_048_576.0 } else { u.maxrss as f64 / 1024.0 }
    }
    #[cfg(not(unix))]
    {
        0.0
    }
}

fn main() {
    let out = std::env::args().nth(1);
    let bytes = common::novel("A Long Sample Book", 40, 300_000);
    let path = out.clone().unwrap_or_else(|| std::env::temp_dir().join("reader-bench.epub").to_string_lossy().into_owned());
    std::fs::write(&path, &bytes).expect("write the sample");
    let size = bytes.len();
    drop(bytes);
    let before = peak_rss_mb();

    let mut open_ms = Vec::new();
    let mut first_ms = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        let book = Book::open_path(&path, "https://book.local").unwrap();
        open_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        let t = Instant::now();
        let first = &book.meta.spine[0].href;
        let (html, _) = book.resource(first).unwrap();
        let _ = book.resource("__reader/reader.js").unwrap();
        let _ = book.resource("__reader/reader.css").unwrap();
        let _ = book.resource("__reader/settings.css").unwrap();
        first_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        assert!(html.len() > 10_000);
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    println!("sample: {path} ({:.1} MB, 300k words, 40 chapters)", size as f64 / 1_048_576.0);
    println!("open (package + contents): median {:.2} ms", median(&mut open_ms));
    println!("first chapter + reader files: median {:.2} ms", median(&mut first_ms));
    println!("peak memory: {:.1} MB (of which before opening: {:.1} MB)", peak_rss_mb(), before);
}
