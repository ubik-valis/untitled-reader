//! What the apps use: one replica, kept in a file on the device, safe to use from several
//! threads. A sync may take seconds on a slow network; edits made meanwhile wait in a queue
//! instead of blocking the page turn, and are applied when the sync is done.
//!
//! Keys the apps share (so every platform reads the others' values):
//! - `pos/<book>` = `"<spine index> <progression 0…1>"`, `<book>` from [`book_key`];
//! - `setting/theme` = `paper`, `sepia` or `night`. Text size is not synced: it depends on the
//!   screen.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::replica::{Replica, Report, SyncError};
use super::store::{Store, StoreError};

pub const THEME_KEY: &str = "setting/theme";

/// The key for a book's reading position: its own identifier when it has one, so the same book
/// is recognised on every device; otherwise its file name.
pub fn book_key(identifier: &str, file_name: &str) -> String {
    let id = identifier.trim();
    if id.is_empty() { format!("pos/file:{file_name}") } else { format!("pos/id:{id}") }
}

/// A position as stored: `"<spine> <progression>"`.
pub fn position_value(spine: u32, progression: f64) -> String {
    format!("{spine} {:.5}", progression.clamp(0.0, 1.0))
}

pub fn parse_position(v: &str) -> Option<(u32, f64)> {
    let (s, p) = v.split_once(' ')?;
    let p: f64 = p.parse().ok()?;
    p.is_finite().then_some((s.parse().ok()?, p.clamp(0.0, 1.0)))
}

enum Edit {
    Set(String, Option<String>, u64),
    SetIfAbsent(String, String, u64),
}

pub struct Session {
    path: PathBuf,
    replica: Mutex<Replica>,
    queue: Mutex<Vec<Edit>>,
}

/// The result of [`Session::run`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(Report),
    /// The folder or server holds another library now; ask the user, then
    /// [`Session::join_library`] or turn sync off.
    LibraryChanged,
    Failed(String),
}

impl Outcome {
    /// `{"ok":true,"read":1,"written":2,"waiting":0,"newerApp":false,"devices":2}` or
    /// `{"ok":false,"error":"libraryChanged"|"storage"|"address","message":"…"}`.
    pub fn json(&self) -> String {
        match self {
            Outcome::Done(r) => format!(
                "{{\"ok\":true,\"read\":{},\"written\":{},\"waiting\":{},\"newerApp\":{},\"devices\":{}}}",
                r.read, r.written, r.waiting, r.newer_app, r.devices
            ),
            Outcome::LibraryChanged => r#"{"ok":false,"error":"libraryChanged","message":"This folder holds a different library."}"#.into(),
            Outcome::Failed(m) => format!("{{\"ok\":false,\"error\":\"storage\",\"message\":{}}}", crate::json::quote(m)),
        }
    }
}

impl Session {
    /// Opens the replica kept at `state` (a file in the app's own storage), or starts a new one
    /// for `device` (a random lowercase UUID the app made once).
    pub fn open(state: impl Into<PathBuf>, device: &str) -> Result<Session, String> {
        let path = state.into();
        let replica = match std::fs::read_to_string(&path) {
            Ok(text) => Replica::load(&text).ok_or("The sync state is damaged")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Replica::new(device).ok_or("Bad device name")?,
            Err(e) => return Err(e.to_string()),
        };
        Ok(Session { path, replica: Mutex::new(replica), queue: Mutex::new(Vec::new()) })
    }

    pub fn device(&self) -> String {
        self.lock().device().to_string()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Replica> {
        self.replica.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Set (or with `None` delete) a value. `time` is when the user made the change, in
    /// milliseconds since 1970. Never blocks for long.
    pub fn set(&self, key: &str, value: Option<&str>, time: u64) {
        self.edit(Edit::Set(key.to_string(), value.map(str::to_string), time));
    }

    /// Bring in a value the app had before sync was on (see [`Replica::import`]): it never
    /// replaces a newer value from another device. `time` is when it was made, 0 if unknown.
    pub fn set_if_absent(&self, key: &str, value: &str, time: u64) {
        self.edit(Edit::SetIfAbsent(key.to_string(), value.to_string(), time));
    }

    fn edit(&self, e: Edit) {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).push(e);
        // If no sync is running, apply now; otherwise the sync applies it when done.
        if let Ok(mut r) = self.replica.try_lock()
            && self.apply_queue(&mut r)
        {
            let _ = self.save(&r);
        }
    }

    fn apply_queue(&self, r: &mut Replica) -> bool {
        let edits: Vec<Edit> = std::mem::take(&mut *self.queue.lock().unwrap_or_else(|e| e.into_inner()));
        let changed = !edits.is_empty();
        for e in edits {
            match e {
                Edit::Set(k, Some(v), t) => {
                    if r.get(&k) != Some(v.as_str()) {
                        r.set(&k, &v, t);
                    }
                }
                Edit::Set(k, None, t) => {
                    if r.get(&k).is_some() {
                        r.delete(&k, t);
                    }
                }
                Edit::SetIfAbsent(k, v, t) => {
                    r.import(&k, &v, t);
                }
            }
        }
        changed
    }

    /// The current value, including edits still waiting for a sync to finish.
    pub fn get(&self, key: &str) -> Option<String> {
        {
            let q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            for e in q.iter().rev() {
                if let Edit::Set(k, v, _) = e
                    && k == key
                {
                    return v.clone();
                }
            }
        }
        self.lock().get(key).map(str::to_string)
    }

    pub fn values(&self) -> BTreeMap<String, String> {
        self.lock().values()
    }

    /// Sync with `store`, then tidy up this device's files now and then. Blocks: call it off the
    /// main thread.
    pub fn run(&self, store: &dyn Store, now: u64) -> Outcome {
        let mut r = self.lock();
        self.apply_queue(&mut r);
        let result = r.sync(store, now);
        if result.is_ok() {
            let _ = r.compact(store, now, 16);
        }
        self.apply_queue(&mut r);
        let saved = self.save(&r);
        match (result, saved) {
            (Ok(report), Ok(())) => Outcome::Done(report),
            (Ok(_), Err(e)) => Outcome::Failed(format!("The sync state can't be saved: {e}")),
            (Err(SyncError::LibraryChanged), _) => Outcome::LibraryChanged,
            (Err(SyncError::Store(e)), _) => Outcome::Failed(describe(&e)),
        }
    }

    /// After [`Outcome::LibraryChanged`], when the user chooses to sync with this folder.
    pub fn join_library(&self) {
        let mut r = self.lock();
        r.join_library();
        let _ = self.save(&r);
    }

    fn save(&self, r: &Replica) -> std::io::Result<()> {
        write_atomically(&self.path, r.save().as_bytes())
    }
}

fn describe(e: &StoreError) -> String {
    match e {
        StoreError::Io(m) => m.clone(),
        other => other.to_string(),
    }
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::folder::FolderStore;

    #[test]
    fn keys_and_positions() {
        assert_eq!(book_key(" urn:isbn:123 ", "a.epub"), "pos/id:urn:isbn:123");
        assert_eq!(book_key("", "a b.epub"), "pos/file:a b.epub");
        assert_eq!(parse_position(&position_value(3, 0.25)), Some((3, 0.25)));
        assert_eq!(parse_position("x"), None);
        assert_eq!(parse_position("1 NaN"), None);
    }

    #[test]
    fn two_apps_sync_and_keep_their_state() {
        let d = std::env::temp_dir().join(format!("ur-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let store = FolderStore::new(d.join("cloud"));
        let phone = Session::open(d.join("phone.txt"), "phone").unwrap();
        let laptop = Session::open(d.join("laptop.txt"), "laptop").unwrap();
        laptop.set_if_absent("pos/id:x", "1 0.10000", 500); // known before sync was on
        phone.set("pos/id:x", Some("4 0.50000"), 1_000);
        phone.set(THEME_KEY, Some("night"), 1_000);
        assert!(matches!(phone.run(&store, 2_000), Outcome::Done(_)));
        let Outcome::Done(report) = laptop.run(&store, 3_000) else { panic!() };
        assert_eq!(report.devices, 2);
        assert_eq!(laptop.get(THEME_KEY).as_deref(), Some("night"));
        // The laptop's older position, known before sync was on, doesn't replace the phone's.
        assert_eq!(laptop.get("pos/id:x").as_deref(), Some("4 0.50000"));
        assert!(matches!(phone.run(&store, 4_000), Outcome::Done(_)));
        assert_eq!(phone.get("pos/id:x").as_deref(), Some("4 0.50000"));
        // An import for a book nobody has read elsewhere does go out.
        laptop.set_if_absent("pos/id:y", "2 0.30000", 0);
        laptop.run(&store, 5_000);
        phone.run(&store, 6_000);
        assert_eq!(phone.get("pos/id:y").as_deref(), Some("2 0.30000"));
        // State survives a restart.
        drop(phone);
        let again = Session::open(d.join("phone.txt"), "ignored").unwrap();
        assert_eq!(again.device(), "phone");
        assert_eq!(again.get(THEME_KEY).as_deref(), Some("night"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
