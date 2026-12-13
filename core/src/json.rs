//! The book's metadata as JSON for the platform apps. Written by hand: it's small, and it saves
//! a dependency.
//!
//! ```json
//! {"title":"…","authors":["…"],"language":"en","rtl":false,"fixedLayout":false,
//!  "cover":"OEBPS/cover.jpg"|null,
//!  "spine":[{"href":"OEBPS/ch1.xhtml","linear":true,"size":12345}],
//!  "toc":[{"title":"…","href":"OEBPS/ch1.xhtml#s1","children":[…]}]}
//! ```

use crate::epub::{Metadata, TocEntry};
use std::fmt::Write;

/// `s` as a JSON string, quotes included.
pub fn quote(s: &str) -> String {
    let mut out = String::new();
    string(&mut out, s);
    out
}

pub fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // U+2028/2029 break JavaScript string literals in older engines.
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn toc(out: &mut String, entries: &[TocEntry]) {
    out.push('[');
    for (i, e) in entries.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"title\":");
        string(out, &e.title);
        out.push_str(",\"href\":");
        string(out, &e.href);
        out.push_str(",\"children\":");
        toc(out, &e.children);
        out.push('}');
    }
    out.push(']');
}

pub fn metadata(m: &Metadata) -> String {
    let mut out = String::with_capacity(256 + m.spine.len() * 64);
    out.push_str("{\"title\":");
    string(&mut out, &m.title);
    out.push_str(",\"authors\":[");
    for (i, a) in m.authors.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        string(&mut out, a);
    }
    out.push_str("],\"language\":");
    string(&mut out, &m.language);
    out.push_str(",\"identifier\":");
    string(&mut out, &m.identifier);
    let _ = write!(out, ",\"rtl\":{},\"fixedLayout\":{},\"cover\":", m.rtl, m.fixed_layout);
    match &m.cover {
        Some(c) => string(&mut out, c),
        None => out.push_str("null"),
    }
    out.push_str(",\"spine\":[");
    for (i, s) in m.spine.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"href\":");
        string(&mut out, &s.href);
        let _ = write!(out, ",\"linear\":{},\"size\":{}}}", s.linear, s.size);
    }
    out.push_str("],\"toc\":");
    toc(&mut out, &m.toc);
    out.push('}');
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn escapes() {
        let mut s = String::new();
        super::string(&mut s, "a\"b\\c\n\u{1}\u{2028}");
        // Written out: quote, a, backslash-quote, b, two backslashes, c, \n, \u0001, \u2028, quote.
        let want: String = ['"', 'a', '\\', '"', 'b', '\\', '\\', 'c', '\\', 'n'].iter().collect::<String>()
            + "\\u0001"
            + "\\u2028"
            + "\"";
        assert_eq!(s, want);
    }
}
