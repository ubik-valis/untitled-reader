//! The book's metadata as JSON for the platform apps. Written by hand: it's small, and it saves
//! a dependency.
//!
//! ```json
//! {"title":"…","authors":["…"],"language":"en","identifier":"…","series":"…","seriesIndex":3|null,
//!  "rtl":false,"fixedLayout":false,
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
    out.push_str(",\"authorSort\":");
    string(&mut out, &m.authors.first().map(|a| crate::series::author_sort(a)).unwrap_or_default());
    out.push_str(",\"series\":");
    string(&mut out, &m.series);
    match m.series_index {
        Some(i) if i.is_finite() => {
            let _ = write!(out, ",\"seriesIndex\":{i}");
        }
        _ => out.push_str(",\"seriesIndex\":null"),
    }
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

/// A parsed JSON value. Only for small messages from the reader script; see [`parse`].
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    /// The member `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            Value::Num(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }
}

/// Parses JSON. `None` for anything malformed, nested deeper than 16 levels or over 1 MB.
pub fn parse(text: &str) -> Option<Value> {
    if text.len() > 1 << 20 {
        return None;
    }
    let mut p = Parser { s: text.as_bytes(), i: 0 };
    let v = p.value(0)?;
    p.space();
    (p.i == p.s.len()).then_some(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, word: &[u8]) -> bool {
        if self.s[self.i..].starts_with(word) {
            self.i += word.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: u32) -> Option<Value> {
        if depth > 16 {
            return None;
        }
        self.space();
        match *self.s.get(self.i)? {
            b'{' => {
                self.i += 1;
                let mut members = Vec::new();
                self.space();
                if self.eat(b"}") {
                    return Some(Value::Obj(members));
                }
                loop {
                    self.space();
                    let key = self.string()?;
                    self.space();
                    if !self.eat(b":") {
                        return None;
                    }
                    let v = self.value(depth + 1)?;
                    members.push((key, v));
                    self.space();
                    if self.eat(b",") {
                        continue;
                    }
                    return self.eat(b"}").then_some(Value::Obj(members));
                }
            }
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                self.space();
                if self.eat(b"]") {
                    return Some(Value::Arr(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.space();
                    if self.eat(b",") {
                        continue;
                    }
                    return self.eat(b"]").then_some(Value::Arr(items));
                }
            }
            b'"' => self.string().map(Value::Str),
            b't' => self.eat(b"true").then_some(Value::Bool(true)),
            b'f' => self.eat(b"false").then_some(Value::Bool(false)),
            b'n' => self.eat(b"null").then_some(Value::Null),
            _ => {
                let start = self.i;
                while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok().map(Value::Num)
            }
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }

    fn string(&mut self) -> Option<String> {
        if !self.eat(b"\"") {
            return None;
        }
        let mut out = Vec::new();
        loop {
            let c = *self.s.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.s.get(self.i)?;
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hi = self.hex4()?;
                            let code = if (0xd800..0xdc00).contains(&hi) {
                                if !self.eat(b"\\u") {
                                    return None;
                                }
                                let lo = self.hex4()?;
                                if !(0xdc00..0xe000).contains(&lo) {
                                    return None;
                                }
                                0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00)
                            } else {
                                hi
                            };
                            char::from_u32(code)?
                        }
                        _ => return None,
                    };
                    let mut buf = [0; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                c if c < 0x20 => return None,
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_messages() {
        use super::{Value, parse};
        let v = parse(r#" {"op":"add","start":12,"p":0.5,"q":"Gr\u00fc\u00dfe \"x\"\n\ud83d\ude00","ok":true,"n":null,"a":[1,[]]} "#).unwrap();
        assert_eq!(v.str("op"), Some("add"));
        assert_eq!(v.num("start"), Some(12.0));
        assert_eq!(v.num("p"), Some(0.5));
        assert_eq!(v.str("q"), Some("Grüße \"x\"\n😀"));
        assert_eq!(v.get("ok"), Some(&Value::Bool(true)));
        assert_eq!(v.get("n"), Some(&Value::Null));
        for bad in ["", "{", "{\"a\":}", "[1,]", "\"\\ud800\"", "{\"a\":1} x", "\"a\u{1}\""] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse(&"[".repeat(40)), None);
        // Round trip with the writer.
        let s = "tab\t \u{2028} \"q\" \\ ü";
        assert_eq!(parse(&super::quote(s)), Some(Value::Str(s.into())));
    }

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
