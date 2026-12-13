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
    pub const ALL: [Theme; 3] = [Theme::Paper, Theme::Sepia, Theme::Night];

    /// The key used in settings: `paper`, `sepia`, `night`.
    pub fn key(self) -> &'static str {
        match self {
            Theme::Paper => "paper",
            Theme::Sepia => "sepia",
            Theme::Night => "night",
        }
    }

    /// The name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Theme::Paper => "Paper",
            Theme::Sepia => "Sepia",
            Theme::Night => "Night",
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Theme::Paper => Palette {
                background: "#ffffff",
                text: "#1a1a1a",
                secondary: "#5c5c5c",
                link: "#1d4f91",
                accent: "#b0532b",
                bar: "#f2f2f2",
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
                accent: "#e18154",
                bar: "#1c1c1e",
            },
        }
    }
}

/// The status line under the page, the same on every platform: `Page 4 of 54 · 27%`.
/// `page` counts from 0; `total` is how far through the whole book, 0 to 1.
pub fn status_line(page: i64, pages: i64, total: f64) -> String {
    let pages = pages.max(1);
    let page = page.clamp(0, pages - 1) + 1;
    let percent = if total.is_finite() { (total.clamp(0.0, 1.0) * 100.0).round() as i64 } else { 0 };
    format!("Page {page} of {pages} · {percent}%")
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
        assert_eq!(status_line(3, 54, 0.274), "Page 4 of 54 · 27%");
        assert_eq!(status_line(0, 0, f64::NAN), "Page 1 of 1 · 0%");
        assert_eq!(status_line(99, 10, 2.0), "Page 10 of 10 · 100%");
    }

    #[test]
    fn themes_json_lists_all_three() {
        let j = themes_json();
        assert!(j.starts_with("[{\"key\":\"paper\",\"label\":\"Paper\""));
        assert!(j.contains("\"key\":\"night\""));
    }
}
