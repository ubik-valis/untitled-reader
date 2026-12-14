//! Test-only server for the end-to-end page tests (scripts/e2e-page-tests.py). It plays the app:
//! serves a book's chapters through the core exactly as the apps do (page rules included),
//! passes the page's highlight messages to the core, and syncs them to a second device through a
//! folder. Listens on 127.0.0.1 only. Not part of any app.
//!
//! Usage: e2e_server <book.epub> <port> <work dir> <tests.js>

use reader_core::annotations;
use reader_core::sync::folder::FolderStore;
use reader_core::sync::session::Session;
use reader_core::Book;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const BOOK: &str = "id:e2e";

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (epub, port, work, tests) = (&a[1], &a[2], PathBuf::from(&a[3]), PathBuf::from(&a[4]));
    let origin = format!("http://127.0.0.1:{port}");
    let book = Book::open_path(epub, &origin).expect("test book opens");
    let device_a = Session::open(work.join("a.txt"), "e2e-a").unwrap();
    let device_b = Session::open(work.join("b.txt"), "e2e-b").unwrap();
    let cloud = FolderStore::new(work.join("cloud"));
    let listener = TcpListener::bind(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
    println!("listening on {origin}");
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if let Some(code) = handle(stream, &book, &tests, &device_a, &device_b, &cloud) {
            std::process::exit(code);
        }
    }
}

fn handle(mut s: TcpStream, book: &Book, tests: &PathBuf, a: &Session, b: &Session, cloud: &FolderStore) -> Option<i32> {
    let mut r = BufReader::new(s.try_clone().ok()?);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).ok()? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).ok()?;
    let body = String::from_utf8_lossy(&body).to_string();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));

    let (status, mime, out): (u16, String, Vec<u8>) = match (method.as_str(), path) {
        ("POST", "/__test/result") => {
            println!("{body}");
            reply(&mut s, 200, "text/plain", b"ok");
            return Some(if body.starts_with("PASS") { 0 } else { 1 });
        }
        ("POST", "/__test/log") => {
            println!("page: {body}");
            (200, "text/plain".into(), b"ok".to_vec())
        }
        ("POST", "/__test/bridge") => {
            let spine: u32 = query.strip_prefix("spine=").and_then(|v| v.parse().ok()).unwrap_or(0);
            let answer = annotations::apply(a, Some(&book.meta), BOOK, spine, &body, now());
            (200, "application/json".into(), answer.into_bytes())
        }
        ("POST", "/__test/settings") => {
            book.set_settings(reader_core::Settings::parse(&body));
            (200, "text/plain".into(), b"ok".to_vec())
        }
        ("POST", "/__test/search") => (200, "application/json".into(), book.search_json(&body).into_bytes()),
        ("GET", "/__test/sync") => {
            let t = now();
            for _ in 0..2 {
                let _ = a.run(cloud, t);
                let _ = b.run(cloud, t);
            }
            let quotes: Vec<String> = annotations::list(b, BOOK)
                .iter()
                .filter(|x| x.deleted.is_none())
                .map(|x| format!("{}|{}|{}", x.color, x.quote, x.note))
                .collect();
            (200, "text/plain".into(), quotes.join("\n").into_bytes())
        }
        ("GET", "/__reader/e2e.js") => (200, "text/javascript".into(), std::fs::read(tests).unwrap_or_default()),
        ("GET", p) => match book.resource(p) {
            Ok((bytes, mime)) => {
                let bytes = if mime.contains("xhtml") || mime.contains("html") {
                    // The tests load just before the reader script (the page rules allow scripts
                    // from /__reader/ only, so they live there).
                    let html = String::from_utf8_lossy(&bytes);
                    let at = html.find("<script").unwrap_or(0);
                    format!("{}<script src=\"/__reader/e2e.js\"></script>{}", &html[..at], &html[at..]).into_bytes()
                } else {
                    bytes
                };
                (200, mime, bytes)
            }
            Err(_) => (404, "text/plain".into(), b"not found".to_vec()),
        },
        _ => (405, "text/plain".into(), Vec::new()),
    };
    reply(&mut s, status, &mime, &out);
    None
}

fn reply(s: &mut TcpStream, status: u16, mime: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
}
