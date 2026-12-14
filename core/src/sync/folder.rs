//! A [`Store`] in a folder on this computer: one that iCloud Drive, OneDrive, Dropbox, Nextcloud
//! or Syncthing keeps in sync, or the app's own iCloud Drive container.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use super::store::{Store, StoreError};

pub struct FolderStore {
    root: PathBuf,
}

impl FolderStore {
    pub fn new(root: impl Into<PathBuf>) -> FolderStore {
        FolderStore { root: root.into() }
    }

    fn path(&self, rel: &str) -> Result<PathBuf, StoreError> {
        let p = Path::new(rel);
        if rel.is_empty() || rel.contains('\\') || !p.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(StoreError::Io(format!("bad path {rel:?}")));
        }
        Ok(self.root.join(p))
    }
}

/// iCloud keeps a file that isn't downloaded yet as `.<name>.icloud`.
fn placeholder(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!(".{name}.icloud")))
}

/// The cloud app couldn't fetch a file that's only in the cloud right now (offline, paused,
/// provider not running, or this app isn't allowed to start downloads): try again on a later
/// sync instead of failing the whole sync. Windows reports these as ERROR_CLOUD_FILE_* (362–405,
/// OneDrive Files On-Demand); macOS refuses to download a "dataless" file for some processes with
/// EDEADLK; EAGAIN is a plain "try again".
fn not_downloaded(e: &std::io::Error) -> bool {
    let Some(code) = e.raw_os_error() else { return false };
    if cfg!(windows) {
        (362..=405).contains(&code)
    } else if cfg!(target_vendor = "apple") {
        code == 11 || code == 35 // EDEADLK, EAGAIN
    } else {
        code == 11 // EAGAIN
    }
}

fn io(e: std::io::Error) -> StoreError {
    match e.kind() {
        ErrorKind::NotFound => StoreError::NotFound,
        ErrorKind::AlreadyExists => StoreError::AlreadyExists,
        _ => StoreError::Io(e.to_string()),
    }
}

impl Store for FolderStore {
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError> {
        let entries = match fs::read_dir(self.path(dir)?) {
            Ok(e) => e,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io(e)),
        };
        let mut names = Vec::new();
        for entry in entries {
            let Some(name) = entry.map_err(io)?.file_name().to_str().map(str::to_string) else { continue };
            // Files waiting for download are listed under their real name; other hidden files
            // (our own unfinished writes, the system's) are left out.
            match name.strip_prefix('.').and_then(|n| n.strip_suffix(".icloud")) {
                Some(real) => names.push(real.to_string()),
                None if !name.starts_with('.') => names.push(name),
                None => {}
            }
        }
        names.sort();
        names.dedup();
        Ok(names)
    }

    fn read(&self, rel: &str) -> Result<Vec<u8>, StoreError> {
        let path = self.path(rel)?;
        match fs::read(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound && placeholder(&path).is_some_and(|p| p.exists()) => Err(StoreError::NotReady),
            Err(e) if not_downloaded(&e) => Err(StoreError::NotReady),
            r => r.map_err(io),
        }
    }

    fn create(&self, rel: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let path = self.path(rel)?;
        let dir = path.parent().ok_or_else(|| StoreError::Io("no folder".into()))?;
        fs::create_dir_all(dir).map_err(io)?;
        if path.exists() || placeholder(&path).is_some_and(|p| p.exists()) {
            return Err(StoreError::AlreadyExists);
        }
        // Write a hidden file in full, then give it its name, so other devices never see half a
        // file from us. Only this device writes in its own folder, so nothing races the rename.
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
        let written = (|| {
            let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()
        })();
        if let Err(e) = written {
            let _ = fs::remove_file(&tmp);
            return Err(io(e));
        }
        if path.exists() {
            let _ = fs::remove_file(&tmp);
            return Err(StoreError::AlreadyExists);
        }
        fs::rename(&tmp, &path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            io(e)
        })
    }

    fn delete(&self, rel: &str) -> Result<(), StoreError> {
        fs::remove_file(self.path(rel)?).map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_files_not_downloaded_yet_wait_for_a_later_sync() {
        let code = if cfg!(windows) { 362 } else { 11 };
        assert!(not_downloaded(&std::io::Error::from_raw_os_error(code)));
        assert!(!not_downloaded(&std::io::Error::from(ErrorKind::PermissionDenied)));
        assert!(!not_downloaded(&std::io::Error::from_raw_os_error(2))); // not found
    }
    use crate::sync::Replica;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ur-sync-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn create_never_replaces_and_paths_stay_inside() {
        let d = temp("store");
        let s = FolderStore::new(&d);
        assert_eq!(s.list("devices"), Ok(vec![]));
        s.create("devices/a/1.seg", b"one").unwrap();
        assert_eq!(s.create("devices/a/1.seg", b"two"), Err(StoreError::AlreadyExists));
        assert_eq!(s.read("devices/a/1.seg").unwrap(), b"one");
        assert_eq!(s.list("devices/a"), Ok(vec!["1.seg".to_string()]));
        assert!(s.read("../outside").is_err());
        assert!(s.create("/etc/x", b"").is_err());
        assert_eq!(s.read("devices/a/2.seg"), Err(StoreError::NotFound));
        s.delete("devices/a/1.seg").unwrap();
        assert_eq!(s.delete("devices/a/1.seg"), Err(StoreError::NotFound));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn icloud_placeholders_wait() {
        let d = temp("icloud");
        fs::create_dir_all(d.join("devices/b")).unwrap();
        fs::write(d.join("devices/b/.00000001-x.seg.icloud"), b"").unwrap();
        fs::write(d.join("devices/b/.hidden.tmp"), b"").unwrap();
        let s = FolderStore::new(&d);
        assert_eq!(s.list("devices/b"), Ok(vec!["00000001-x.seg".to_string()]));
        assert_eq!(s.read("devices/b/00000001-x.seg"), Err(StoreError::NotReady));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn two_devices_sync_through_a_folder() {
        let d = temp("two");
        let store = FolderStore::new(&d);
        let mut phone = Replica::new("phone").unwrap();
        let mut laptop = Replica::new("laptop").unwrap();
        phone.set("pos/book.epub", "3 0.5", 1_000);
        phone.sync(&store, 1_000).unwrap();
        laptop.set("setting/theme", "night", 2_000);
        laptop.sync(&store, 2_000).unwrap();
        phone.sync(&store, 3_000).unwrap();
        assert_eq!(phone.values(), laptop.values());
        assert_eq!(laptop.get("pos/book.epub"), Some("3 0.5"));

        // A different folder pauses sync until the user chooses to join it.
        let other = temp("other");
        let other_store = FolderStore::new(&other);
        Replica::new("x").unwrap().sync(&other_store, 1).unwrap();
        assert_eq!(phone.sync(&other_store, 4_000), Err(crate::sync::SyncError::LibraryChanged));
        phone.join_library();
        phone.sync(&other_store, 5_000).unwrap();
        assert_eq!(phone.get("pos/book.epub"), Some("3 0.5"));
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&other);
    }
}
