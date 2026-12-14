//! "Paper & Shelf" for GTK (design/STYLE.md): one style sheet made from the look's colours
//! and the page theme's, both from the core. No other file holds a colour.

use reader_core::Theme;
use reader_core::style::Look;

/// Plain covers for books without a picture (STYLE.md, "Shapes and spacing").
pub const PLAIN_COVERS: [&str; 6] = ["#8c3b2e", "#3d5a6c", "#5b6b3a", "#b07a2a", "#6b4a6e", "#2b3a55"];
/// The title on a plain cover.
const PLAIN_COVER_TEXT: &str = "#fbf8f2";

/// Which plain cover a book gets: the sum of its title's UTF-8 bytes, modulo 6, so a book
/// looks the same on every device.
pub fn plain_cover(title: &str) -> usize {
    title.bytes().map(|b| b as usize).sum::<usize>() % PLAIN_COVERS.len()
}

/// `#rrggbb` or `#rrggbbaa` as red, green, blue and alpha (0 to 1).
pub fn parse_hex(hex: &str) -> Option<(u8, u8, u8, f64)> {
    let h = hex.strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    let alpha = if h.len() == 8 { byte(6)? as f64 / 255.0 } else { 1.0 };
    Some((byte(0)?, byte(2)?, byte(4)?, alpha))
}

/// A colour as GTK CSS reads it everywhere: `rgba(r,g,b,a)`.
pub fn rgba(hex: &str) -> String {
    let (r, g, b, a) = parse_hex(hex).unwrap_or((0, 0, 0, 1.0));
    format!("rgba({r},{g},{b},{a:.3})")
}

fn with_alpha((r, g, b): (u8, u8, u8), a: f64) -> String {
    format!("rgba({r},{g},{b},{a:.3})")
}

/// The style sheet for a look and the open (or next) book's page theme. `tint` is the current
/// book's cover colour; Glass draws soft blobs of it behind its see-through surfaces, as there
/// is no system blur behind windows on Linux.
pub fn css(look: Look, page: Theme, tint: Option<(u8, u8, u8)>) -> String {
    let c = look.colors();
    let p = page.palette();
    let ink = parse_hex(Look::Paper.colors().text).map_or((0, 0, 0), |(r, g, b, _)| (r, g, b));
    let shadow = if look.dark() { "rgba(0,0,0,0.450)".to_string() } else { with_alpha(ink, 0.18) };
    // Menus and popovers stay solid so they are readable over anything.
    let solid = if look.glass() { Look::Paper.colors().surface } else { c.surface };
    let (bg, surface, raised, selected) = (rgba(c.background), rgba(c.surface), rgba(c.surface_raised), rgba(c.selected));
    let (text, secondary, accent, on_accent) = (rgba(c.text), rgba(c.secondary), rgba(c.accent), rgba(c.on_accent));
    let (separator, track, positive, solid) = (rgba(c.separator), rgba(c.track), rgba(c.positive), rgba(solid));
    let item_radius = if look.glass() { 999 } else { 8 };

    let mut out = String::new();
    // Named colours, for the GTK theme's own widgets (dialogs, menus, file chooser).
    for (name, value) in [
        ("window_bg_color", &bg),
        ("window_fg_color", &text),
        ("view_bg_color", &surface),
        ("view_fg_color", &text),
        ("headerbar_bg_color", &raised),
        ("headerbar_fg_color", &text),
        ("headerbar_border_color", &separator),
        ("sidebar_bg_color", &raised),
        ("sidebar_fg_color", &text),
        ("card_bg_color", &raised),
        ("card_fg_color", &text),
        ("popover_bg_color", &solid),
        ("popover_fg_color", &text),
        ("dialog_bg_color", &solid),
        ("dialog_fg_color", &text),
        ("accent_bg_color", &accent),
        ("accent_fg_color", &on_accent),
        ("accent_color", &accent),
        ("borders", &separator),
        ("theme_bg_color", &bg),
        ("theme_fg_color", &text),
        ("theme_base_color", &surface),
        ("theme_text_color", &text),
        ("theme_selected_bg_color", &accent),
        ("theme_selected_fg_color", &on_accent),
        ("insensitive_fg_color", &secondary),
    ] {
        out.push_str(&format!("@define-color {name} {value};\n"));
    }

    // The window, and in Glass the cover-coloured light behind it.
    let blobs = if look.glass() {
        let t = tint.or_else(|| parse_hex(c.accent).map(|(r, g, b, _)| (r, g, b))).unwrap_or(ink);
        format!(
            " background-image: radial-gradient(ellipse farthest-side at 12% 8%, {a} 0%, {z} 100%), \
             radial-gradient(ellipse farthest-side at 92% 78%, {b} 0%, {z} 100%), \
             radial-gradient(ellipse farthest-side at 40% 105%, {d} 0%, {z} 100%);",
            a = with_alpha(t, 0.55),
            b = with_alpha(t, 0.40),
            d = with_alpha(t, 0.28),
            z = with_alpha(t, 0.0),
        )
    } else {
        String::new()
    };
    out.push_str(&format!("window.background {{ background-color: {bg}; color: {text};{blobs} }}\n"));
    out.push_str(&format!(
        "headerbar {{ background: {raised}; color: {text}; box-shadow: inset 0 -1px {separator}; }}\n\
         headerbar:backdrop {{ background: {raised}; }}\n\
         popover > contents, popover > arrow {{ background-color: {solid}; color: {text}; }}\n\
         button {{ border-radius: 9px; }}\n\
         entry, searchentry, passwordentry {{ border-radius: 9px; background-color: {raised}; color: {text}; box-shadow: inset 0 0 0 1px {separator}; }}\n\
         entry:focus-within, searchentry:focus-within {{ box-shadow: inset 0 0 0 2px {accent}; }}\n\
         button.suggested-action {{ background: {accent}; color: {on_accent}; box-shadow: none; }}\n\
         button.suggested-action:hover {{ background: {accent}; color: {on_accent}; box-shadow: inset 0 0 0 100px rgba(255,255,255,0.08); }}\n\
         button:focus-visible, checkbutton:focus-visible > check {{ outline: 2px solid {accent}; outline-offset: 2px; }}\n\
         checkbutton check:checked, checkbutton radio:checked {{ background-color: {accent}; color: {on_accent}; }}\n\
         .dim-label, .meta, .caption {{ color: {secondary}; }}\n\
         .meta {{ font-size: 9pt; }}\n\
         .caption {{ font-size: 9pt; font-weight: 600; }}\n\
         .positive {{ color: {positive}; }}\n"
    ));

    // The library (STYLE.md, "Library").
    out.push_str(&format!(
        ".library-main {{ background-color: {surface}; }}\n\
         .sidebar {{ background-color: {raised}; border-right: 1px solid {separator}; padding: 12px 8px; }}\n\
         .sidebar list {{ background: none; }}\n\
         .sidebar row {{ border-radius: {item_radius}px; padding: 8px 12px; margin: 1px 0; color: {text}; }}\n\
         .sidebar row:selected {{ background-color: {selected}; color: {text}; font-weight: 600; }}\n\
         .sidebar row:focus-visible {{ outline: 2px solid {accent}; outline-offset: -2px; }}\n\
         .sidebar button.sync-status {{ border-radius: 9px; padding: 8px 12px; background: none; box-shadow: none; color: {text}; }}\n\
         .sidebar button.sync-status:hover {{ background-color: {selected}; }}\n\
         .screen-title {{ font-family: \"Noto Serif\", serif; font-weight: 600; font-size: 22.5pt; color: {text}; }}\n\
         .library.narrow .screen-title {{ font-size: 21pt; }}\n\
         .segments button {{ border-radius: {item_radius}px; background: {raised}; color: {text}; box-shadow: none; padding: 4px 14px; }}\n\
         .segments button:checked {{ background: {selected}; font-weight: 600; box-shadow: inset 0 0 0 1px {separator}; }}\n\
         .continue-card {{ background-color: {raised}; border-radius: 12px; padding: 16px; }}\n\
         .card-title {{ font-family: \"Noto Serif\", serif; font-weight: 600; font-size: 14.25pt; color: {text}; }}\n\
         .book-title {{ font-family: \"Noto Serif\", serif; font-weight: 600; font-size: 10.5pt; color: {text}; }}\n\
         button.book {{ background: none; box-shadow: none; border-radius: 12px; padding: 6px; color: {text}; }}\n\
         button.book:hover {{ background-color: {selected}; }}\n\
         .cover {{ border-radius: 4px; box-shadow: 0 6px 14px {shadow}; }}\n\
         .plain-cover-title {{ color: {cover_text}; font-family: \"Noto Serif\", serif; font-weight: 600; font-size: 10.5pt; }}\n\
         .plain-cover-title.small {{ font-size: 7.5pt; }}\n\
         progressbar trough {{ background-color: {track}; min-height: 6px; border-radius: 3px; border: none; }}\n\
         progressbar progress {{ background-color: {accent}; min-height: 6px; border-radius: 3px; border: none; }}\n\
         .empty-label {{ color: {secondary}; }}\n",
        cover_text = rgba(PLAIN_COVER_TEXT),
    ));
    for (i, color) in PLAIN_COVERS.iter().enumerate() {
        out.push_str(&format!(".plain-cover-{i} {{ background-color: {}; }}\n", rgba(color)));
    }

    // The reading screen: the page in its theme; the bars in the look (STYLE.md, "Reading screen").
    out.push_str(&format!(
        ".reader-page {{ background: {page_bg}; }}\n\
         .reader-status {{ color: {page_sec}; background: {page_bg}; font-size: 0.8em; padding: 4px 24px 8px 24px; }}\n\
         .reader-bar {{ background: {surface}; color: {text}; border-top: 1px solid {separator}; padding: 6px 8px 10px 8px; }}\n\
         .reader-bar button {{ color: {accent}; background: none; border: none; box-shadow: none; min-width: 44px; min-height: 36px; }}\n\
         .reader-bar button:hover {{ background-color: {selected}; }}\n\
         .reader-bar button.theme {{ border-radius: 999px; padding-left: 14px; padding-right: 14px; }}\n\
         .reader-bar button.theme:checked {{ background: {accent}; color: {on_accent}; }}\n",
        page_bg = rgba(p.background),
        page_sec = rgba(p.secondary),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_become_rgba() {
        assert_eq!(rgba("#9a4722"), "rgba(154,71,34,1.000)");
        assert_eq!(rgba("#fffdf89e"), "rgba(255,253,248,0.620)");
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("123456"), None);
    }

    #[test]
    fn plain_covers_match_every_platform() {
        // "A" is 65: 65 % 6 = 5.
        assert_eq!(plain_cover("A"), 5);
        assert_eq!(plain_cover(""), 0);
        // UTF-8 bytes, not characters: é is 0xC3 0xA9 = 195 + 169 = 364, % 6 = 4.
        assert_eq!(plain_cover("é"), 4);
    }

    #[test]
    fn every_look_makes_a_style_sheet() {
        for look in Look::ALL {
            let sheet = css(look, look.page(), Some((10, 20, 30)));
            assert!(!sheet.contains('#'), "{look:?}: every colour is written as rgba()");
            assert_eq!(sheet.matches('{').count(), sheet.matches('}').count());
            assert!(sheet.contains(&rgba(look.colors().accent)));
            assert_eq!(sheet.contains("radial-gradient"), look.glass());
            assert!(sheet.contains(&rgba(look.page().palette().background)));
        }
        // Without a book, Glass glows in its accent.
        assert!(css(Look::Glass, Theme::Sepia, None).contains("rgba(154,71,34,0.550)"));
    }
}
