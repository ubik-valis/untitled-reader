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
    /// Which face the text is set in: the book's own, or ours.
    pub font: Font,
    /// Use the book's own stylesheets (fonts, indents, spacing). Off: only the reader's styles.
    pub publisher: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// The book's fonts where it sets them; our serif elsewhere.
    Book,
    Serif,
    Sans,
}

impl Font {
    pub fn parse(s: &str) -> Font {
        match s {
            "serif" => Font::Serif,
            "sans" => Font::Sans,
            _ => Font::Book,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Font::Book => "book",
            Font::Serif => "serif",
            Font::Sans => "sans",
        }
    }
}

/// The faces: the same kind of face on every system (Apple, Windows, Android, most Linux).
const SERIF: &str = "Charter, \"Iowan Old Style\", Georgia, \"Noto Serif\", \"DejaVu Serif\", serif";
const SANS: &str = "system-ui, -apple-system, \"Segoe UI Variable Text\", \"Segoe UI\", Roboto, \"Noto Sans\", \"Cantarell\", sans-serif";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Paper,
    Sepia,
    Night,
    Nordic,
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
            font: Font::Book,
            publisher: true,
        }
    }
}

impl Theme {
    pub fn parse(s: &str) -> Theme {
        match s {
            "sepia" => Theme::Sepia,
            "night" => Theme::Night,
            "nordic" => Theme::Nordic,
            _ => Theme::Paper,
        }
    }
    fn colors(self) -> (&'static str, &'static str, &'static str) {
        let p = self.palette();
        (p.background, p.text, p.link)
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
                "font" => out.font = Font::parse(v),
                "publisher" => out.publisher = v == "1" || v == "true",
                _ => {}
            }
        }
        out
    }

    /// The CSS variables the reader's stylesheet uses, and the chosen face. The page script reads
    /// the `--r-set-*` values back for its text settings panel, and switches the book's own
    /// stylesheets off when `--r-set-publisher` is 0.
    pub fn css(&self) -> String {
        let face = match self.font {
            Font::Book => String::new(),
            // Code keeps its fixed-width face.
            f => format!(
                "body,body *:not(pre,pre *,code,code *,kbd,samp,tt,[data-r-ui],[data-r-ui] *){{font-family:{}!important;}}",
                if f == Font::Serif { SERIF } else { SANS }
            ),
        };
        format!(
            "{vars}:root{{--r-set-font:{font};--r-set-publisher:{publisher};--r-set-justify:{justify};}}{face}",
            vars = self.variables(),
            font = self.font.key(),
            publisher = u8::from(self.publisher),
            justify = u8::from(self.justify),
        )
    }

    fn variables(&self) -> String {
        let (bg, fg, link) = self.theme.colors();
        let p = self.theme.palette();
        format!(
            ":root{{--r-font-size:{fs}px;--r-line-height:{lh};--r-margin:{m}px;--r-max-line:{ml}ch;\
             --r-bg:{bg};--r-fg:{fg};--r-link:{link};--r-align:{al};--r-hyphens:{hy};\
             --r-accent:{accent};--r-bar:{bar};--r-quiet:{quiet};color-scheme:{cs};}}",
            accent = p.accent,
            bar = p.bar,
            quiet = p.secondary,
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

    #[test]
    fn every_key_and_its_limits() {
        let s = Settings::parse(" font_size = 21.5 ; line_height=1.8;margin=48;max_line=80;theme=sepia;justify=true;hyphenate=0;font=serif;publisher=false");
        assert_eq!((s.font_size, s.line_height, s.margin, s.max_line), (21.5, 1.8, 48.0, 80));
        assert_eq!((s.theme, s.justify, s.hyphenate, s.font, s.publisher), (Theme::Sepia, true, false, Font::Serif, false));
        let low = Settings::parse("font_size=1;line_height=0.1;margin=-5;max_line=3");
        assert_eq!((low.font_size, low.line_height, low.margin, low.max_line), (8.0, 1.0, 0.0, 30));
        let high = Settings::parse("font_size=1e9;line_height=99;margin=9999;max_line=99999");
        assert_eq!((high.font_size, high.line_height, high.margin, high.max_line), (96.0, 3.0, 200.0, 200));
        // Not numbers, or not finite: the default stays.
        let d = Settings::default();
        for bad in ["NaN", "inf", "-inf", "", "1,5", "0x10"] {
            let s = Settings::parse(&format!("font_size={bad};line_height={bad};margin={bad}"));
            assert_eq!((s.font_size, s.line_height, s.margin), (d.font_size, d.line_height, d.margin), "{bad}");
        }
        // The last value of a key wins (the apps add the theme after the page's settings).
        assert_eq!(Settings::parse("theme=night;theme=nordic").theme, Theme::Nordic);
        assert_eq!(Settings::parse("font_size=20;font_size=30").font_size, 30.0);
    }

    #[test]
    fn what_each_app_sends_is_understood() {
        // Mac/iPhone (a Double), Windows, Linux and Android before the panel was used.
        for (sent, size) in [
            ("font_size=19.0;justify=1;hyphenate=1;theme=paper", 19.0),
            ("font_size=23;justify=1;hyphenate=1;theme=night", 23.0),
        ] {
            let s = Settings::parse(sent);
            assert_eq!(s.font_size, size);
            assert!(s.justify && s.hyphenate && s.publisher && s.font == Font::Book);
        }
        // The page's own string, as its panel sends it, comes back as the values it reads.
        let s = Settings::parse("font_size=22;font=sans;line_height=1.3;margin=12;justify=0;hyphenate=0;publisher=0;theme=sepia");
        let css = s.css();
        for part in ["--r-font-size:22px", "--r-line-height:1.3", "--r-margin:12px", "--r-align:start", "--r-hyphens:manual",
                     "--r-set-font:sans", "--r-set-publisher:0", "--r-set-justify:0"] {
            assert!(css.contains(part), "{part} in {css}");
        }
    }

    #[test]
    fn nothing_sent_can_break_out_of_the_stylesheet() {
        let evil = "font=sans}body{display:none;font_size=20</style><script>;theme=x;publisher=1;margin=1;max_line=40";
        let css = Settings::parse(evil).css();
        assert!(!css.contains("display:none") && !css.contains("</style") && !css.contains("<script"));
        assert_eq!(css.matches('{').count(), css.matches('}').count());
    }

    #[test]
    fn night_is_dark_for_the_browser_too() {
        assert!(Settings::parse("theme=night").css().contains("color-scheme:dark"));
        for t in ["paper", "sepia", "nordic", "unknown"] {
            assert!(Settings::parse(&format!("theme={t}")).css().contains("color-scheme:light"), "{t}");
        }
    }

    #[test]
    fn font_and_publisher_styles() {
        let d = Settings::default().css();
        assert!(d.contains("--r-set-font:book") && d.contains("--r-set-publisher:1") && !d.contains("font-family"));
        let s = Settings::parse("font=sans;publisher=0;justify=0");
        let css = s.css();
        assert!(css.contains("--r-set-font:sans;--r-set-publisher:0;--r-set-justify:0"));
        assert!(css.contains("font-family:system-ui") && css.contains(":not(pre,pre *,code"));
        assert!(Settings::parse("font=serif").css().contains("font-family:Charter"));
        // Unknown faces are the book's.
        assert_eq!(Settings::parse("font=comic").font, Font::Book);
    }
}
