//! The app must never damage what belongs to the user: their book files, and anything else in
//! the folder they sync through (other apps' files, cloud conflict copies, their own notes).
mod common;
use common::*;
use reader_core::sync::folder::FolderStore;
use reader_core::sync::Replica;
use reader_core::{Book, Settings};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ur-safety-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Every file under `root` with its bytes, so a later snapshot shows any change.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.insert(p.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

#[test]
fn reading_a_book_never_changes_the_file() {
    let d = temp("book");
    let path = d.join("my book.epub");
    std::fs::write(&path, novel("Mine", 12, 3_000)).unwrap();
    // Read-only, as on a library shared from another app: opening must not need to write.
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&path, perms).unwrap();
    let before = std::fs::read(&path).unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();

    for _ in 0..3 {
        let book = Book::open_path(path.to_str().unwrap(), "readerbook://book").unwrap();
        let spine: Vec<String> = book.meta.spine.iter().map(|s| s.href.clone()).collect();
        for (i, href) in spine.iter().enumerate() {
            book.resource(href).unwrap();
            book.set_settings(Settings { font_size: 12.0 + i as f32, ..Settings::default() });
            let _ = book.status_json(i, 1, 3, 0.5);
        }
        for missing in ["../../etc/passwd", "/absolute", "OEBPS/../../x", "not-listed.xhtml"] {
            assert!(book.resource(missing).is_err(), "{missing} must be refused");
        }
    }
    assert_eq!(std::fs::read(&path).unwrap(), before, "the book's bytes changed");
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), modified, "the book's date changed");
    assert_eq!(snapshot(&d).len(), 1, "nothing was written next to the book");
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(&path, perms).unwrap();
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn sync_leaves_everything_else_in_the_folder_alone() {
    let d = temp("folder");
    let cloud = d.join("cloud");
    // What a real synced folder holds besides ours: books, other apps' files, cloud conflict
    // copies, look-alikes in our own folders, an empty folder.
    let theirs: &[(&str, &[u8])] = &[
        ("A Book.epub", b"PK\x03\x04 not really a book"),
        ("notes.txt", b"my notes"),
        ("Reader/old.seg", b"someone else's file"),
        ("devices/readme.md", b"# why is this here"),
        ("devices/phone/notes.txt", b"inside our own folder"),
        ("devices/phone/00000001-0000000000000000 (conflicted copy).seg", b"UR-SYNC 1\ngarbage"),
        ("devices/phone/00000099-zzzz.seg.bak", b"backup"),
        ("devices/phone/sub/00000001-1111111111111111.seg", b"nested"),
        ("devices/tablet/random.bin", &[0xff, 0x00, 0xfe]),
        ("devices/tablet/00000001-deadbeefdeadbeef.seg", b"not a segment at all"),
    ];
    for (p, bytes) in theirs {
        let full = cloud.join(p);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(&full, bytes).unwrap();
    }
    std::fs::create_dir_all(cloud.join("Empty Folder")).unwrap();
    let before = snapshot(&cloud);

    let store = FolderStore::new(&cloud);
    let mut phone = Replica::new("phone").unwrap();
    let mut laptop = Replica::new("laptop").unwrap();
    let mut now = 1_000;
    for round in 0..60u64 {
        now += 100;
        phone.set(&format!("pos/id:book{}", round % 7), &format!("{round} 0.5"), now);
        laptop.set("setting/theme", if round % 2 == 0 { "night" } else { "paper" }, now);
        let _ = phone.sync(&store, now);
        let _ = laptop.sync(&store, now);
        // Tidy up often, with the lowest threshold, to give deletion every chance to go wrong.
        let _ = phone.compact(&store, now, 1);
        let _ = laptop.compact(&store, now, 1);
    }
    phone.sync(&store, now + 1).unwrap();
    laptop.sync(&store, now + 2).unwrap();
    assert_eq!(phone.values(), laptop.values());

    let after = snapshot(&cloud);
    for (p, bytes) in &before {
        assert_eq!(after.get(p), Some(bytes), "{} was changed or removed", p.display());
    }
    assert!(cloud.join("Empty Folder").is_dir());
    // Everything new is ours, in our own device folders.
    for p in after.keys().filter(|p| !before.contains_key(*p)) {
        let s = p.to_string_lossy().replace('\\', "/"); // Windows writes paths with \
        assert!(s.starts_with("devices/phone/") || s.starts_with("devices/laptop/"), "unexpected file {s}");
        assert!(s.ends_with(".seg"), "unexpected file {s}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn hostile_names_in_the_cloud_cannot_reach_outside_it() {
    let d = temp("hostile");
    let cloud = d.join("cloud");
    std::fs::create_dir_all(cloud.join("devices")).unwrap();
    std::fs::write(d.join("outside.txt"), b"keep me").unwrap();
    let store = FolderStore::new(&cloud);
    use reader_core::sync::store::Store;
    for bad in ["../outside.txt", "devices/../../outside.txt", "/etc/passwd", "devices/x/../../../outside.txt"] {
        assert!(store.read(bad).is_err(), "read {bad}");
        assert!(store.delete(bad).is_err(), "delete {bad}");
        assert!(store.create(bad, b"x").is_err(), "create {bad}");
    }
    // A device that calls itself "..": a replica refuses such names.
    assert!(Replica::new("..").is_none());
    assert!(Replica::new("a/b").is_none());
    assert_eq!(std::fs::read(d.join("outside.txt")).unwrap(), b"keep me");
    let _ = std::fs::remove_dir_all(&d);
}
