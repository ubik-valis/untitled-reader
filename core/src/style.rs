//! The look every app shares: colours for each theme and the wording of the status line.
//! Kept in the core so iOS, macOS, Android, Windows and Linux can't drift apart.
//! See `design/STYLE.md` for the whole style guide.

use crate::settings::Theme;

/// Colours for one theme, as `#rrggbb`. Every text colour has at least 4.5:1 contrast on its
/// background (WCAG AA); body text has at least 7:1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// The page.
    pub background: &'static str,
    /// Body text.
    pub text: &'static str,
    /// The status line and other quiet text.
    pub secondary: &'static str,
    /// Links inside the book.
    pub link: &'static str,
    /// Buttons, the selected theme, focus: the terracotta of the app icon, darkened where it
    /// needs more contrast.
    pub accent: &'static str,
    /// The control bars shown over the page.
    pub bar: &'static str,
}

impl Theme {
    pub const ALL: [Theme; 4] = [Theme::Paper, Theme::Sepia, Theme::Night, Theme::Nordic];

    /// The key used in settings: `paper`, `sepia`, `night`, `nordic`.
    pub fn key(self) -> &'static str {
        match self {
            Theme::Paper => "paper",
            Theme::Sepia => "sepia",
            Theme::Night => "night",
            Theme::Nordic => "nordic",
        }
    }

    /// The name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Theme::Paper => "Paper",
            Theme::Sepia => "Sepia",
            Theme::Night => "Night",
            Theme::Nordic => "Nordic",
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Theme::Paper => Palette {
                background: "#fbf8f2",
                text: "#1a1a1a",
                secondary: "#5a5045",
                link: "#1d4f91",
                accent: "#9a4722",
                bar: "#f3eee4",
            },
            Theme::Sepia => Palette {
                background: "#f4ecd8",
                text: "#3b2f22",
                secondary: "#66543f",
                link: "#6b3d12",
                accent: "#9a4722",
                bar: "#ebe0c6",
            },
            Theme::Night => Palette {
                background: "#000000",
                text: "#c8c8c8",
                secondary: "#9e9e9e",
                link: "#8fb3e8",
                accent: "#e8956b",
                bar: "#17191e",
            },
            Theme::Nordic => Palette {
                background: "#eef1ea",
                text: "#23302b",
                secondary: "#52605a",
                link: "#2c5878",
                accent: "#3b6654",
                bar: "#e1e8dd",
            },
        }
    }
}

/// The status line under the page, the same on every platform: `12 min left in chapter · 27%`,
/// or while the reading speed is still being learnt (`minutes_left` None)
/// `3 pages left in chapter · 27%`. `page` counts from 0 in the chapter's `pages`; `total` is how
/// far through the whole book, 0 to 1.
pub fn status_line(page: i64, pages: i64, total: f64, minutes_left: Option<f64>) -> String {
    let pages = pages.max(1);
    let left = pages - 1 - page.clamp(0, pages - 1);
    let percent = if total.is_finite() { (total.clamp(0.0, 1.0) * 100.0).round() as i64 } else { 0 };
    let first = match minutes_left.filter(|m| m.is_finite()) {
        _ if left == 0 => "Last page in chapter".to_string(),
        Some(m) => format!("{} left in chapter", crate::pace::duration(m)),
        None if left == 1 => "1 page left in chapter".to_string(),
        None => format!("{left} pages left in chapter"),
    };
    format!("{first} · {percent}%")
}

/// All themes with their names and colours, as JSON, for the apps' theme pickers and chrome.
pub fn themes_json() -> String {
    let items: Vec<String> = Theme::ALL
        .iter()
        .map(|t| {
            let p = t.palette();
            format!(
                "{{\"key\":\"{}\",\"label\":\"{}\",\"background\":\"{}\",\"text\":\"{}\",\"secondary\":\"{}\",\"link\":\"{}\",\"accent\":\"{}\",\"bar\":\"{}\"}}",
                t.key(),
                t.label(),
                p.background,
                p.text,
                p.secondary,
                p.link,
                p.accent,
                p.bar
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// The app around the page (library, settings, bars): "Paper & Shelf" in four looks.
/// Colours are `#rrggbb`, or `#rrggbbaa` for the see-through surfaces of the Glass look.
/// Each app maps them onto its own controls (see `design/STYLE.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Paper,
    Night,
    Nordic,
    Glass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookColors {
    /// Behind everything: the window, or what glass blurs.
    pub background: &'static str,
    /// The library's main area and cards.
    pub surface: &'static str,
    /// The sidebar, the "Continue reading" card, search fields.
    pub surface_raised: &'static str,
    /// The selected sidebar item or segment.
    pub selected: &'static str,
    pub text: &'static str,
    pub secondary: &'static str,
    /// Buttons, progress, focus.
    pub accent: &'static str,
    /// Text on an accent button.
    pub on_accent: &'static str,
    /// Lines and outlined buttons.
    pub separator: &'static str,
    /// The empty part of a progress bar.
    pub track: &'static str,
    /// "Synced" tick and other good news (always with words, never colour alone).
    pub positive: &'static str,
}

impl Look {
    pub const ALL: [Look; 4] = [Look::Paper, Look::Night, Look::Nordic, Look::Glass];

    pub fn key(self) -> &'static str {
        match self {
            Look::Paper => "paper",
            Look::Night => "night",
            Look::Nordic => "nordic",
            Look::Glass => "glass",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Look::Paper => "Paper",
            Look::Night => "Night",
            Look::Nordic => "Nordic",
            Look::Glass => "Glass",
        }
    }

    pub fn parse(s: &str) -> Option<Look> {
        Look::ALL.into_iter().find(|l| l.key() == s)
    }

    pub fn dark(self) -> bool {
        self == Look::Night
    }

    /// Whether surfaces are see-through over a blurred background (Liquid Glass on Apple,
    /// Mica and Acrylic on Windows; a frosted fill where the system has no blur).
    pub fn glass(self) -> bool {
        self == Look::Glass
    }

    /// The page theme a book opens in with this look, until someone picks another.
    pub fn page(self) -> Theme {
        match self {
            Look::Paper | Look::Glass => Theme::Sepia,
            Look::Night => Theme::Night,
            Look::Nordic => Theme::Nordic,
        }
    }

    pub fn colors(self) -> LookColors {
        match self {
            Look::Paper => LookColors {
                background: "#e9e3d7",
                surface: "#fbf8f2",
                surface_raised: "#f3eee4",
                selected: "#e8dfcf",
                text: "#2b2620",
                secondary: "#5a5045",
                accent: "#9a4722",
                on_accent: "#ffffff",
                separator: "#d8ccb8",
                track: "#e2d8c6",
                positive: "#2f6b3f",
            },
            Look::Night => LookColors {
                background: "#0e0f12",
                surface: "#17191e",
                surface_raised: "#121418",
                selected: "#262a31",
                text: "#ece8e1",
                secondary: "#a39e95",
                accent: "#e8956b",
                on_accent: "#17191e",
                separator: "#3a3e47",
                track: "#2a2d34",
                positive: "#7bc48e",
            },
            Look::Nordic => LookColors {
                background: "#d9e0d8",
                surface: "#f7f8f4",
                surface_raised: "#ecf0e9",
                selected: "#d9e3d5",
                text: "#1f2a26",
                secondary: "#475450",
                accent: "#3b6654",
                on_accent: "#ffffff",
                separator: "#c3cfc0",
                track: "#d2dbcf",
                positive: "#2f6b45",
            },
            Look::Glass => LookColors {
                background: "#e9e3d7",
                surface: "#fffdf89e",
                surface_raised: "#fffdf861",
                selected: "#ffffffbf",
                text: "#1e1b17",
                secondary: "#4a433b",
                accent: "#9a4722",
                on_accent: "#ffffff",
                separator: "#2b262026",
                track: "#2b26201f",
                positive: "#2f6b45",
            },
        }
    }
}

/// All looks with their colours, as JSON, for the apps' appearance setting and chrome.
pub fn looks_json() -> String {
    let items: Vec<String> = Look::ALL
        .iter()
        .map(|l| {
            let c = l.colors();
            format!(
                "{{\"key\":\"{}\",\"label\":\"{}\",\"dark\":{},\"glass\":{},\"page\":\"{}\",\"background\":\"{}\",\"surface\":\"{}\",\"surfaceRaised\":\"{}\",\"selected\":\"{}\",\"text\":\"{}\",\"secondary\":\"{}\",\"accent\":\"{}\",\"onAccent\":\"{}\",\"separator\":\"{}\",\"track\":\"{}\",\"positive\":\"{}\"}}",
                l.key(), l.label(), l.dark(), l.glass(), l.page().key(),
                c.background, c.surface, c.surface_raised, c.selected, c.text, c.secondary,
                c.accent, c.on_accent, c.separator, c.track, c.positive
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(hex: &str) -> f64 {
        let v: Vec<f64> = (0..3)
            .map(|i| u8::from_str_radix(&hex[1 + 2 * i..3 + 2 * i], 16).unwrap() as f64 / 255.0)
            .map(|c| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) })
            .collect();
        0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_theme_is_readable() {
        for t in Theme::ALL {
            let p = t.palette();
            assert!(contrast(p.text, p.background) >= 7.0, "{t:?} text");
            for (name, c) in [("secondary", p.secondary), ("link", p.link), ("accent", p.accent)] {
                assert!(contrast(c, p.background) >= 4.5, "{t:?} {name} on page");
            }
            assert!(contrast(p.text, p.bar) >= 7.0, "{t:?} text on bar");
            assert!(contrast(p.accent, p.bar) >= 4.5, "{t:?} accent on bar");
        }
    }

    #[test]
    fn status_line_reads_the_same_everywhere() {
        assert_eq!(status_line(3, 54, 0.274, None), "50 pages left in chapter · 27%");
        assert_eq!(status_line(8, 10, 0.5, None), "1 page left in chapter · 50%");
        assert_eq!(status_line(0, 0, f64::NAN, None), "Last page in chapter · 0%");
        assert_eq!(status_line(99, 10, 2.0, Some(3.0)), "Last page in chapter · 100%");
        assert_eq!(status_line(3, 54, 0.274, Some(12.4)), "12 min left in chapter · 27%");
        assert_eq!(status_line(3, 54, 0.274, Some(0.3)), "Less than a minute left in chapter · 27%");
        assert_eq!(status_line(3, 54, 0.274, Some(f64::INFINITY)), "50 pages left in chapter · 27%");
    }

    #[test]
    fn every_look_is_readable() {
        // Glass surfaces are see-through: check text on the lightest and darkest thing that can
        // be behind them (white glass over the paper background).
        fn solid(c: &str, under: &str) -> String {
            if c.len() == 7 {
                return c.to_string();
            }
            let a = u8::from_str_radix(&c[7..9], 16).unwrap() as f64 / 255.0;
            let mix = |i: usize| {
                let f = u8::from_str_radix(&c[1 + 2 * i..3 + 2 * i], 16).unwrap() as f64;
                let b = u8::from_str_radix(&under[1 + 2 * i..3 + 2 * i], 16).unwrap() as f64;
                (f * a + b * (1.0 - a)).round() as u8
            };
            format!("#{:02x}{:02x}{:02x}", mix(0), mix(1), mix(2))
        }
        for l in Look::ALL {
            let c = l.colors();
            for under in [c.background, "#3d5a6c"] {
                for bg in [c.surface, c.surface_raised, c.selected] {
                    let bg = solid(bg, under);
                    if l.glass() && under != c.background {
                        // Over a dark cover, Glass must still be light enough for body text.
                        assert!(
                            contrast(c.text, &bg) >= 4.5,
                            "{l:?} text on {bg} over {under}"
                        );
                        continue;
                    }
                    assert!(contrast(c.text, &bg) >= 7.0, "{l:?} text on {bg}");
                    assert!(contrast(c.secondary, &bg) >= 4.5, "{l:?} secondary on {bg}");
                    assert!(contrast(c.accent, &bg) >= 4.5, "{l:?} accent on {bg}");
                }
            }
            assert!(contrast(c.on_accent, c.accent) >= 4.5, "{l:?} button text");
            assert!(
                contrast(c.positive, &solid(c.surface_raised, c.background)) >= 4.5,
                "{l:?} positive"
            );
            assert_eq!(Look::parse(l.key()), Some(l));
        }
        assert!(looks_json().contains(
            "\"key\":\"glass\",\"label\":\"Glass\",\"dark\":false,\"glass\":true,\"page\":\"sepia\""
        ));
    }

    #[test]
    fn themes_json_lists_every_theme() {
        let j = themes_json();
        assert!(j.starts_with("[{\"key\":\"paper\",\"label\":\"Paper\""));
        assert!(j.contains("\"key\":\"night\""));
        assert!(j.contains("\"key\":\"nordic\""));
    }
}
