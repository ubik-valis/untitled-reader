//! Settings and reading positions, in a small text file on this computer only. The sync
//! settings live here too, but never the WebDAV password: that is kept by the Secret Service.

use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Paper,
    Sepia,
    Night,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Paper, Theme::Sepia, Theme::Night];

    pub fn key(self) -> &'static str {
        match self {
            Theme::Paper => "paper",
            Theme::Sepia => "sepia",
            Theme::Night => "night",
        }
    }

    pub fn from_key(k: &str) -> Theme {
        match k {
            "sepia" => Theme::Sepia,
            "night" => Theme::Night,
            _ => Theme::Paper,
        }
    }
}

/// Where sync goes (docs/SYNC.md, "Connecting an app").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyncMode {
    #[default]
    Off,
    Folder,
    WebDav,
}

impl SyncMode {
    pub fn key(self) -> &'static str {
        match self {
            SyncMode::Off => "off",
            SyncMode::Folder => "folder",
            SyncMode::WebDav => "webdav",
        }
    }

    pub fn from_key(k: &str) -> SyncMode {
        match k {
            "folder" => SyncMode::Folder,
            "webdav" => SyncMode::WebDav,
            _ => SyncMode::Off,
        }
    }
}

/// The sync settings, without the password.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncSettings {
    pub mode: SyncMode,
    /// This computer's name in the sync folder: a random lowercase UUID, made once.
    pub device: String,
    pub folder: String,
    pub url: String,
    pub user: String,
}

#[derive(Debug, PartialEq)]
pub struct State {
    pub font_size: u32,
    pub theme: Theme,
    pub positions: HashMap<String, (usize, f64)>,
    pub sync: SyncSettings,
}

impl Default for State {
    fn default() -> Self {
        State { font_size: 19, theme: Theme::Paper, positions: HashMap::new(), sync: SyncSettings::default() }
    }
}

/// A value that fits on one line of the state file.
pub fn one_line(v: &str) -> bool {
    !v.contains(['\n', '\r'])
}

/// A new random device name: a lowercase UUID from the kernel, or one made from 16 random bytes.
pub fn new_device() -> Option<String> {
    let kernel = std::fs::read_to_string("/proc/sys/kernel/random/uuid").ok().map(|u| u.trim().to_lowercase());
    if let Some(u) = kernel.filter(|u| valid_device(u)) {
        return Some(u);
    }
    let mut b = [0u8; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").ok()?, &mut b).ok()?;
    Some(uuid_from_bytes(b))
}

/// A version 4 UUID in lowercase.
fn uuid_from_bytes(mut b: [u8; 16]) -> String {
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

pub fn valid_device(d: &str) -> bool {
    reader_core::sync::hlc::valid_device(d)
}

impl State {
    /// The settings string the core understands (core/src/settings.rs).
    pub fn core_settings(&self) -> String {
        format!("font_size={};theme={}", self.font_size, self.theme.key())
    }

    pub fn parse(text: &str) -> State {
        let mut s = State::default();
        for line in text.lines() {
            let mut parts = line.splitn(2, '=');
            let (Some(k), Some(v)) = (parts.next(), parts.next()) else { continue };
            match k {
                "font_size" => s.font_size = v.parse().unwrap_or(19).clamp(12, 40),
                "theme" => s.theme = Theme::from_key(v),
                "sync" => s.sync.mode = SyncMode::from_key(v),
                "sync.device" => {
                    if valid_device(v) {
                        s.sync.device = v.to_string();
                    }
                }
                "sync.folder" => s.sync.folder = v.to_string(),
                "sync.url" => s.sync.url = v.to_string(),
                "sync.user" => s.sync.user = v.to_string(),
                _ => {
                    if let Some(id) = k.strip_prefix("position.")
                        && let Some((sp, p)) = v.split_once('|')
                        && let (Ok(sp), Ok(p)) = (sp.parse(), p.parse())
                    {
                        s.positions.insert(id.to_string(), (sp, p));
                    }
                }
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        let mut out = format!("font_size={}\ntheme={}\n", self.font_size, self.theme.key());
        let sync = &self.sync;
        if sync.mode != SyncMode::Off {
            out.push_str(&format!("sync={}\n", sync.mode.key()));
        }
        for (k, v) in [("device", &sync.device), ("folder", &sync.folder), ("url", &sync.url), ("user", &sync.user)] {
            // The dialog refuses values with a line break; this only guards the file's format.
            if !v.is_empty() && one_line(v) {
                out.push_str(&format!("sync.{k}={v}\n"));
            }
        }
        let mut ids: Vec<_> = self.positions.keys().collect();
        ids.sort();
        for id in ids {
            let (sp, p) = self.positions[id];
            // Book file names never contain a newline we would write: they are filtered on import.
            out.push_str(&format!("position.{id}={sp}|{p}\n"));
        }
        out
    }

    pub fn folder() -> PathBuf {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("untitled-reader")
    }

    pub fn load() -> State {
        std::fs::read_to_string(Self::folder().join("state")).map(|t| State::parse(&t)).unwrap_or_default()
    }

    /// Writes next to the file first, so a cut-off write never leaves a broken file.
    pub fn save(&self) {
        let dir = Self::folder();
        let _ = std::fs::create_dir_all(&dir);
        let temp = dir.join("state.tmp");
        if std::fs::write(&temp, self.serialize()).is_ok() {
            let _ = std::fs::rename(&temp, dir.join("state"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut s = State { font_size: 23, theme: Theme::Night, ..State::default() };
        s.positions.insert("book.epub".into(), (12, 0.25));
        assert_eq!(State::parse(&s.serialize()), s);
    }

    #[test]
    fn ignores_bad_lines_and_clamps() {
        let s = State::parse("font_size=400\ntheme=purple\nnonsense\nposition.x=a|b\n");
        assert_eq!(s.font_size, 40);
        assert_eq!(s.theme, Theme::Paper);
        assert!(s.positions.is_empty());
    }

    #[test]
    fn sync_settings_round_trip() {
        let sync = SyncSettings {
            mode: SyncMode::WebDav,
            device: "0f8e2c1a-5b7d-4e3f-9a6b-1c2d3e4f5a6b".into(),
            folder: "/home/alex/Nextcloud/Reader = books".into(),
            url: "https://cloud.example.org/remote.php/dav/files/alex/Reader/".into(),
            user: "alex".into(),
        };
        let mut s = State { sync, ..State::default() };
        assert_eq!(State::parse(&s.serialize()), s);
        s.sync.mode = SyncMode::Folder;
        assert_eq!(State::parse(&s.serialize()), s);
        s.sync.mode = SyncMode::Off;
        assert_eq!(State::parse(&s.serialize()), s);
        assert!(!s.serialize().contains("sync=off"));
        // No password is ever written.
        assert!(!s.serialize().to_lowercase().contains("password"));
    }

    #[test]
    fn sync_settings_are_checked() {
        let s = State::parse("sync=ftp\nsync.device=Not A Device\n");
        assert_eq!(s.sync, SyncSettings::default());
        let s = State { sync: SyncSettings { folder: "two\nlines".into(), ..SyncSettings::default() }, ..State::default() };
        assert!(!s.serialize().contains("two"));
        // Older files without sync lines load with sync off.
        assert_eq!(State::parse("font_size=20\ntheme=night\n").sync.mode, SyncMode::Off);
    }

    #[test]
    fn device_names_are_valid() {
        let d = new_device().expect("a random source");
        assert!(valid_device(&d), "{d}");
        assert_eq!(d.len(), 36);
        let u = uuid_from_bytes([0xff; 16]);
        assert_eq!(u, "ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert!(valid_device(&u));
        assert_ne!(new_device(), new_device());
    }

    #[test]
    fn settings_string_matches_core() {
        let s = State { font_size: 21, theme: Theme::Sepia, ..State::default() };
        let parsed = reader_core::Settings::parse(&s.core_settings());
        assert!(parsed.css().contains("--r-font-size:21px"));
        assert!(parsed.css().contains("#f4ecd8"));
    }
}
