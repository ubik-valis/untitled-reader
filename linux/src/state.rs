//! Settings, reading positions and when each book was last read, in a small text file on this computer only. The sync
//! settings live here too, but never the WebDAV password: that is kept by the Secret Service.

use std::collections::HashMap;
use std::path::PathBuf;

pub use reader_core::Theme;
pub use reader_core::style::Look;

/// The **Appearance** setting (design/STYLE.md, "Four looks").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// Paper when the desktop prefers light, Night when it prefers dark.
    #[default]
    Automatic,
    Fixed(Look),
}

impl Appearance {
    pub const ALL: [Appearance; 5] =
        [Appearance::Automatic, Appearance::Fixed(Look::Paper), Appearance::Fixed(Look::Night), Appearance::Fixed(Look::Nordic), Appearance::Fixed(Look::Glass)];

    pub fn key(self) -> &'static str {
        match self {
            Appearance::Automatic => "automatic",
            Appearance::Fixed(l) => l.key(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Appearance::Automatic => "Automatic",
            Appearance::Fixed(l) => l.label(),
        }
    }

    pub fn from_key(k: &str) -> Appearance {
        Look::parse(k).map_or(Appearance::Automatic, Appearance::Fixed)
    }

    /// The look to show. Glass has no system blur here and falls back to Paper when the
    /// desktop asks for high contrast.
    pub fn resolve(self, dark: bool, high_contrast: bool) -> Look {
        let look = match self {
            Appearance::Automatic if dark => Look::Night,
            Appearance::Automatic => Look::Paper,
            Appearance::Fixed(l) => l,
        };
        if look.glass() && high_contrast { Look::Paper } else { look }
    }
}

/// When a book was last read and how far, for sorting and the library's "62%" or "Finished".
#[derive(Clone, Debug, PartialEq)]
pub struct ReadRecord {
    /// Seconds since 1970.
    pub when: u64,
    /// How far through the whole book, 0 to 1.
    pub total: f64,
    /// The last page was reached.
    pub finished: bool,
    /// The chapter's title, for the Continue reading card.
    pub chapter: String,
}

impl ReadRecord {
    fn parse(v: &str) -> Option<ReadRecord> {
        let mut parts = v.splitn(4, '|');
        let when = parts.next()?.parse().ok()?;
        let total: f64 = parts.next()?.parse().ok()?;
        let finished = parts.next()? == "1";
        let chapter = parts.next().unwrap_or("").to_string();
        total.is_finite().then(|| ReadRecord { when, total: total.clamp(0.0, 1.0), finished, chapter })
    }

    fn serialize(&self) -> String {
        let chapter: String = self.chapter.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
        format!("{}|{}|{}|{}", self.when, self.total, if self.finished { 1 } else { 0 }, chapter)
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

impl SyncSettings {
    /// Both sync with the same place (same folder, or same address). When the place changes,
    /// this computer joins the library there (`Session::join_library`).
    pub fn same_place(&self, other: &SyncSettings) -> bool {
        self.mode == other.mode
            && match self.mode {
                SyncMode::Off => true,
                SyncMode::Folder => self.folder == other.folder,
                SyncMode::WebDav => self.url == other.url,
            }
    }
}

#[derive(Debug, PartialEq)]
pub struct State {
    pub font_size: u32,
    /// What the page's "Aa" panel sent ("font_size=…;font=…;…"); empty until someone changes
    /// it there, and then `font_size` is only the old setting.
    pub typography: String,
    /// The reading speed for "time left" (core pace.rs): "words per minute|turns". Never sent.
    pub pace: String,
    /// How the library is ordered: "recent" (the default), "title" or "author".
    pub library_sort: String,
    /// Answers to "these may be one series" (reader_core::series::Choices as JSON).
    pub series_choices: String,
    /// The page theme picked in the reader; `None` follows the look ([`Look::page`]).
    pub theme: Option<Theme>,
    pub appearance: Appearance,
    pub positions: HashMap<String, (usize, f64)>,
    /// By book file name, like `positions`.
    pub read: HashMap<String, ReadRecord>,
    pub sync: SyncSettings,
    /// Automatic updates (update.rs): None until the person has been asked.
    pub update_auto: Option<bool>,
    /// When updates were last checked (seconds since 1970).
    pub update_checked: u64,
}

impl Default for State {
    fn default() -> Self {
        State {
            font_size: 19,
            typography: String::new(),
            pace: String::new(),
            library_sort: "recent".into(),
            series_choices: String::new(),
            theme: None,
            appearance: Appearance::Automatic,
            positions: HashMap::new(),
            read: HashMap::new(),
            sync: SyncSettings::default(),
            update_auto: None,
            update_checked: 0,
        }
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
    /// The page theme: the one picked in the reader, else the look's own.
    pub fn page_theme(&self, look: Look) -> Theme {
        self.theme.unwrap_or(look.page())
    }

    /// The settings string the core understands (core/src/settings.rs).
    pub fn core_settings(&self, look: Look) -> String {
        let text = if self.typography.is_empty() { format!("font_size={};justify=1;hyphenate=1", self.font_size) } else { self.typography.clone() };
        format!("{text};theme={}", self.page_theme(look).key())
    }

    /// The page's text settings, if they are the plain `key=value;…` form (the theme stays ours).
    pub fn valid_typography(v: &str) -> bool {
        (1..=300).contains(&v.len()) && !v.contains("theme=") && v.bytes().all(|c| c.is_ascii_alphanumeric() || b"_=;.".contains(&c))
    }

    pub fn parse(text: &str) -> State {
        let mut s = State::default();
        for line in text.lines() {
            let mut parts = line.splitn(2, '=');
            let (Some(k), Some(v)) = (parts.next(), parts.next()) else { continue };
            match k {
                "font_size" => s.font_size = v.parse().unwrap_or(19).clamp(12, 40),
                "theme" => s.theme = Theme::ALL.into_iter().find(|t| t.key() == v),
                "pace" => s.pace = reader_core::pace::Pace::parse(v).to_text(),
                "library_sort" if matches!(v, "recent" | "title" | "author" | "series") => s.library_sort = v.to_string(),
                "series_choices" => s.series_choices = reader_core::series::Choices::parse(v).json(),
                "typography" => {
                    if State::valid_typography(v) {
                        s.typography = v.to_string();
                    }
                }
                "appearance" => s.appearance = Appearance::from_key(v),
                "sync" => s.sync.mode = SyncMode::from_key(v),
                "sync.device" => {
                    if valid_device(v) {
                        s.sync.device = v.to_string();
                    }
                }
                "sync.folder" => s.sync.folder = v.to_string(),
                "sync.url" => s.sync.url = v.to_string(),
                "sync.user" => s.sync.user = v.to_string(),
                "update.auto" => s.update_auto = v.parse().ok(),
                "update.checked" => s.update_checked = v.parse().unwrap_or(0),
                _ => {
                    if let Some(id) = k.strip_prefix("read.")
                        && let Some(r) = ReadRecord::parse(v)
                    {
                        s.read.insert(id.to_string(), r);
                    } else if let Some(id) = k.strip_prefix("position.")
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
        let mut out = format!("font_size={}\n", self.font_size);
        if !self.series_choices.is_empty() {
            out.push_str(&format!("series_choices={}\n", self.series_choices));
        }
        if self.library_sort != "recent" {
            out.push_str(&format!("library_sort={}\n", self.library_sort));
        }
        if !self.pace.is_empty() && self.pace != reader_core::pace::Pace::NEW.to_text() {
            out.push_str(&format!("pace={}\n", self.pace));
        }
        if !self.typography.is_empty() {
            out.push_str(&format!("typography={}\n", self.typography));
        }
        if let Some(t) = self.theme {
            out.push_str(&format!("theme={}\n", t.key()));
        }
        if self.appearance != Appearance::Automatic {
            out.push_str(&format!("appearance={}\n", self.appearance.key()));
        }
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
        if let Some(a) = self.update_auto {
            out.push_str(&format!("update.auto={a}\nupdate.checked={}\n", self.update_checked));
        }
        let mut ids: Vec<_> = self.positions.keys().collect();
        ids.sort();
        for id in ids {
            let (sp, p) = self.positions[id];
            // Book file names never contain a newline we would write: they are filtered on import.
            out.push_str(&format!("position.{id}={sp}|{p}\n"));
        }
        let mut ids: Vec<_> = self.read.keys().collect();
        ids.sort();
        for id in ids {
            out.push_str(&format!("read.{id}={}\n", self.read[id].serialize()));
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
        let mut s = State { font_size: 23, theme: Some(Theme::Nordic), appearance: Appearance::Fixed(Look::Glass), ..State::default() };
        s.positions.insert("book.epub".into(), (12, 0.25));
        s.read.insert("book.epub".into(), ReadRecord { when: 1_765_000_000, total: 0.62, finished: false, chapter: "Chapter 12 | The | end".into() });
        s.read.insert("done.epub".into(), ReadRecord { when: 1, total: 1.0, finished: true, chapter: String::new() });
        assert_eq!(State::parse(&s.serialize()), s);
        assert_eq!(State::parse(&State::default().serialize()), State::default());
    }

    #[test]
    fn ignores_bad_lines_and_clamps() {
        let s = State::parse("font_size=400\ntheme=purple\nappearance=chrome\nnonsense\nposition.x=a|b\nread.x=soon|1|1|\nread.y=1|NaN|0|\n");
        assert_eq!(s.font_size, 40);
        assert_eq!(s.theme, None);
        assert_eq!(s.appearance, Appearance::Automatic);
        assert!(s.positions.is_empty());
        assert!(s.read.is_empty());
        // Files from before the looks keep the theme that was picked.
        assert_eq!(State::parse("theme=paper\n").theme, Some(Theme::Paper));
        let chapter = ReadRecord { when: 2, total: 0.5, finished: false, chapter: "two\nlines".into() };
        assert_eq!(ReadRecord::parse(&chapter.serialize()).unwrap().chapter, "two lines");
    }

    #[test]
    fn appearance_resolves() {
        assert_eq!(Appearance::Automatic.resolve(false, false), Look::Paper);
        assert_eq!(Appearance::Automatic.resolve(true, false), Look::Night);
        assert_eq!(Appearance::Fixed(Look::Nordic).resolve(true, true), Look::Nordic);
        assert_eq!(Appearance::Fixed(Look::Glass).resolve(false, false), Look::Glass);
        assert_eq!(Appearance::Fixed(Look::Glass).resolve(true, true), Look::Paper);
        for a in Appearance::ALL {
            assert_eq!(Appearance::from_key(a.key()), a);
        }
        // Each look opens books in its own page theme until one is picked.
        let mut s = State::default();
        assert_eq!(s.page_theme(Look::Night), Theme::Night);
        assert_eq!(s.page_theme(Look::Paper), Theme::Sepia);
        s.theme = Some(Theme::Paper);
        assert_eq!(s.page_theme(Look::Night), Theme::Paper);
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
    fn a_new_place_is_noticed() {
        let folder = SyncSettings { mode: SyncMode::Folder, folder: "/home/a/Dropbox/Reader".into(), url: "https://x.example/".into(), ..SyncSettings::default() };
        assert!(folder.same_place(&folder.clone()));
        // The address doesn't matter for a folder.
        assert!(folder.same_place(&SyncSettings { url: String::new(), ..folder.clone() }));
        assert!(!folder.same_place(&SyncSettings { folder: "/home/a/Nextcloud/Reader".into(), ..folder.clone() }));
        assert!(!folder.same_place(&SyncSettings { mode: SyncMode::WebDav, ..folder.clone() }));
        let off = SyncSettings { mode: SyncMode::Off, ..folder.clone() };
        assert!(!off.same_place(&folder));
        let dav = SyncSettings { mode: SyncMode::WebDav, ..folder.clone() };
        assert!(dav.same_place(&SyncSettings { user: "other".into(), folder: String::new(), ..dav.clone() }));
        assert!(!dav.same_place(&SyncSettings { url: "https://y.example/".into(), ..dav.clone() }));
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
    fn text_settings_are_kept_and_checked() {
        let from_page = "font_size=22;font=sans;line_height=1.3;margin=12;justify=0;hyphenate=0;publisher=0";
        let s = State { typography: from_page.into(), ..State::default() };
        assert_eq!(State::parse(&s.serialize()).typography, from_page);
        assert!(State::valid_typography(from_page));
        for bad in ["", "theme=night", "font_size=20;theme=paper", "font=sans}body{x", "font=<script>", "font=säns", &"a".repeat(301)] {
            assert!(!State::valid_typography(bad), "{bad}");
            // A bad line in the file is ignored.
            assert_eq!(State::parse(&format!("typography={bad}\n")).typography, "", "{bad}");
        }
        // Nothing saved: nothing written.
        assert!(!State::default().serialize().contains("typography"));
        assert!(!State::default().serialize().contains("pace"));
        // The library's order is kept; anything else is the default.
        let s = State { library_sort: "author".into(), ..State::default() };
        assert_eq!(State::parse(&s.serialize()).library_sort, "author");
        assert_eq!(State::parse("library_sort=size\n").library_sort, "recent");
        let s = State { library_sort: "series".into(), series_choices: r#"{"combine":{"a=b":"A"},"apart":["x"]}"#.into(), ..State::default() };
        let back = State::parse(&s.serialize());
        assert_eq!((back.library_sort.as_str(), back.series_choices.as_str()), ("series", r#"{"combine":{"a=b":"A"},"apart":["x"]}"#));
        // The reading speed is kept; a broken one is a new reader.
        let s = State { pace: "231.5|12".into(), ..State::default() };
        assert_eq!(State::parse(&s.serialize()).pace, "231.5|12");
        assert_eq!(State::parse("pace=fast\n").pace, "0.0|0");
    }

    #[test]
    fn settings_string_matches_core() {
        let s = State { font_size: 21, theme: Some(Theme::Sepia), typography: "font_size=22;font=sans;publisher=0".into(), ..State::default() };
        let parsed = reader_core::Settings::parse(&s.core_settings(Look::Night));
        // The page's text settings win over the old size; the theme stays the app's.
        assert!(parsed.css().contains("--r-font-size:22px"));
        assert!(parsed.css().contains("--r-set-font:sans") && parsed.css().contains("--r-set-publisher:0"));
        assert!(parsed.css().contains("#f4ecd8"));
        // Before the panel is used: the old size.
        let old = State { font_size: 21, ..State::default() };
        assert!(reader_core::Settings::parse(&old.core_settings(Look::Night)).css().contains("--r-font-size:21px"));
        let nordic = reader_core::Settings::parse(&State::default().core_settings(Look::Nordic));
        assert_eq!(nordic.theme, Theme::Nordic);
    }
}
