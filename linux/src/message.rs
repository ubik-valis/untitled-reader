//! Messages from the shared page script (reader-js/reader.js): small flat JSON objects such as
//! {"type":"page","page":3,"pages":42,"progression":0.07}. Read here without a JSON library.

#[derive(Debug, Default, PartialEq)]
pub struct Message {
    pub kind: String,
    pub page: Option<i64>,
    pub pages: Option<i64>,
    pub progression: Option<f64>,
    pub dir: Option<String>,
    pub href: Option<String>,
    /// "goto": the chapter (spine index) to open.
    pub spine: Option<i64>,
    /// "copy": the text for the clipboard.
    pub text: Option<String>,
    /// "panel": the note editor or notes list opened (`true`) or closed.
    pub open: Option<bool>,
    /// "boundary": the page already turned into the neighbouring chapter itself.
    pub swapped: Option<bool>,
    /// "search": the words to look for.
    pub query: Option<String>,
    /// "settings": the text settings from the page's "Aa" panel.
    pub value: Option<String>,
    /// "save": the file's name (`text` holds its contents).
    pub name: Option<String>,
    /// "speak": the book's language and the speed (1 = usual).
    pub lang: Option<String>,
    pub rate: Option<f64>,
}

impl Message {
    pub fn parse(json: &str) -> Option<Message> {
        let mut m = Message::default();
        let mut p = Parser { s: json.as_bytes(), i: 0 };
        p.ws();
        p.eat(b'{')?;
        loop {
            p.ws();
            if p.eat(b'}').is_some() {
                break;
            }
            let key = p.string()?;
            p.ws();
            p.eat(b':')?;
            p.ws();
            match p.peek()? {
                b'"' => {
                    let v = p.string()?;
                    match key.as_str() {
                        "type" => m.kind = v,
                        "dir" => m.dir = Some(v),
                        "href" => m.href = Some(v),
                        "text" => m.text = Some(v),
                        "query" => m.query = Some(v),
                        "value" => m.value = Some(v),
                        "name" => m.name = Some(v),
                        "lang" => m.lang = Some(v),
                        _ => {}
                    }
                }
                _ => {
                    let v = p.number_or_word()?;
                    match key.as_str() {
                        "page" => m.page = v.parse().ok(),
                        "pages" => m.pages = v.parse().ok(),
                        "progression" => m.progression = v.parse().ok(),
                        "spine" => m.spine = v.parse().ok(),
                        "rate" => m.rate = v.parse().ok(),
                        "open" => m.open = v.parse().ok(),
                        "swapped" => m.swapped = v.parse().ok(),
                        _ => {}
                    }
                }
            }
            p.ws();
            if p.eat(b',').is_none() {
                p.ws();
                p.eat(b'}')?;
                break;
            }
        }
        if m.kind.is_empty() { None } else { Some(m) }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        if self.peek() == Some(c) {
            self.i += 1;
            Some(())
        } else {
            None
        }
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.i += 1;
        }
    }

    fn number_or_word(&mut self) -> Option<String> {
        let start = self.i;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'+' | b'.')) {
            self.i += 1;
        }
        (self.i > start).then(|| String::from_utf8_lossy(&self.s[start..self.i]).into_owned())
    }

    fn string(&mut self) -> Option<String> {
        self.eat(b'"')?;
        let mut out: Vec<u16> = Vec::new();
        let mut bytes: Vec<u8> = Vec::new();
        loop {
            let c = self.peek()?;
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = self.peek()?;
                    self.i += 1;
                    let ch = match e {
                        b'n' => Some('\n'),
                        b't' => Some('\t'),
                        b'r' => Some('\r'),
                        b'b' => Some('\u{8}'),
                        b'f' => Some('\u{c}'),
                        b'u' => {
                            let hex = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
                            self.i += 4;
                            flush(&mut bytes, &mut out);
                            out.push(u16::from_str_radix(hex, 16).ok()?);
                            None
                        }
                        other => Some(other as char),
                    };
                    if let Some(ch) = ch {
                        let mut buf = [0u8; 4];
                        bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                }
                _ => bytes.push(c),
            }
        }
        flush(&mut bytes, &mut out);
        Some(String::from_utf16_lossy(&out))
    }
}

fn flush(bytes: &mut Vec<u8>, out: &mut Vec<u16>) {
    if !bytes.is_empty() {
        out.extend(String::from_utf8_lossy(bytes).encode_utf16());
        bytes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_page_message() {
        let m = Message::parse(r#"{"type":"page","page":3,"pages":42,"progression":0.0714,"ms":120}"#).unwrap();
        assert_eq!(m.kind, "page");
        assert_eq!(m.page, Some(3));
        assert_eq!(m.pages, Some(42));
        assert!((m.progression.unwrap() - 0.0714).abs() < 1e-9);
    }

    #[test]
    fn reads_strings_with_escapes() {
        let m = Message::parse(r#"{ "type" : "link", "href" : "Text\/ch 2.xhtml#né😀\"" }"#).unwrap();
        assert_eq!(m.href.as_deref(), Some("Text/ch 2.xhtml#né😀\""));
    }

    #[test]
    fn reads_the_annotation_messages() {
        let m = Message::parse(r#"{"type":"goto","spine":4,"progression":0.5}"#).unwrap();
        assert_eq!((m.kind.as_str(), m.spine), ("goto", Some(4)));
        assert_eq!(m.progression, Some(0.5));
        let m = Message::parse(r#"{"type":"copy","text":"Notes\n\n> quote"}"#).unwrap();
        assert_eq!(m.text.as_deref(), Some("Notes\n\n> quote"));
        assert_eq!(Message::parse(r#"{"type":"panel","open":true}"#).unwrap().open, Some(true));
        assert_eq!(
            Message::parse(r#"{"type":"settings","value":"font_size=20;font=serif"}"#).unwrap().value.as_deref(),
            Some("font_size=20;font=serif")
        );
        assert_eq!(Message::parse(r#"{"type":"search","query":"don\u2019t \"go\""}"#).unwrap().query.as_deref(), Some("don’t \"go\""));
        assert_eq!(Message::parse(r#"{"type":"panel","open":false}"#).unwrap().open, Some(false));
        let m = Message::parse("{\"type\":\"save\",\"name\":\"Book - Notes.csv\",\"mime\":\"text/csv\",\"text\":\"\u{feff}Book,Note\\r\\nA,\\\"b\\\"\\r\\n\"}").unwrap();
        assert_eq!((m.kind.as_str(), m.name.as_deref()), ("save", Some("Book - Notes.csv")));
        let m = Message::parse(r#"{"type":"speak","text":"It was white.","value":"7","lang":"en-GB","rate":1.25}"#).unwrap();
        assert_eq!((m.text.as_deref(), m.value.as_deref(), m.lang.as_deref(), m.rate), (Some("It was white."), Some("7"), Some("en-GB"), Some(1.25)));
        assert_eq!(m.text.as_deref(), Some("\u{feff}Book,Note\r\nA,\"b\"\r\n"));
        let m = Message::parse(r#"{"type":"annotations","op":"add","start":3,"end":9,"progression":0.1,"quote":"a \"b\"","note":""}"#).unwrap();
        assert_eq!(m.kind, "annotations");
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(Message::parse("nope"), None);
        assert_eq!(Message::parse(r#"{"page":1}"#), None);
        assert_eq!(Message::parse(r#"{"type":"page""#), None);
    }
}
