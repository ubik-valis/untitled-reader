//! Settings and reading positions, in a small text file on this computer only.

use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Paper,
    Sepia,
    Night,
}

impl Theme {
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

    pub fn next(self) -> Theme {
        match self {
            Theme::Paper => Theme::Sepia,
            Theme::Sepia => Theme::Night,
            Theme::Night => Theme::Paper,
        }
    }

    /// Background and footer text colours, matching the core's page colours.
    pub fn colors(self) -> (&'static str, &'static str) {
        match self {
            Theme::Paper => ("#ffffff", "#5c5c5c"),
            Theme::Sepia => ("#f4ecd8", "#66543f"),
            Theme::Night => ("#000000", "#9e9e9e"),
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct State {
    pub font_size: u32,
    pub theme: Theme,
    pub positions: HashMap<String, (usize, f64)>,
}

impl Default for State {
    fn default() -> Self {
        State { font_size: 19, theme: Theme::Paper, positions: HashMap::new() }
    }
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
                _ => {
                    if let Some(id) = k.strip_prefix("position.") {
                        if let Some((sp, p)) = v.split_once('|') {
                            if let (Ok(sp), Ok(p)) = (sp.parse(), p.parse()) {
                                s.positions.insert(id.to_string(), (sp, p));
                            }
                        }
                    }
                }
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        let mut out = format!("font_size={}\ntheme={}\n", self.font_size, self.theme.key());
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
    fn settings_string_matches_core() {
        let s = State { font_size: 21, theme: Theme::Sepia, ..State::default() };
        let parsed = reader_core::Settings::parse(&s.core_settings());
        assert!(parsed.css().contains("--r-font-size:21px"));
        assert!(parsed.css().contains("#f4ecd8"));
    }
}
