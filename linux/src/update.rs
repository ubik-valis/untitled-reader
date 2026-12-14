//! Updates for the app unpacked from the .tar.gz download (the .deb and .rpm packages are
//! updated by the system's package manager instead). Only after the person said yes: once a
//! day a worker thread fetches the newest release's signed update list from GitHub (GitHub sees
//! the address and the app version, nothing else is sent), the core checks its signature, the
//! new archive downloads, must match the signed checksum, and is unpacked next to the app.
//! It replaces the app's files when the window closes, so the next start is the new version.

use std::path::{Path, PathBuf};

use gtk::glib;
use webkit::soup;
use webkit::soup::prelude::*;

const LATEST: &str = "https://github.com/ubik-valis/untitled-reader/releases/latest/download/";

/// The version built in (the release sets UR_VERSION).
pub fn version() -> &'static str {
    option_env!("UR_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// Where the unpacked app lives (the folder with bin/untitled-reader), if this copy may update
/// itself: not a system package under /usr, and a folder this user can write to.
pub fn install_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    dir_for(&exe)
}

fn dir_for(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    if bin.file_name()? != "bin" {
        return None;
    }
    let dir = bin.parent()?.to_path_buf();
    if dir.starts_with("/usr") || !writable(&dir) {
        return None;
    }
    Some(dir)
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(".update-probe");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// This copy can update itself: unpacked from the tar download, and the build has a key.
pub fn possible() -> bool {
    reader_core::update::key().is_some() && install_dir().is_some()
}

fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" }
}

/// Checks and downloads on the calling (worker) thread. Ok(Some(version)) when a new version
/// is unpacked and waiting in `<install>/.update/new`.
pub fn check_and_download() -> Result<Option<String>, String> {
    let dir = install_dir().ok_or("This copy can't update itself.")?;
    let session = soup::Session::builder().timeout(60).user_agent(format!("UntitledReader/{}", version())).build();
    session.remove_feature_by_type(soup::CookieJar::static_type());
    let get = |url: &str| -> Result<Vec<u8>, String> {
        let m = soup::Message::new("GET", url).map_err(|_| "bad address".to_string())?;
        let body = session.send_and_read(&m, gtk::gio::Cancellable::NONE).map_err(|e| e.message().to_string())?;
        if m.status() != soup::Status::Ok {
            return Err(format!("GitHub answered {:?}", m.status()));
        }
        Ok(body.to_vec())
    };
    let text = get(&format!("{LATEST}update.txt"))?;
    let sig = String::from_utf8_lossy(&get(&format!("{LATEST}update.txt.sig"))?).to_string();
    let file = format!("UntitledReader-linux-{}.tar.gz", arch());
    let (version, url, sha) = match reader_core::update::check(&text, &sig, version(), &file) {
        reader_core::update::Check::Available { version, url, sha256 } => (version, url, sha256),
        reader_core::update::Check::Invalid(m) => return Err(m),
        _ => return Ok(None),
    };
    let work = dir.join(".update");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let archive = work.join(&file);
    std::fs::write(&archive, get(&url)?).map_err(|e| e.to_string())?;
    // Only an archive with the signed checksum is ever unpacked.
    if !reader_core::update::file_matches(&archive, &sha) {
        let _ = std::fs::remove_dir_all(&work);
        return Err("The download doesn't match the signed checksum.".into());
    }
    let unpacked = work.join("unpacked");
    std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
    let ok = std::process::Command::new("tar")
        .args(["-xzf"])
        .arg(&archive)
        .arg("-C")
        .arg(&unpacked)
        .arg("--no-same-owner")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    // The archive holds one folder, UntitledReader-<version>-linux-<arch>/.
    let top = std::fs::read_dir(&unpacked).ok().and_then(|mut d| d.next()).and_then(|e| e.ok()).map(|e| e.path());
    match top {
        Some(top) if ok && top.join("bin/untitled-reader").is_file() => {
            std::fs::rename(&top, work.join("new")).map_err(|e| e.to_string())?;
            std::fs::write(work.join("version"), &version).map_err(|e| e.to_string())?;
            Ok(Some(version))
        }
        _ => {
            let _ = std::fs::remove_dir_all(&work);
            Err("The download couldn't be unpacked.".into())
        }
    }
}

/// The version waiting to be installed, if any.
pub fn pending() -> Option<String> {
    let work = install_dir()?.join(".update");
    if !work.join("new/bin/untitled-reader").is_file() {
        return None;
    }
    std::fs::read_to_string(work.join("version")).ok().map(|v| v.trim().to_string())
}

/// Puts the waiting version's files in place (the running program keeps its old copy until it
/// ends; Linux allows replacing it). Each file is written next to its place and renamed, so a
/// cut-off install never leaves a half-written file.
pub fn install() -> bool {
    let Some(dir) = install_dir() else { return false };
    let new = dir.join(".update/new");
    if !new.is_dir() {
        return false;
    }
    let ok = copy_over(&new, &dir).is_ok();
    let _ = std::fs::remove_dir_all(dir.join(".update"));
    ok
}

fn copy_over(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy_over(&entry.path(), &target)?;
        } else {
            let temp = to.join(format!(".{}.new", entry.file_name().to_string_lossy()));
            std::fs::copy(entry.path(), &temp)?;
            std::fs::rename(&temp, &target)?;
        }
    }
    Ok(())
}

/// Runs the check on a worker thread and calls `done` on the main thread with a new version.
pub fn check_in_background(done: impl FnOnce(String) + 'static) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(check_and_download());
    });
    let mut done = Some(done);
    glib::timeout_add_local(std::time::Duration::from_millis(500), move || match rx.try_recv() {
        Ok(Ok(Some(v))) => {
            if let Some(d) = done.take() {
                d(v);
            }
            glib::ControlFlow::Break
        }
        Ok(_) | Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unpacked_copy_in_a_bin_folder_updates_itself() {
        assert_eq!(dir_for(Path::new("/usr/bin/untitled-reader")), None);
        assert_eq!(dir_for(Path::new("/home/x/untitled-reader")), None);
        let tmp = std::env::temp_dir().join(format!("ur-update-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("bin")).unwrap();
        assert_eq!(dir_for(&tmp.join("bin/untitled-reader")), Some(tmp.clone()));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn installing_replaces_every_file_and_cleans_up() {
        let tmp = std::env::temp_dir().join(format!("ur-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("app/bin")).unwrap();
        std::fs::create_dir_all(tmp.join("new/bin")).unwrap();
        std::fs::create_dir_all(tmp.join("new/share/x")).unwrap();
        std::fs::write(tmp.join("app/bin/untitled-reader"), b"old").unwrap();
        std::fs::write(tmp.join("new/bin/untitled-reader"), b"new").unwrap();
        std::fs::write(tmp.join("new/share/x/y"), b"y").unwrap();
        copy_over(&tmp.join("new"), &tmp.join("app")).unwrap();
        assert_eq!(std::fs::read(tmp.join("app/bin/untitled-reader")).unwrap(), b"new");
        assert_eq!(std::fs::read(tmp.join("app/share/x/y")).unwrap(), b"y");
        assert!(!tmp.join("app/bin/.untitled-reader.new").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
