//! Sync against a real WebDAV server. Runs only when `WEBDAV_URL`, `WEBDAV_USER` and
//! `WEBDAV_PASSWORD` are set (the sync workflow starts a Nextcloud for it). The requests go
//! through `curl`, standing in for the platform's HTTP stack.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
use std::process::{Command, Stdio};

use reader_core::sync::Replica;
use reader_core::sync::store::{Store, StoreError};
use reader_core::sync::webdav::{Http, Request, Response, WebDavStore};

struct Curl;

impl Http for Curl {
    fn send(&self, r: &Request) -> Result<Response, String> {
        let dir = std::env::temp_dir();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let out = dir.join(format!("webdav-live-{}-{n}-out", std::process::id()));
        let mut cmd = Command::new("curl");
        cmd.args(["-sS", "--max-time", "30", "-X", r.method, "-o"]).arg(&out).args(["-w", "%{http_code}"]);
        // Headers (with the password) go through stdin, not the command line.
        cmd.args(["-H", "@-"]);
        if !r.body.is_empty() {
            let body = dir.join(format!("webdav-live-{}-{n}-body", std::process::id()));
            std::fs::write(&body, &r.body).map_err(|e| e.to_string())?;
            cmd.arg("--data-binary").arg(format!("@{}", body.display()));
        }
        cmd.arg(&r.url).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let headers: String = r.headers.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
        child.stdin.take().unwrap().write_all(headers.as_bytes()).map_err(|e| e.to_string())?;
        let done = child.wait_with_output().map_err(|e| e.to_string())?;
        if !done.status.success() {
            return Err(format!("curl failed: {}", done.status));
        }
        let status = String::from_utf8_lossy(&done.stdout).trim().parse().map_err(|_| "no status".to_string())?;
        let body = std::fs::read(&out).unwrap_or_default();
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_file(dir.join(format!("webdav-live-{}-{n}-body", std::process::id())));
        Ok(Response { status, body })
    }
}

fn store(folder: &str) -> Option<WebDavStore<Curl>> {
    let url = std::env::var("WEBDAV_URL").ok()?;
    let user = std::env::var("WEBDAV_USER").ok()?;
    let password = std::env::var("WEBDAV_PASSWORD").ok()?;
    Some(WebDavStore::new(&format!("{}/{folder}/", url.trim_end_matches('/')), &user, &password, Curl).expect("WEBDAV_URL"))
}

#[test]
fn real_server_basics() {
    let Some(s) = store("basics") else { return eprintln!("WEBDAV_URL not set; skipped") };
    s.create("devices/a/00000001-x.seg", b"one").unwrap();
    assert_eq!(s.create("devices/a/00000001-x.seg", b"two"), Err(StoreError::AlreadyExists), "the server must honour If-None-Match");
    assert_eq!(s.read("devices/a/00000001-x.seg").unwrap(), b"one");
    assert_eq!(s.list("devices").unwrap(), vec!["a".to_string()]);
    assert_eq!(s.list("devices/a").unwrap(), vec!["00000001-x.seg".to_string()]);
    assert_eq!(s.list("nothing/here").unwrap(), Vec::<String>::new());
    s.delete("devices/a/00000001-x.seg").unwrap();
    assert_eq!(s.read("devices/a/00000001-x.seg"), Err(StoreError::NotFound));
}

#[test]
fn real_server_sync() {
    let Some(s) = store("library%20with%20spaces") else { return eprintln!("WEBDAV_URL not set; skipped") };
    let mut devices: Vec<Replica> = ["phone", "laptop", "tablet"].iter().map(|n| Replica::new(n).unwrap()).collect();
    let keys = ["pos/Ünïcode book (1).epub", "setting/theme", "pos/other"];
    for step in 0..60u64 {
        let i = (step * 7 % 3) as usize;
        let now = 1_000 + step * 10;
        match step % 5 {
            0 | 1 => {
                devices[i].set(keys[(step % 3) as usize], &format!("v{step}\twith tab"), now);
            }
            4 => {
                devices[i].compact(&s, now, 3).unwrap();
            }
            _ => {
                devices[i].sync(&s, now).unwrap();
            }
        }
    }
    for _ in 0..2 {
        for d in &mut devices {
            d.sync(&s, 5_000).unwrap();
        }
    }
    let values = devices[0].values();
    assert!(!values.is_empty());
    assert!(devices.iter().all(|d| d.values() == values && d.pending() == 0));
    let mut late = Replica::new("late").unwrap();
    late.sync(&s, 5_000).unwrap();
    assert_eq!(late.values(), values);
}
