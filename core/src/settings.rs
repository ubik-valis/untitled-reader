//! How pages look. Kept in the core so every platform offers the same choices and the
//! reader script gets them the same way (as CSS variables in `__reader/settings.css`).

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Body text size in CSS pixels.
    pub font_size: f32,
    /// Line height as a multiple of the text size.
    pub line_height: f32,
    /// Side margins in CSS pixels.
    pub margin: f32,
    /// Longest line, in characters (about); keeps lines readable on wide screens.
    pub max_line: u32,
    pub theme: Theme,
    pub justify: bool,
    pub hyphenate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Paper,
    Sepia,
    Night,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            font_size: 19.0,
            line_height: 1.5,
            margin: 24.0,
            max_line: 70,
            theme: Theme::Paper,
            justify: true,
            hyphenate: true,
        }
    }
}

impl Theme {
    pub fn parse(s: &str) -> Theme {
        match s {
            "sepia" => Theme::Sepia,
            "night" => Theme::Night,
            _ => Theme::Paper,
        }
    }
    fn colors(self) -> (&'static str, &'static str, &'static str) {
        // (background, text, links). Contrast of text on background ≥ 7:1 in every theme.
        match self {
            Theme::Paper => ("#ffffff", "#1a1a1a", "#1d4f91"),
            Theme::Sepia => ("#f4ecd8", "#3b2f22", "#6b3d12"),
            Theme::Night => ("#000000", "#c8c8c8", "#8fb3e8"),
        }
    }
}

impl Settings {
    /// Read the settings from the small `key=value;…` form the platform apps send.
    /// Unknown keys and bad values are ignored, so an older core accepts newer apps.
    pub fn parse(s: &str) -> Settings {
        let mut out = Settings::default();
        for pair in s.split(';') {
            let Some((k, v)) = pair.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let num = v.parse::<f32>().ok().filter(|n| n.is_finite());
            match k {
                "font_size" => {
                    if let Some(n) = num {
                        out.font_size = n.clamp(8.0, 96.0)
                    }
                }
                "line_height" => {
                    if let Some(n) = num {
                        out.line_height = n.clamp(1.0, 3.0)
                    }
                }
                "margin" => {
                    if let Some(n) = num {
                        out.margin = n.clamp(0.0, 200.0)
                    }
                }
                "max_line" => {
                    if let Some(n) = num {
                        out.max_line = (n as u32).clamp(30, 200)
                    }
                }
                "theme" => out.theme = Theme::parse(v),
                "justify" => out.justify = v == "1" || v == "true",
                "hyphenate" => out.hyphenate = v == "1" || v == "true",
                _ => {}
            }
        }
        out
    }

    /// The CSS variables the reader's stylesheet uses.
    pub fn css(&self) -> String {
        let (bg, fg, link) = self.theme.colors();
        format!(
            ":root{{--r-font-size:{fs}px;--r-line-height:{lh};--r-margin:{m}px;--r-max-line:{ml}ch;\
             --r-bg:{bg};--r-fg:{fg};--r-link:{link};--r-align:{al};--r-hyphens:{hy};\
             color-scheme:{cs};}}",
            fs = self.font_size,
            lh = self.line_height,
            m = self.margin,
            ml = self.max_line,
            al = if self.justify { "justify" } else { "start" },
            hy = if self.hyphenate { "auto" } else { "manual" },
            cs = if self.theme == Theme::Night { "dark" } else { "light" },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_clamps() {
        let s = Settings::parse("font_size=200;theme=night;justify=0;bogus=1;margin=abc");
        assert_eq!(s.font_size, 96.0);
        assert_eq!(s.theme, Theme::Night);
        assert!(!s.justify);
        assert_eq!(s.margin, Settings::default().margin);
        assert!(s.css().contains("--r-bg:#000000"));
    }
}
