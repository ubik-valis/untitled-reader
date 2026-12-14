//! Search in a book: every chapter's text, matched without regard to case, runs of white space
//! or the kind of quote mark or dash, so "dont" never matches but "don't" finds "Don’t". Each
//! hit carries its chapter, its place in the chapter's text (in UTF-16 units, as the page
//! script counts), and the words around it; the page script finds the exact spot again from
//! those words, so small differences in how the text is counted don't matter.

/// One place the words were found.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub spine: usize,
    /// Start and end in the chapter's text, in UTF-16 units.
    pub start: usize,
    pub end: usize,
    /// How far into the chapter, 0 to 1 (a fallback for the page).
    pub progression: f64,
    pub before: String,
    pub quote: String,
    pub after: String,
}

/// At most this many hits are kept; the answer says when there were more.
pub const MAX_HITS: usize = 500;
const CONTEXT: usize = 48;

/// The text of a chapter's body as a web view's `body.textContent` gives it: tags dropped,
/// entities decoded, comments and scripts left out.
pub fn chapter_text(html: &str) -> String {
    chapter_text_and_breaks(html).0
}

/// Elements that start a new line on the page: where snippets put a space, though the page's
/// text (and so every place counted) has none.
const BLOCKS: [&str; 22] = [
    "p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "br", "tr", "td", "th", "blockquote", "section", "aside", "dt", "dd", "pre", "hr", "figcaption", "header",
];

/// The chapter's text and the places (byte offsets in it) where a block ends or starts.
pub fn chapter_text_and_breaks(html: &str) -> (String, Vec<usize>) {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<body").and_then(|i| html[i..].find('>').map(|j| i + j + 1)).unwrap_or(0);
    let end = lower.rfind("</body").filter(|&e| e >= start).unwrap_or(html.len());
    let src = &html[start..end];
    let lsrc = &lower[start..end];
    let mut out = String::with_capacity(src.len() / 2);
    let mut breaks: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->").map(|e| e + 3).unwrap_or(rest.len());
        } else if let Some(body) = rest.strip_prefix("<![CDATA[") {
            let e = body.find("]]>").unwrap_or(body.len());
            out.push_str(&body[..e]);
            i += 9 + (e + 3).min(body.len());
        } else if rest.starts_with('<') {
            let lrest = &lsrc[i..];
            // Scripts and styles show no text.
            let skip = ["script", "style"].iter().find(|t| {
                lrest[1..].starts_with(*t) && lrest[1 + t.len()..].starts_with(|c: char| c == '>' || c == ' ' || c == '/' || c.is_ascii_whitespace())
            });
            let close = tag_end(rest);
            if let Some(t) = skip
                && !rest[..close].ends_with("/>")
            {
                let endtag = format!("</{t}");
                i += lrest.find(&endtag).map(|e| e + lrest[e..].find('>').map(|g| g + 1).unwrap_or(0)).unwrap_or(rest.len());
            } else {
                let name: String = lrest[1..close.max(1)].trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                if BLOCKS.contains(&name.as_str()) && breaks.last() != Some(&out.len()) {
                    breaks.push(out.len());
                }
                i += close;
            }
        } else if rest.starts_with('&') {
            let semi = rest[..rest.len().min(12)].find(';');
            match semi.and_then(|s| entity(&rest[1..s]).map(|c| (s, c))) {
                Some((s, c)) => {
                    out.push(c);
                    i += s + 1;
                }
                None => {
                    out.push('&');
                    i += 1;
                }
            }
        } else {
            let next = rest.find(['<', '&']).unwrap_or(rest.len());
            out.push_str(&rest[..next]);
            i += next;
        }
    }
    (out, breaks)
}

/// Where a tag that starts `s` ends (just after its `>`): a `>` inside a quoted attribute value
/// (`alt="a > b"`, allowed in XHTML) doesn't end it.
fn tag_end(s: &str) -> usize {
    let mut quote: Option<u8> = None;
    for (i, b) in s.bytes().enumerate() {
        match (quote, b) {
            (Some(q), _) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return i + 1,
            _ => {}
        }
    }
    s.len()
}

fn entity(name: &str) -> Option<char> {
    if let Some(num) = name.strip_prefix('#') {
        let n = match num.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok()?,
            None => num.parse().ok()?,
        };
        // As browsers do: NUL, surrogates and numbers past Unicode show as U+FFFD.
        return Some(char::from_u32(n).filter(|&c| c != '\0').unwrap_or('\u{fffd}'));
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "shy" => '\u{ad}',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "copy" => '©',
        _ => return None,
    })
}

/// A character as search compares it, or None for one it ignores (soft hyphens).
fn fold(c: char) -> Option<char> {
    Some(match c {
        '\u{ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' => return None,
        '’' | '‘' | '‚' | '′' | '`' | '´' => '\'',
        '“' | '”' | '„' | '«' | '»' | '″' => '"',
        '–' | '—' | '‐' | '‑' | '−' => '-',
        c if c.is_whitespace() => ' ',
        c => {
            let mut l = c.to_lowercase();
            match (l.next(), l.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        }
    })
}

/// The folded text: one entry per kept character, with where it starts and ends in UTF-16
/// units of the original; white space runs become one space.
fn folded(text: &str) -> Vec<(char, usize, usize)> {
    let mut out: Vec<(char, usize, usize)> = Vec::with_capacity(text.len());
    let mut at = 0;
    for c in text.chars() {
        let len = c.len_utf16();
        if let Some(f) = fold(c) {
            if f == ' ' && out.last().is_some_and(|l| l.0 == ' ') {
                out.last_mut().unwrap().2 = at + len;
            } else {
                out.push((f, at, at + len));
            }
        }
        at += len;
    }
    out
}

fn query_chars(query: &str) -> Vec<char> {
    let mut q: Vec<char> = Vec::new();
    for f in query.chars().filter_map(fold) {
        if !(f == ' ' && q.last().is_none_or(|&l| l == ' ')) {
            q.push(f);
        }
    }
    while q.last() == Some(&' ') {
        q.pop();
    }
    q
}

/// The words around a place, on one line, with a space where a block ends.
fn snippet(units: &[u16], breaks: &[usize], from: usize, to: usize) -> String {
    let (from, to) = (from.min(units.len()), to.min(units.len()));
    let mut s = String::new();
    let mut at = from;
    for &b in breaks.iter().filter(|&&b| b > from && b < to) {
        s.push_str(&String::from_utf16_lossy(&units[at..b]));
        s.push(' ');
        at = b;
    }
    s.push_str(&String::from_utf16_lossy(&units[at..to]));
    // Runs of white space become one space; a space next to the match stays, so the page can
    // join before + quote + after as they are ("keep" + "er" stays "keeper").
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        if !(c == ' ' && out.ends_with(' ')) {
            out.push(c);
        }
    }
    out
}

/// Every place `query` is in `text` (one chapter), up to `room` hits.
pub fn find(text: &str, query: &str, spine: usize, room: usize) -> Vec<Hit> {
    find_with_breaks(text, &[], query, spine, room)
}

/// [`find`], with the block breaks of [`chapter_text_and_breaks`] (byte offsets) for snippets.
pub fn find_with_breaks(text: &str, byte_breaks: &[usize], query: &str, spine: usize, room: usize) -> Vec<Hit> {
    let breaks: Vec<usize> = byte_breaks.iter().filter(|&&b| text.is_char_boundary(b)).map(|&b| text[..b].encode_utf16().count()).collect();
    let q = query_chars(query);
    if q.is_empty() || room == 0 {
        return Vec::new();
    }
    let f = folded(text);
    let units: Vec<u16> = text.encode_utf16().collect();
    let total = units.len().max(1);
    let mut hits = Vec::new();
    let mut i = 0;
    while i + q.len() <= f.len() {
        if f[i..i + q.len()].iter().zip(&q).all(|(a, b)| a.0 == *b) {
            let (start, end) = (f[i].1, f[i + q.len() - 1].2);
            let before_from = start.saturating_sub(CONTEXT);
            hits.push(Hit {
                spine,
                start,
                end,
                progression: start as f64 / total as f64,
                // Context keeps whole words: cut at the first space after the cut point.
                before: {
                    let s = snippet(&units, &breaks, before_from, start);
                    let s = if before_from > 0 { s.split_once(' ').map(|x| x.1.to_string()).unwrap_or(s) } else { s };
                    let mut s = s.trim_start().to_string();
                    // A paragraph ends right before the match: it still reads as two words.
                    if breaks.contains(&start) && !s.is_empty() && !s.ends_with(' ') {
                        s.push(' ');
                    }
                    s
                },
                quote: String::from_utf16_lossy(&units[start..end]),
                after: {
                    let to = (end + CONTEXT).min(units.len());
                    let s = snippet(&units, &breaks, end, to);
                    let s = if to < units.len() { s.rsplit_once(' ').map(|x| x.0.to_string()).unwrap_or(s) } else { s };
                    let s = s.trim_end().to_string();
                    if breaks.contains(&end) && !s.is_empty() && !s.starts_with(' ') { format!(" {s}") } else { s }
                },
            });
            if hits.len() >= room {
                break;
            }
            i += q.len();
        } else {
            i += 1;
        }
    }
    hits
}

/// The answer for the page script, as JSON:
/// `{"query":…,"hits":[{"spine","chapter","start","end","progression","before","quote","after"}],"more":bool}`.
pub fn json(query: &str, hits: &[Hit], more: bool, title: impl Fn(usize) -> String) -> String {
    let mut out = String::from("{\"query\":");
    crate::json::string(&mut out, query);
    out.push_str(",\"hits\":[");
    for (n, h) in hits.iter().enumerate() {
        if n > 0 {
            out.push(',');
        }
        out.push_str(&format!("{{\"spine\":{},\"start\":{},\"end\":{},\"progression\":{:.6},\"chapter\":", h.spine, h.start, h.end, h.progression));
        crate::json::string(&mut out, &title(h.spine));
        out.push_str(",\"before\":");
        crate::json::string(&mut out, &h.before);
        out.push_str(",\"quote\":");
        crate::json::string(&mut out, &h.quote);
        out.push_str(",\"after\":");
        crate::json::string(&mut out, &h.after);
        out.push('}');
    }
    out.push_str(&format!("],\"more\":{more}}}"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_text_is_what_the_page_shows() {
        let html = "<html><head><title>T</title><style>p{}</style></head><body class=\"x\">\
                    <h1>One</h1><!-- note --><p>Tom &amp; Jerry&#8217;s <b>day</b></p>\
                    <script>var x = '<p>';</script><p>end&nbsp;here</p></body></html>";
        assert_eq!(chapter_text(html), "OneTom & Jerry’s dayend\u{a0}here");
    }

    #[test]
    fn snippets_put_a_space_between_paragraphs_but_places_stay_the_page_s() {
        let (text, breaks) = chapter_text_and_breaks("<body><p>It ended.</p><p>Then a new start.</p></body>");
        assert_eq!(text, "It ended.Then a new start.");
        let h = &find_with_breaks(&text, &breaks, "new", 0, 5)[0];
        assert_eq!(h.before, "It ended. Then a ");
        let units: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(String::from_utf16_lossy(&units[h.start..h.end]), "new");
    }

    #[test]
    fn matches_ignore_case_quotes_dashes_and_spacing() {
        let text = "He said: “Don’t go.”\n   It was   late—very LATE.";
        let hits = find(text, "don't GO", 0, 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].quote, "Don’t go");
        let hits = find(text, "was late-very late", 0, 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].quote, "was   late—very LATE");
        assert_eq!(find(text, "late", 0, 10).len(), 2);
        assert_eq!(find(text, "dont", 0, 10).len(), 0);
        assert!(find(text, "   ", 0, 10).is_empty());
    }

    #[test]
    fn places_are_in_utf16_units_like_the_page_script() {
        let text = "😀 é then target";
        let h = &find(text, "target", 0, 10)[0];
        let units: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(String::from_utf16_lossy(&units[h.start..h.end]), "target");
        assert_eq!(h.before, "😀 é then ");
    }

    #[test]
    fn context_keeps_whole_words_and_room_is_respected() {
        let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau";
        let h = &find(text, "omicron", 0, 10)[0];
        assert!(!h.before.starts_with(' ') && h.before.ends_with(' ') && h.after.starts_with(' '));
        assert!(text.contains(&format!("{}omicron{}", h.before, h.after)));
        let inside = &find("the keeper said", "keep", 0, 1)[0];
        assert_eq!((inside.before.as_str(), inside.after.as_str()), ("the ", "er said"));
        assert_eq!(find("a a a a", "a", 0, 2).len(), 2);
    }

    #[test]
    fn odd_markup_reads_as_the_page_shows_it() {
        // An attribute holding ">" is still part of the tag.
        assert_eq!(chapter_text("<body><p title=\"a > b\" data-x='c>d'>text</p></body>"), "text");
        // Escaped markup is text; unknown or broken entities stay as written.
        assert_eq!(chapter_text("<body><p>&lt;p&gt; &bogus; &amp &#0; &#x110000;</p></body>"), "<p> &bogus; &amp \u{fffd} \u{fffd}");
        assert_eq!(chapter_text("<body><p>&#x41;&#66;&quot;&apos;</p></body>"), "AB\"'");
        // CDATA is text; upper-case and self-closing tags are tags.
        assert_eq!(chapter_text("<body><P>a<![CDATA[ <b>raw</b> ]]>b<BR/>c</P></body>"), "a <b>raw</b> bc");
        // Text outside the body (the title) isn't on the page.
        assert_eq!(chapter_text("<html><head><title>Title</title></head><body>Body</body></html>"), "Body");
        // A chapter with no body tag at all still gives its text, and nothing breaks on junk.
        for junk in ["", "<", "<<<>>>", "<body", "<!--", "<![CDATA[", "&", "&#", "<script>", "<p title=\"never closed"] {
            let _ = chapter_text(junk);
            let _ = chapter_text_and_breaks(junk);
        }
    }

    #[test]
    fn blocks_and_line_breaks_separate_snippet_words() {
        let (text, breaks) = chapter_text_and_breaks("<body><ul><li>one</li><li>two</li></ul>three<br/>four</body>");
        assert_eq!(text, "onetwothreefour");
        let h = &find_with_breaks(&text, &breaks, "three", 0, 5)[0];
        assert_eq!((h.before.as_str(), h.after.as_str()), ("one two ", " four"));
    }

    #[test]
    fn overlapping_and_repeated_matches() {
        // Like the browser's find: matches don't overlap.
        assert_eq!(find("aaaa", "aa", 0, 10).len(), 2);
        assert_eq!(find("abcabc", "abc", 0, 10).iter().map(|h| h.start).collect::<Vec<_>>(), [0, 3]);
        // The fold of one character into several never shifts the places.
        let text = "ﬁne ﬁne";
        for h in find(text, "fine", 0, 10) {
            let u: Vec<u16> = text.encode_utf16().collect();
            assert!(String::from_utf16_lossy(&u[h.start..h.end]).contains('ﬁ') || h.quote == "fine");
        }
        // Room 0 finds nothing.
        assert!(find("abc", "a", 0, 0).is_empty());
    }

    #[test]
    fn answer_is_json_the_page_reads() {
        let hits = find("say \"hi\"", "hi", 3, 10);
        let j = json("hi", &hits, false, |s| format!("Ch {s}"));
        assert!(j.starts_with("{\"query\":\"hi\",\"hits\":[{\"spine\":3,\"start\":5,\"end\":7,"));
        assert!(j.contains("\"chapter\":\"Ch 3\"") && j.contains("\"before\":\"say \\\"\"") && j.ends_with("],\"more\":false}"));
    }
}
