//! Chapters are prepared for the reader before the web view sees them:
//! - the book's own scripts are removed (books never run code);
//! - a content security policy only lets the reader's own script run, and loads nothing from
//!   the internet;
//! - the reader's stylesheet, the settings and the reader script are linked in.

use crate::epub::Metadata;
use crate::settings::Settings;

const READER_JS: &str = include_str!("../../reader-js/reader.js");
const READER_CSS: &str = include_str!("../../reader-js/reader.css");

/// The reader's own files, served under `__reader/`.
pub fn reader_file(name: &str, settings: &Settings, meta: &Metadata) -> Option<(Vec<u8>, String)> {
    match name {
        "reader.js" => Some((READER_JS.as_bytes().to_vec(), "text/javascript; charset=utf-8".into())),
        "reader.css" => Some((READER_CSS.as_bytes().to_vec(), "text/css; charset=utf-8".into())),
        "settings.css" => {
            let mut css = settings.css();
            if meta.rtl {
                css.push_str(":root{--r-progression:rtl;}");
            }
            Some((css.into_bytes(), "text/css; charset=utf-8".into()))
        }
        _ => None,
    }
}

/// Find `needle` (ASCII, lowercase) in `hay` ignoring ASCII case, from byte `from`.
fn find_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || from >= h.len() {
        return None;
    }
    (from..=h.len().saturating_sub(n.len())).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

/// The end (one past `>`) of the tag starting at `start`, respecting quoted attributes.
fn tag_end(s: &str, start: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut quote = 0u8;
    for (i, &c) in b.iter().enumerate().skip(start) {
        match (quote, c) {
            (0, b'"') | (0, b'\'') => quote = c,
            (q, c) if q != 0 && c == q => quote = 0,
            (0, b'>') => return Some(i + 1),
            _ => {}
        }
    }
    None
}

/// Index of an opening tag `<name` followed by whitespace, `>` or `/`.
fn find_tag(s: &str, name: &str, from: usize) -> Option<usize> {
    let open = format!("<{name}");
    let mut at = from;
    while let Some(i) = find_ci(s, &open, at) {
        match s.as_bytes().get(i + open.len()) {
            Some(c) if c.is_ascii_whitespace() || *c == b'>' || *c == b'/' => return Some(i),
            _ => at = i + 1,
        }
    }
    None
}

/// Remove every `<script>` element.
fn strip_scripts(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    while let Some(i) = find_tag(s, "script", at) {
        out.push_str(&s[at..i]);
        let Some(end) = tag_end(s, i) else {
            // An unclosed tag: drop the rest, it can't be shown safely.
            return out;
        };
        if s.as_bytes()[end - 2] == b'/' {
            at = end;
            continue;
        }
        at = match find_ci(s, "</script", end) {
            Some(close) => tag_end(s, close).unwrap_or(s.len()),
            None => s.len(),
        };
    }
    out.push_str(&s[at..]);
    out
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

/// Add the book's language to `<html>` when the chapter names none, so the web view can
/// hyphenate it.
fn with_language(text: &str, lang: Option<&str>) -> String {
    let Some(lang) = lang.filter(|l| !l.is_empty()) else { return text.to_string() };
    let Some((i, end)) = find_tag(text, "html", 0).and_then(|i| tag_end(text, i).map(|e| (i, e))) else {
        return text.to_string();
    };
    let tag = &text[i..end];
    if find_ci(tag, "lang=", 0).is_some() {
        return text.to_string();
    }
    let close = if tag.ends_with("/>") { end - 2 } else { end - 1 };
    let l = escape_attr(lang);
    format!("{} lang=\"{l}\" xml:lang=\"{l}\"{}", &text[..close], &text[close..])
}

/// Prepare a chapter: see the module documentation. `origin` is where the web view loads the
/// book from; `lang` is the book's language, used when the chapter doesn't name one (it lets
/// the web view hyphenate).
/// `settings_version` goes into the settings link, so a web view never shows a chapter with
/// settings it cached before they changed.
#[cfg(test)]
pub fn chapter(text: &str, origin: &str, lang: Option<&str>, settings_version: u64) -> String {
    chapter_with(text, origin, lang, settings_version, None, None, "")
}

/// As `chapter`, naming the chapters before and after this one in the reading order (paths
/// from the book's root), so the page can turn into them without reloading.
/// `book` names the book (a short hash) in `<meta name="reader-book">`, so what the page keeps
/// between chapters (the last search) never shows in another book.
pub fn chapter_with(text: &str, origin: &str, lang: Option<&str>, settings_version: u64, prev: Option<&str>, next: Option<&str>, book: &str) -> String {
    let text = strip_scripts(text);
    // Scripts only from the reader's own folder; nothing from the internet, no plugins,
    // no frames; script may only read the book itself (footnotes in another file).
    let policy = format!(
        "default-src 'self' data:; script-src {origin}/__reader/; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data:; font-src 'self' data:; media-src 'self'; connect-src 'self'; \
         object-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'"
    );
    let mut head = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{}\"/>\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"/>\
         <link rel=\"stylesheet\" href=\"/__reader/reader.css\"/>",
        escape_attr(&policy)
    );
    if !book.is_empty() {
        head.push_str(&format!("<meta name=\"reader-book\" content=\"{}\"/>", escape_attr(book)));
    }
    for (name, path) in [("reader-prev", prev), ("reader-next", next)] {
        if let Some(path) = path {
            let url: String = path.split('/').map(percent_path).collect::<Vec<_>>().join("/");
            head.push_str(&format!("<meta name=\"{name}\" content=\"/{}\"/>", escape_attr(&url)));
        }
    }
    // The settings and the script come last in <head>, so their rules come after the book's.
    let tail = format!(
        "<link rel=\"stylesheet\" href=\"/__reader/settings.css?v={settings_version}\"/>\
         <script src=\"/__reader/reader.js\" defer=\"defer\"></script>"
    );

    let text = with_language(&text, lang);
    let mut out = String::with_capacity(text.len() + 1024);
    let wrapped = || format!("<head>{head}{tail}</head>");
    match find_tag(&text, "head", 0).and_then(|i| tag_end(&text, i)) {
        Some(end) => {
            out.push_str(&text[..end]);
            out.push_str(&head);
            let rest = &text[end..];
            match find_ci(rest, "</head", 0) {
                Some(c) => {
                    out.push_str(&rest[..c]);
                    out.push_str(&tail);
                    out.push_str(&rest[c..]);
                }
                None => {
                    out.push_str(&tail);
                    out.push_str(rest);
                }
            }
        }
        // No <head>: put one right after <html …>, or first of all.
        None => match find_tag(&text, "html", 0).and_then(|i| tag_end(&text, i)) {
            Some(end) => {
                out.push_str(&text[..end]);
                out.push_str(&wrapped());
                out.push_str(&text[end..]);
            }
            None => {
                out.push_str(&wrapped());
                out.push_str(&text);
            }
        },
    }
    out
}

/// A path segment for a URL: letters, digits and a few safe signs stay, the rest is %-encoded.
fn percent_path(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://book.local";

    #[test]
    fn removes_the_books_scripts() {
        let page = r#"<html><head><SCRIPT type="text/javascript">alert(1)</script><script src="x.js"/></head><body><p>Hi</p><script>
evil()</script ></body></html>"#;
        let out = chapter(page, ORIGIN, None, 0);
        assert!(!out.contains("alert"));
        assert!(!out.contains("x.js"));
        assert!(!out.contains("evil"));
        assert!(out.contains("<p>Hi</p>"));
        // Only the reader's own script is left.
        assert_eq!(out.matches("<script").count(), 1);
        assert!(out.contains("src=\"/__reader/reader.js\""));
    }

    #[test]
    fn does_not_take_header_for_head() {
        let page = "<html><body><header>T</header></body></html>";
        let out = chapter(page, ORIGIN, Some("de"), 0);
        assert!(out.contains("<header>T</header>"));
        assert!(out.starts_with("<html lang=\"de\" xml:lang=\"de\"><head>"));
    }

    #[test]
    fn locks_scripts_to_the_reader() {
        let out = chapter("<html><head><title>x</title></head><body/></html>", ORIGIN, None, 0);
        assert!(out.contains("script-src https://book.local/__reader/;"));
        assert!(out.contains("connect-src 'self'"));
        // The book's own styles come between the reader's base style and the settings.
        let base = out.find("reader.css").unwrap();
        let title = out.find("<title>").unwrap();
        let settings = out.find("settings.css").unwrap();
        assert!(base < title && title < settings);
    }

    #[test]
    fn keeps_an_existing_language() {
        let page = r#"<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="fr" lang="fr"><head></head><body/></html>"#;
        let out = chapter(page, ORIGIN, Some("de"), 0);
        assert!(!out.contains("\"de\""));
    }

    #[test]
    fn quoted_angle_brackets_do_not_end_a_tag() {
        let page = r#"<html><head data-x="a>b"><script>bad()</script></head><body/></html>"#;
        let out = chapter(page, ORIGIN, None, 0);
        assert!(!out.contains("bad()"));
        assert!(out.contains("data-x=\"a>b\""));
    }

    #[test]
    fn chapters_name_their_neighbours_for_turning_without_reloading() {
        let out = chapter_with("<html><head></head><body/></html>", ORIGIN, None, 0, Some("OEBPS/a b.xhtml"), Some("OEBPS/\"x\".xhtml"), "");
        assert!(out.contains(r#"<meta name="reader-prev" content="/OEBPS/a%20b.xhtml"/>"#), "{out}");
        assert!(out.contains(r#"<meta name="reader-next" content="/OEBPS/%22x%22.xhtml"/>"#), "{out}");
        let first = chapter_with("<html><head></head><body/></html>", ORIGIN, None, 0, None, Some("n.xhtml"), "b1");
        assert!(first.contains("<meta name=\"reader-book\" content=\"b1\"/>"));
        assert!(!first.contains("reader-prev") && first.contains("reader-next"));
    }
}
