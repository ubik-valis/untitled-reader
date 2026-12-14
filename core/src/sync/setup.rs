//! Making sync easy to set up: provider presets that turn a user name into a WebDAV address,
//! finding the cloud folders already on this computer, and testing a place before it is saved.
//! See `docs/SYNC-SCENARIOS.md`.

use super::store::{Store, StoreError};
use std::path::{Path, PathBuf};

/// A provider people pick from a list. `address` is a template: `{server}` and `{user}` are
/// filled in from what the person types (the user name goes in percent-encoded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub address: &'static str,
    /// What the user name field is called for this provider.
    pub user_label: &'static str,
    /// One short line shown under the fields.
    pub help: &'static str,
    /// Checked against the provider's own documentation (otherwise only third-party sources).
    pub documented: bool,
}

/// The folder sync uses inside a provider, so it never mixes with the person's own files.
pub const FOLDER: &str = "Reader";

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "nextcloud",
        name: "Nextcloud",
        address: "https://{server}/remote.php/dav/files/{user}/Reader/",
        user_label: "User name",
        help: "Create an app password in Nextcloud under Settings → Security.",
        documented: true,
    },
    Preset {
        id: "magentacloud",
        name: "MagentaCLOUD",
        address: "https://magentacloud.de/remote.php/webdav/Reader/",
        user_label: "E-mail address",
        help: "Use the WebDAV password you create in MagentaCLOUD's settings.",
        documented: false,
    },
    Preset {
        id: "owncloud",
        name: "ownCloud",
        address: "https://{server}/remote.php/dav/files/{user}/Reader/",
        user_label: "User name",
        help: "Create an app password in ownCloud under Settings → Security.",
        documented: true,
    },
    Preset {
        id: "hidrive-ionos",
        name: "HiDrive (IONOS)",
        address: "https://webdav.hidrive.ionos.com/users/{user}/Reader/",
        user_label: "HiDrive user name",
        help: "Turn on WebDAV in HiDrive under Access rights and protocols.",
        documented: true,
    },
    Preset {
        id: "hidrive-strato",
        name: "HiDrive (STRATO)",
        address: "https://webdav.hidrive.strato.com/users/{user}/Reader/",
        user_label: "HiDrive user name",
        help: "Turn on WebDAV in HiDrive under Access rights and protocols.",
        documented: true,
    },
    Preset {
        id: "gmx",
        name: "GMX Cloud",
        address: "https://webdav.mc.gmx.net/Reader/",
        user_label: "E-mail address",
        help: "Use your GMX e-mail address and password.",
        documented: false,
    },
    Preset {
        id: "webde",
        name: "WEB.DE Online-Speicher",
        address: "https://webdav.smartdrive.web.de/Reader/",
        user_label: "E-mail address",
        help: "Use your WEB.DE e-mail address and password.",
        documented: false,
    },
    Preset {
        id: "pcloud-eu",
        name: "pCloud (Europe)",
        address: "https://ewebdav.pcloud.com/Reader/",
        user_label: "E-mail address",
        help: "For accounts stored in Europe. With two-step login, approve the e-mail pCloud sends.",
        documented: true,
    },
    Preset {
        id: "pcloud-us",
        name: "pCloud (United States)",
        address: "https://webdav.pcloud.com/Reader/",
        user_label: "E-mail address",
        help: "For accounts stored in the United States.",
        documented: true,
    },
    Preset {
        id: "koofr",
        name: "Koofr",
        address: "https://app.koofr.net/dav/Koofr/Reader/",
        user_label: "E-mail address",
        help: "Create an app password in Koofr under Preferences → Password.",
        documented: true,
    },
    Preset {
        id: "hetzner",
        name: "Hetzner Storage Box",
        address: "https://{user}.your-storagebox.de/Reader/",
        user_label: "Storage Box user (u123456)",
        help: "Turn on WebDAV for the Storage Box in Hetzner's console.",
        documented: true,
    },
    Preset {
        id: "yandex",
        name: "Yandex Disk",
        address: "https://webdav.yandex.ru/Reader/",
        user_label: "Login",
        help: "Needs a Yandex 360 plan and an app password for WebDAV.",
        documented: true,
    },
    Preset {
        id: "seafile",
        name: "Seafile",
        address: "https://{server}/seafdav/Reader/",
        user_label: "E-mail address",
        help: "Your server's administrator must turn on SeafDAV.",
        documented: true,
    },
    Preset {
        id: "webdav",
        name: "Other WebDAV server",
        address: "{server}",
        user_label: "User name",
        help: "The full address of a folder, for example https://nas.local:5006/Reader/",
        documented: true,
    },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

impl Preset {
    pub fn needs_server(&self) -> bool {
        self.address.contains("{server}")
    }

    /// The WebDAV address for what the person typed. `server` may be typed with or without
    /// `https://` and a trailing `/`.
    pub fn address_for(&self, server: &str, user: &str) -> Result<String, &'static str> {
        let user = user.trim();
        let mut server = server.trim().trim_end_matches('/').to_string();
        if self.id == "webdav" {
            if server.is_empty() {
                return Err("Type the server's address.");
            }
            if !server.contains("://") {
                server = format!("https://{server}");
            }
            return Ok(format!("{server}/"));
        }
        if self.needs_server() {
            for scheme in ["https://", "http://"] {
                if let Some(rest) = server.strip_prefix(scheme) {
                    server = rest.to_string();
                }
            }
            // A path is fine (Nextcloud is often installed under /nextcloud); a login or query isn't.
            if server.is_empty() || server.starts_with('/') || server.contains(['?', '#', '@', ' ']) {
                return Err("Type the server's name, for example cloud.example.com");
            }
        }
        if self.address.contains("{user}") && user.is_empty() {
            return Err("Type your user name.");
        }
        if self.id == "hetzner" && !user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("Use the Storage Box user name, for example u123456");
        }
        Ok(self.address.replace("{server}", &server).replace("{user}", &encode(user)))
    }
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// All presets as JSON for the apps' provider list.
pub fn presets_json() -> String {
    let q = crate::json::quote;
    let items: Vec<String> = PRESETS
        .iter()
        .map(|p| {
            format!(
                "{{\"id\":{},\"name\":{},\"needsServer\":{},\"userLabel\":{},\"help\":{},\"documented\":{}}}",
                q(p.id),
                q(p.name),
                p.needs_server(),
                q(p.user_label),
                q(p.help),
                p.documented
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

// ---------------------------------------------------------------------------------------------
// Finding cloud folders on this computer

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

/// What the finder may look at. The real one reads the system; tests give a made-up computer.
pub trait Env {
    fn var(&self, name: &str) -> Option<String>;
    fn read(&self, path: &Path) -> Option<String>;
    fn is_dir(&self, path: &Path) -> bool;
    /// Names in a folder (empty if it can't be read).
    fn names(&self, path: &Path) -> Vec<String>;
}

pub struct SystemEnv;

impl Env for SystemEnv {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|v| !v.is_empty())
    }
    fn read(&self, path: &Path) -> Option<String> {
        // Config files are small; refuse anything big.
        let meta = std::fs::metadata(path).ok()?;
        if meta.len() > 1_000_000 {
            return None;
        }
        std::fs::read_to_string(path).ok()
    }
    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }
    fn names(&self, path: &Path) -> Vec<String> {
        std::fs::read_dir(path).map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default()
    }
}

/// A cloud folder found on this computer. Sync would use `path/Reader`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// `onedrive`, `onedrive-business`, `dropbox`, `googledrive`, `icloud`, `nextcloud`,
    /// `syncthing`, `box`, `pcloud`.
    pub provider: &'static str,
    /// Shown to people: "OneDrive", "Dropbox (work)".
    pub name: String,
    pub path: PathBuf,
}

/// Cloud folders on this computer, the system's own first, then by how many people use them.
/// Each path appears once. Only folders that exist are returned.
pub fn find_folders(os: Os, env: &dyn Env) -> Vec<Found> {
    let home = match os {
        Os::Windows => env.var("USERPROFILE"),
        _ => env.var("HOME"),
    }
    .map(PathBuf::from);
    let mut out: Vec<Found> = Vec::new();
    let mut add = |provider: &'static str, name: &str, path: PathBuf| {
        if env.is_dir(&path) && !out.iter().any(|f| f.path == path) {
            out.push(Found { provider, name: name.to_string(), path });
        }
    };
    match os {
        Os::Windows => {
            if let Some(p) = env.var("OneDriveConsumer").or_else(|| env.var("OneDrive").filter(|_| env.var("OneDriveCommercial").is_none())) {
                add("onedrive", "OneDrive", PathBuf::from(p));
            }
            if let Some(p) = env.var("OneDriveCommercial") {
                add("onedrive-business", "OneDrive (work or school)", PathBuf::from(p));
            }
            if let Some(h) = &home {
                add("icloud", "iCloud Drive", win(h, "iCloudDrive"));
                add("icloud", "iCloud Drive", win(h, "iCloud Drive"));
            }
            for base in [env.var("APPDATA"), env.var("LOCALAPPDATA")].into_iter().flatten() {
                dropbox(env, &win(Path::new(&base), "Dropbox\\info.json"), &mut add);
            }
            for letter in 'D'..='Z' {
                let root = PathBuf::from(format!("{letter}:\\"));
                for drive in ["My Drive", "Meine Ablage"] {
                    add("googledrive", "Google Drive", win(&root, drive));
                }
            }
            if let Some(base) = env.var("APPDATA") {
                nextcloud(env, &win(Path::new(&base), "Nextcloud\\nextcloud.cfg"), &mut add);
            }
            if let Some(h) = &home {
                add("box", "Box", win(h, "Box"));
            }
            add("pcloud", "pCloud", PathBuf::from("P:\\"));
            if let Some(base) = env.var("LOCALAPPDATA") {
                syncthing(env, &win(Path::new(&base), "Syncthing\\config.xml"), &mut add);
            }
        }
        Os::Mac => {
            let Some(h) = &home else { return out };
            add("icloud", "iCloud Drive", h.join("Library/Mobile Documents/com~apple~CloudDocs"));
            let cloud = h.join("Library/CloudStorage");
            let mut names = env.names(&cloud);
            names.sort();
            for n in &names {
                if n == "OneDrive-Personal" {
                    add("onedrive", "OneDrive", cloud.join(n));
                }
            }
            for n in &names {
                if let Some(org) = n.strip_prefix("OneDrive-").filter(|o| *o != "Personal") {
                    add("onedrive-business", &format!("OneDrive ({org})"), cloud.join(n));
                }
            }
            for n in &names {
                if n.starts_with("GoogleDrive-") {
                    for drive in ["My Drive", "Meine Ablage"] {
                        add("googledrive", "Google Drive", cloud.join(n).join(drive));
                    }
                }
            }
            dropbox(env, &h.join(".dropbox/info.json"), &mut add);
            for n in &names {
                if n == "Dropbox" || n.starts_with("Dropbox-") {
                    add("dropbox", "Dropbox", cloud.join(n));
                }
            }
            for n in &names {
                if n.starts_with("Box-") {
                    add("box", "Box", cloud.join(n));
                }
            }
            nextcloud(env, &h.join("Library/Preferences/Nextcloud/nextcloud.cfg"), &mut add);
            nextcloud(env, &h.join("Library/Containers/com.nextcloud.desktopclient/Data/Library/Preferences/Nextcloud/nextcloud.cfg"), &mut add);
            add("pcloud", "pCloud", h.join("pCloud Drive"));
            syncthing(env, &h.join("Library/Application Support/Syncthing/config.xml"), &mut add);
        }
        Os::Linux => {
            let Some(h) = &home else { return out };
            dropbox(env, &h.join(".dropbox/info.json"), &mut add);
            add("dropbox", "Dropbox", h.join("Dropbox"));
            let config = env.var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| h.join(".config"));
            nextcloud(env, &config.join("Nextcloud/nextcloud.cfg"), &mut add);
            add("nextcloud", "Nextcloud", h.join("Nextcloud"));
            add("pcloud", "pCloud", h.join("pCloudDrive"));
            let state = env.var("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| h.join(".local/state"));
            syncthing(env, &state.join("syncthing/config.xml"), &mut add);
            syncthing(env, &config.join("syncthing/config.xml"), &mut add);
        }
    }
    out
}

/// A Windows path, built the same way whichever system runs this (tests run everywhere).
fn win(base: &Path, rest: &str) -> PathBuf {
    let base = base.to_string_lossy();
    PathBuf::from(format!("{}\\{rest}", base.trim_end_matches('\\')))
}

/// Dropbox's `info.json`: `{"personal":{"path":"…",…},"business":{"path":"…",…}}`.
fn dropbox(env: &dyn Env, file: &Path, add: &mut dyn FnMut(&'static str, &str, PathBuf)) {
    let Some(text) = env.read(file) else { return };
    for (key, name) in [("personal", "Dropbox"), ("business", "Dropbox (work)")] {
        let Some(at) = text.find(&format!("\"{key}\"")) else { continue };
        if let Some(path) = json_string_after(&text[at..], "\"path\"") {
            add("dropbox", name, PathBuf::from(path));
        }
    }
}

/// The first JSON string value after `key` (enough for the small files read here).
fn json_string_after(text: &str, key: &str) -> Option<String> {
    let rest = &text[text.find(key)? + key.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

/// Nextcloud's INI file: `0\Folders\1\localPath=C:/Users/anna/Nextcloud/` (also `FoldersWithPlaceholders`).
fn nextcloud(env: &dyn Env, file: &Path, add: &mut dyn FnMut(&'static str, &str, PathBuf)) {
    let Some(text) = env.read(file) else { return };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        if k.trim().ends_with("\\localPath") && k.contains("Folders") {
            let v = v.trim().trim_matches('"');
            if !v.is_empty() {
                add("nextcloud", "Nextcloud", PathBuf::from(v.trim_end_matches(['/', '\\'])));
            }
        }
    }
}

/// Syncthing's `config.xml`: `<folder id="…" label="Books" path="/home/anna/Sync" …>`.
fn syncthing(env: &dyn Env, file: &Path, add: &mut dyn FnMut(&'static str, &str, PathBuf)) {
    let Some(text) = env.read(file) else { return };
    for tag in text.split("<folder ").skip(1) {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let attr = |name: &str| {
            let at = tag.find(&format!(" {name}=\"")).or_else(|| tag.starts_with(&format!("{name}=\"")).then_some(0))?;
            let rest = &tag[at + tag[at..].find('"')? + 1..];
            Some(xml_unescape(&rest[..rest.find('"')?]))
        };
        if let Some(path) = attr("path").filter(|p| !p.is_empty()) {
            let label = attr("label").filter(|l| !l.is_empty()).map(|l| format!("Syncthing: {l}")).unwrap_or_else(|| "Syncthing".to_string());
            add("syncthing", &label, PathBuf::from(path));
        }
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

pub fn found_json(found: &[Found]) -> String {
    let q = crate::json::quote;
    let items: Vec<String> = found
        .iter()
        .map(|f| {
            let path = f.path.join(FOLDER);
            format!("{{\"provider\":{},\"name\":{},\"root\":{},\"path\":{}}}", q(f.provider), q(&f.name), q(&f.path.to_string_lossy()), q(&path.to_string_lossy()))
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// The cloud folders on the computer this runs on.
pub fn find_folders_here() -> Vec<Found> {
    let os = if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Mac
    } else {
        Os::Linux
    };
    find_folders(os, &SystemEnv)
}

// ---------------------------------------------------------------------------------------------
// Testing a place before it is saved

/// The folder sync uses for a folder the person picked. Sync never mixes its files with
/// their own: a sync folder (one with `devices/` in it) is used as it is; a folder holding one
/// uses that ("Reader" first, the name every app makes at the top of a cloud drive, so all
/// devices meet there); an empty folder is used as it is; anything else, such as a folder of
/// books, gets a `Reader` folder inside (made by the connection test).
pub fn sync_folder_in(picked: &std::path::Path) -> std::path::PathBuf {
    let is_sync = |p: &std::path::Path| p.join("devices").is_dir();
    if is_sync(picked) {
        return picked.to_path_buf();
    }
    let mut children: Vec<std::path::PathBuf> = match std::fs::read_dir(picked) {
        Ok(rd) => rd.flatten().map(|e| e.path()).filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).collect(),
        Err(_) => return picked.to_path_buf(),
    };
    children.sort();
    let mut found: Vec<&std::path::PathBuf> = children.iter().filter(|c| is_sync(c)).collect();
    found.sort_by_key(|c| c.file_name().is_none_or(|n| n != "Reader"));
    match found.first() {
        Some(f) => (*f).clone(),
        None if children.is_empty() => picked.to_path_buf(),
        None => picked.join("Reader"),
    }
}

/// What the connection test found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// Everything sync needs works. `create_only` is false for servers that replace a file on
    /// a create-only write (nginx, rclone): sync is still safe there, because names never repeat.
    Works { create_only: bool },
    /// The person has to change something: the message says what.
    Problem(String),
}

impl Check {
    pub fn json(&self) -> String {
        match self {
            Check::Works { create_only } => format!("{{\"ok\":true,\"createOnly\":{create_only}}}"),
            Check::Problem(m) => format!("{{\"ok\":false,\"message\":{}}}", crate::json::quote(m)),
        }
    }
}

/// Writes one small test file into this device's own folder (`devices/<device>/`), checks it
/// can be listed, read back and deleted, and removes it again. Touches nothing else.
pub fn check_store(store: &dyn Store, device: &str, nonce: u64) -> Check {
    let dir = format!("devices/{device}");
    let path = format!("{dir}/check-{nonce:016x}.tmp");
    let problem = |what: &str, e: StoreError| Check::Problem(format!("{what}: {}", message(&e)));
    if let Err(e) = store.create(&path, b"first") {
        return problem("Couldn't write to this place", e);
    }
    let create_only = match store.create(&path, b"second") {
        Err(StoreError::AlreadyExists) => true,
        Ok(()) => false,
        Err(e) => {
            let _ = store.delete(&path);
            return problem("Couldn't write to this place", e);
        }
    };
    let expected: &[u8] = if create_only { b"first" } else { b"second" };
    let result = match store.read(&path) {
        Ok(b) if b == expected => match store.list(&dir) {
            Ok(names) if names.iter().any(|n| path.ends_with(n.as_str())) => None,
            Ok(_) => Some(Check::Problem("The test file was written but isn't listed. Try again in a minute.".into())),
            Err(e) => Some(problem("Couldn't list this place", e)),
        },
        Ok(_) => Some(Check::Problem("The test file came back changed. This place can't be used for sync.".into())),
        // Cloud folders may take a moment to show a new file; writing worked, which is what counts.
        Err(StoreError::NotReady) => None,
        Err(e) => Some(problem("Couldn't read the test file back", e)),
    };
    if let Err(e) = store.delete(&path)
        && result.is_none()
    {
        return problem("Couldn't delete the test file", e);
    }
    result.unwrap_or(Check::Works { create_only })
}

fn message(e: &StoreError) -> String {
    match e {
        StoreError::Io(m) => m.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_fill_in_addresses() {
        let nc = preset("nextcloud").unwrap();
        assert_eq!(nc.address_for("https://cloud.example.com/", "anna m").unwrap(), "https://cloud.example.com/remote.php/dav/files/anna%20m/Reader/");
        assert_eq!(nc.address_for("cloud.example.com", "anna").unwrap(), "https://cloud.example.com/remote.php/dav/files/anna/Reader/");
        assert!(nc.address_for("", "anna").is_err());
        assert_eq!(nc.address_for("example.com/nextcloud", "anna").unwrap(), "https://example.com/nextcloud/remote.php/dav/files/anna/Reader/");
        assert!(nc.address_for("anna:pw@example.com", "anna").is_err());
        assert!(nc.address_for("cloud.example.com", " ").is_err());
        assert_eq!(preset("hetzner").unwrap().address_for("", "u123456").unwrap(), "https://u123456.your-storagebox.de/Reader/");
        assert!(preset("hetzner").unwrap().address_for("", "u1/../x").is_err());
        assert_eq!(preset("webdav").unwrap().address_for("nas.local:5006/Reader", "").unwrap(), "https://nas.local:5006/Reader/");
        assert!(presets_json().contains("\"id\":\"magentacloud\""));
    }

    #[test]
    fn a_picked_folder_of_books_gets_its_own_sync_folder() {
        let d = std::env::temp_dir().join(format!("ur-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let empty = d.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(sync_folder_in(&empty), empty, "an empty folder is used as it is");
        let books = d.join("Books");
        std::fs::create_dir_all(&books).unwrap();
        std::fs::write(books.join("a.epub"), b"x").unwrap();
        std::fs::write(books.join(".DS_Store"), b"x").unwrap();
        assert_eq!(sync_folder_in(&books), books.join("Reader"), "never into a folder of books");
        std::fs::create_dir_all(books.join("Old Sync/devices")).unwrap();
        assert_eq!(sync_folder_in(&books), books.join("Old Sync"), "an existing sync folder there is used");
        std::fs::create_dir_all(books.join("Reader/devices")).unwrap();
        assert_eq!(sync_folder_in(&books), books.join("Reader"), "Reader wins, so all devices meet");
        assert_eq!(sync_folder_in(&books.join("Reader")), books.join("Reader"), "a sync folder is used as it is");
        assert_eq!(sync_folder_in(&d.join("missing")), d.join("missing"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
