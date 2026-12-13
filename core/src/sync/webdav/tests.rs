//! The WebDAV store against an in-memory server that behaves like Nextcloud.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::sync::Replica;

const BASE: &str = "https://cloud.test/remote.php/dav/files/alex%20b/Reader/";
const AUTH: &str = "Basic YWxleCBiOnNlY3JldA=="; // "alex b:secret"

#[derive(Default)]
struct Server {
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    folders: RefCell<BTreeSet<String>>,
    /// Answer hrefs as full URLs instead of paths.
    full_urls: bool,
    /// Like some servers: replace files even with `If-None-Match: *`.
    ignore_if_none_match: bool,
    requests: RefCell<Vec<String>>,
}

fn parent(p: &str) -> &str {
    p.trim_end_matches('/').rsplit_once('/').map_or("", |(a, _)| a)
}

impl Server {
    fn new() -> Server {
        let s = Server::default();
        // The user's own folder exists; the library folder too.
        for f in ["/remote.php/dav/files/alex b", "/remote.php/dav/files/alex b/Reader"] {
            s.folders.borrow_mut().insert(f.to_string());
        }
        s
    }
}

impl Http for &Server {
    fn send(&self, r: &Request) -> Result<Response, String> {
        self.requests.borrow_mut().push(format!("{} {}", r.method, r.url));
        let ok = |status: u16| Ok(Response { status, body: vec![] });
        if r.headers.iter().find(|(k, _)| *k == "Authorization").map(|(_, v)| v.as_str()) != Some(AUTH) {
            return ok(401);
        }
        let path = path_of(&r.url).ok_or("bad url")?;
        let path = path.trim_end_matches('/').to_string();
        let files = &self.files;
        let folders = &self.folders;
        match r.method {
            "PROPFIND" => {
                if !folders.borrow().contains(&path) {
                    return ok(404);
                }
                assert_eq!(r.headers.iter().find(|(k, _)| *k == "Depth").map(|(_, v)| v.as_str()), Some("1"));
                let href = |p: &str, dir: bool| {
                    let enc = p.split('/').map(encode).collect::<Vec<_>>().join("/");
                    let enc = if self.full_urls { format!("https://cloud.test{enc}") } else { enc };
                    format!("<d:response><d:href>{enc}{}</d:href><d:propstat><d:prop><d:resourcetype>{}</d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>", if dir { "/" } else { "" }, if dir { "<d:collection/>" } else { "" })
                };
                let mut xml = format!(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">{}"#, href(&path, true));
                for f in folders.borrow().iter().filter(|f| parent(f) == path) {
                    xml.push_str(&href(f, true));
                }
                for f in files.borrow().keys().filter(|f| parent(f) == path) {
                    xml.push_str(&href(f, false));
                }
                xml.push_str("</d:multistatus>");
                Ok(Response { status: 207, body: xml.into_bytes() })
            }
            "GET" => match files.borrow().get(&path) {
                Some(b) => Ok(Response { status: 200, body: b.clone() }),
                None => ok(404),
            },
            "PUT" => {
                if !folders.borrow().contains(parent(&path)) {
                    return ok(409);
                }
                let only_new = r.headers.iter().any(|(k, v)| *k == "If-None-Match" && v == "*");
                if only_new && !self.ignore_if_none_match && files.borrow().contains_key(&path) {
                    return ok(412);
                }
                let existed = files.borrow_mut().insert(path, r.body.clone()).is_some();
                ok(if existed { 204 } else { 201 })
            }
            "MKCOL" => {
                if folders.borrow().contains(&path) || files.borrow().contains_key(&path) {
                    return ok(405);
                }
                if !folders.borrow().contains(parent(&path)) {
                    return ok(409);
                }
                folders.borrow_mut().insert(path);
                ok(201)
            }
            "DELETE" => match files.borrow_mut().remove(&path) {
                Some(_) => ok(204),
                None => ok(404),
            },
            m => panic!("unexpected method {m}"),
        }
    }
}

fn store(server: &Server) -> WebDavStore<&Server> {
    WebDavStore::new(BASE, "alex b", "secret", server).unwrap()
}

#[test]
fn only_encrypted_connections_unless_local() {
    let s = Server::new();
    assert!(WebDavStore::new("https://cloud.test/dav", "a", "b", &s).is_ok());
    assert!(WebDavStore::new("http://localhost:8080/dav/", "a", "b", &s).is_ok());
    assert!(WebDavStore::new("http://[::1]:8080/dav/", "a", "b", &s).is_ok());
    assert_eq!(WebDavStore::new("http://cloud.test/dav", "a", "b", &s).err(), Some(UrlError::NotHttps));
    assert_eq!(WebDavStore::new("http://localhost.evil.test/", "a", "b", &s).err(), Some(UrlError::NotHttps));
    assert_eq!(WebDavStore::new("ftp://cloud.test/", "a", "b", &s).err(), Some(UrlError::NotHttps));
    assert_eq!(WebDavStore::new("https://me:pw@cloud.test/", "a", "b", &s).err(), Some(UrlError::Unsupported));
    assert_eq!(WebDavStore::new("https://cloud.test/?x=1", "a", "b", &s).err(), Some(UrlError::Unsupported));
}

#[test]
fn basic_auth_and_names_are_encoded() {
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64("alex b:secret".as_bytes()), &AUTH[6..]);
    assert_eq!(encode("my book (1).epub"), "my%20book%20%281%29.epub");
    assert_eq!(decode("my%20book%20%281%29.epub").unwrap(), "my book (1).epub");
    assert_eq!(decode("bad%2"), None);
}

#[test]
fn reads_a_nextcloud_listing() {
    let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns">
 <d:response><d:href>/remote.php/dav/files/alex%20b/Reader/devices/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
 <d:response><d:href>/remote.php/dav/files/alex%20b/Reader/devices/phone-1/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
 <d:response><d:href>https://cloud.test/remote.php/dav/files/alex%20b/Reader/devices/laptop%2D2/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
</d:multistatus>"#;
    let names = parse_listing(xml.as_bytes(), &format!("{BASE}devices/")).unwrap();
    assert_eq!(names, vec!["laptop-2", "phone-1"]);
    assert_eq!(parse_listing(b"not xml", BASE), None);
}

#[test]
fn files_are_created_once_in_new_folders() {
    let server = Server::new();
    let s = store(&server);
    assert_eq!(s.list("devices"), Ok(vec![]));
    s.create("devices/phone-1/00000001-ab.seg", b"one").unwrap();
    assert_eq!(s.create("devices/phone-1/00000001-ab.seg", b"two"), Err(StoreError::AlreadyExists));
    assert_eq!(s.read("devices/phone-1/00000001-ab.seg").unwrap(), b"one");
    assert_eq!(s.list("devices"), Ok(vec!["phone-1".to_string()]));
    assert_eq!(s.list("devices/phone-1"), Ok(vec!["00000001-ab.seg".to_string()]));
    assert_eq!(s.read("devices/phone-1/nothing.seg"), Err(StoreError::NotFound));
    s.delete("devices/phone-1/00000001-ab.seg").unwrap();
    assert_eq!(s.delete("devices/phone-1/00000001-ab.seg"), Err(StoreError::NotFound));
    assert!(s.read("../escape").is_err());
    // The folders were made once, in order.
    let mkcol: Vec<String> = server.requests.borrow().iter().filter(|r| r.starts_with("MKCOL")).cloned().collect();
    assert_eq!(mkcol, vec![format!("MKCOL {BASE}"), format!("MKCOL {BASE}devices/"), format!("MKCOL {BASE}devices/phone-1/")]);
}

#[test]
fn the_library_folder_is_made_when_missing() {
    let server = Server::new();
    server.folders.borrow_mut().remove("/remote.php/dav/files/alex b/Reader");
    let s = store(&server);
    s.create("devices/phone-1/00000001-ab.seg", b"one").unwrap();
    assert_eq!(s.list("devices/phone-1"), Ok(vec!["00000001-ab.seg".to_string()]));
    let deep = WebDavStore::new("https://cloud.test/remote.php/dav/files/alex%20b/no/such/", "alex b", "secret", &server).unwrap();
    assert!(matches!(deep.create("devices/x/1.seg", b""), Err(StoreError::Io(m)) if m.contains("doesn't exist")));
}

#[test]
fn a_wrong_password_is_reported() {
    let server = Server::new();
    let s = WebDavStore::new(BASE, "alex b", "wrong", &server).unwrap();
    assert!(matches!(s.list("devices"), Err(StoreError::Io(m)) if m.contains("password")));
}

/// Three devices edit, sync and tidy up in a random order; all end the same.
fn devices_agree(server: &Server) {
    let names = ["phone", "laptop", "tablet"];
    let mut replicas: Vec<Replica> = names.iter().map(|n| Replica::new(n).unwrap()).collect();
    let mut seed: u64 = 0x1234_5678;
    let mut rand = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for step in 0..400u64 {
        let i = rand(3) as usize;
        let now = 1_000 + step * 10;
        match rand(10) {
            0..=4 => {
                replicas[i].set(["pos/a b.epub", "setting/theme", "pos/c"][rand(3) as usize], &format!("v{step}"), now);
            }
            5..=8 => {
                replicas[i].sync(&store(server), now).unwrap();
            }
            _ => {
                replicas[i].compact(&store(server), now, 3).unwrap();
            }
        }
    }
    for _ in 0..2 {
        for r in &mut replicas {
            r.sync(&store(server), 10_000).unwrap();
        }
    }
    assert!(replicas.iter().all(|r| r.values() == replicas[0].values() && r.pending() == 0));
    let mut late = Replica::new("late").unwrap();
    late.sync(&store(server), 10_000).unwrap();
    assert_eq!(late.values(), replicas[0].values());
}

#[test]
fn devices_sync_through_webdav() {
    devices_agree(&Server::new());
}

#[test]
fn devices_sync_with_full_urls_in_listings() {
    devices_agree(&Server { full_urls: true, ..Server::new() });
}

#[test]
fn devices_sync_with_a_server_that_replaces_files() {
    devices_agree(&Server { ignore_if_none_match: true, ..Server::new() });
}

/// Over WebDAV the app only ever writes and deletes its own files in its own device folder, and
/// never touches anything else the user keeps on the server.
#[test]
fn only_our_own_files_are_ever_written_or_deleted() {
    let server = Server::new();
    let user = "/remote.php/dav/files/alex b";
    let theirs = [
        format!("{user}/Photos/cat.jpg"),
        format!("{user}/Reader/A Book.epub"),
        format!("{user}/Reader/devices/phone/notes.txt"),
        format!("{user}/Reader/devices/phone/00000001-0000000000000000 (conflict).seg"),
        format!("{user}/Reader/devices/tablet/00000001-deadbeefdeadbeef.seg"),
    ];
    for p in &theirs {
        let mut dir = parent(p).to_string();
        while dir.len() > user.len() {
            server.folders.borrow_mut().insert(dir.clone());
            dir = parent(&dir).to_string();
        }
        server.files.borrow_mut().insert(p.clone(), format!("theirs: {p}").into_bytes());
    }
    let mut phone = Replica::new("phone").unwrap();
    let mut laptop = Replica::new("laptop").unwrap();
    for round in 0..50u64 {
        let now = 1_000 + round * 10;
        phone.set("pos/x", &format!("{round} 0.5"), now);
        laptop.set("setting/theme", "night", now);
        let _ = phone.sync(&store(&server), now);
        let _ = laptop.sync(&store(&server), now);
        let _ = phone.compact(&store(&server), now, 1);
        let _ = laptop.compact(&store(&server), now, 1);
    }
    for p in &theirs {
        assert_eq!(server.files.borrow().get(p).map(|b| b.as_slice()), Some(format!("theirs: {p}").as_bytes()), "{p} was changed");
    }
    let base = format!("https://cloud.test{}/Reader/", user.replace(' ', "%20"));
    for r in server.requests.borrow().iter() {
        let (method, url) = r.split_once(' ').unwrap();
        match method {
            "PROPFIND" | "GET" => assert!(url.starts_with(&base) || format!("{url}/") == base, "{r} reads outside the library"),
            "PUT" | "DELETE" => {
                let own = ["phone", "laptop"].iter().any(|d| url.starts_with(&format!("{base}devices/{d}/")));
                assert!(own && url.ends_with(".seg") && !url.contains("conflict"), "{r} writes outside our own files");
            }
            "MKCOL" => assert!(url.starts_with(&base) || format!("{url}/") == base, "{r} makes a folder outside the library"),
            other => panic!("unexpected method {other}"),
        }
    }
}
