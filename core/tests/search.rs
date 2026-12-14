//! Search in the book (core/src/search.rs, Book::search_json) on whole EPUB files: what the page
//! script gets back, the limits, and where each result points.
mod common;
use common::*;
use reader_core::json::{self, Value};
use reader_core::search::{chapter_text, MAX_HITS};
use reader_core::Book;
use std::time::Instant;

const ORIGIN: &str = "readerbook://book";

fn hits(answer: &str) -> (Vec<Value>, bool) {
    let v = json::parse(answer).expect("the answer is JSON");
    let more = matches!(v.get("more"), Some(Value::Bool(true)));
    match v.get("hits") {
        Some(Value::Arr(a)) => (a.clone(), more),
        _ => panic!("no hits list in {answer}"),
    }
}

fn num(v: &Value, key: &str) -> usize {
    v.num(key).unwrap_or_else(|| panic!("{key} missing")) as usize
}

/// A book of two chapters with the given bodies (and a contents page naming them).
fn book_of(one: &str, two: &str) -> Book {
    let page = |title: &str, body: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{title}</title>\
             <style>p {{ color: red }} .secret::after {{ content: 'stylesecret' }}</style></head><body>{body}</body></html>"
        )
    };
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="id">urn:uuid:00000000-0000-4000-8000-0000000005e4</dc:identifier>
    <dc:title>Search test</dc:title><dc:language>en</dc:language>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>
    <item id="b" href="b.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="a"/><itemref idref="b"/></spine>
</package>"#;
    let nav = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head>
<body><nav epub:type="toc"><ol><li><a href="a.xhtml">The Beginning</a></li><li><a href="b.xhtml">The End</a></li></ol></nav></body></html>"#;
    let bytes = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("OEBPS/content.opf", opf)
        .file("OEBPS/nav.xhtml", nav)
        .file("OEBPS/a.xhtml", page("A", one))
        .file("OEBPS/b.xhtml", page("B", two))
        .build();
    Book::open_bytes(bytes, ORIGIN).unwrap()
}

#[test]
fn results_come_in_reading_order_with_their_chapter_names() {
    let book = book_of("<p>A lamp in the window.</p><p>Another LAMP.</p>", "<p>The last lamp went out.</p>");
    let (list, more) = hits(&book.search_json("lamp"));
    assert!(!more);
    assert_eq!(list.len(), 3);
    let places: Vec<(usize, usize)> = list.iter().map(|h| (num(h, "spine"), num(h, "start"))).collect();
    let mut sorted = places.clone();
    sorted.sort();
    assert_eq!(places, sorted, "in book order");
    assert_eq!(list[0].str("chapter"), Some("The Beginning"));
    assert_eq!(list[2].str("chapter"), Some("The End"));
    assert_eq!(list[1].str("quote"), Some("LAMP"));
    for h in &list {
        let p = h.num("progression").unwrap();
        assert!((0.0..=1.0).contains(&p), "progression {p}");
    }
}

#[test]
fn every_result_points_at_its_words_in_the_text_the_page_counts() {
    let raw = novel("Pointing", 4, 6000);
    let book = Book::open_bytes(raw, ORIGIN).unwrap();
    let (list, _) = hits(&book.search_json("Harbour  evening"));
    assert!(!list.is_empty());
    for h in &list {
        let spine = num(h, "spine");
        let href = &book.meta.spine[spine].href;
        let (html, _) = book.resource(href).unwrap();
        let text = chapter_text(&String::from_utf8_lossy(&html));
        let units: Vec<u16> = text.encode_utf16().collect();
        let found = String::from_utf16_lossy(&units[num(h, "start")..num(h, "end")]);
        assert_eq!(found.to_lowercase().split_whitespace().collect::<Vec<_>>(), ["harbour", "evening"], "at {spine}");
        assert_eq!(h.str("quote"), Some(found.as_str()));
        // The snippet reads as the text does around the match.
        let snippet = format!("{}{}{}", h.str("before").unwrap(), found, h.str("after").unwrap());
        assert!(text.contains(snippet.trim()), "snippet {snippet:?}");
    }
}

#[test]
fn markup_entities_scripts_and_styles_are_handled_like_the_page() {
    let book = book_of(
        "<p>A re<i>mark</i>able day, Tom &amp; Jerry&#8217;s friend.</p><script>var hidden = 'scriptsecret';</script>\
         <!-- commentsecret --><p class=\"secret\">soft\u{ad}ware and zero\u{200b}width</p>",
        "<p>Nothing here.</p>",
    );
    assert_eq!(hits(&book.search_json("remarkable")).0.len(), 1, "a word split by inline tags");
    assert_eq!(hits(&book.search_json("tom & jerry's")).0.len(), 1, "entities and curly quotes");
    assert_eq!(hits(&book.search_json("software")).0.len(), 1, "soft hyphen ignored");
    assert_eq!(hits(&book.search_json("zerowidth")).0.len(), 1, "zero-width space ignored");
    for hidden in ["scriptsecret", "commentsecret", "stylesecret", "color: red"] {
        assert!(hits(&book.search_json(hidden)).0.is_empty(), "{hidden} is not text on the page");
    }
}

#[test]
fn too_many_results_stop_at_the_limit_and_say_so() {
    let book = Book::open_bytes(novel("Many", 5, 40_000), ORIGIN).unwrap();
    let (list, more) = hits(&book.search_json("the"));
    assert_eq!(list.len(), MAX_HITS);
    assert!(more);
    // Exactly at the limit is not "more".
    let few = book_of(&"<p>x</p>".repeat(MAX_HITS), "<p>y</p>");
    let (list, more) = hits(&few.search_json("x"));
    assert_eq!((list.len(), more), (MAX_HITS, false));
}

#[test]
fn empty_short_and_odd_questions_are_safe() {
    let book = book_of("<p>Some text, with \"quotes\" and \\ backslash.</p>", "<p>More.</p>");
    for q in ["", "   ", "\n\t", "\u{ad}\u{200b}"] {
        assert!(hits(&book.search_json(q)).0.is_empty(), "{q:?}");
    }
    assert_eq!(hits(&book.search_json("\"quotes\"")).0.len(), 1);
    assert_eq!(hits(&book.search_json("\\ backslash")).0.len(), 1);
    // A very long question is cut to 200 characters, and the answer says what was searched.
    let long = "a".repeat(5000);
    let v = json::parse(&book.search_json(&long)).unwrap();
    assert_eq!(v.str("query").map(|q| q.chars().count()), Some(200));
    // Characters outside the BMP, and text that isn't there.
    assert!(hits(&book.search_json("😀 nowhere")).0.is_empty());
}

#[test]
fn a_whole_novel_is_searched_quickly() {
    // About 300,000 words, the size the must-have list measures (results in under 500 ms on a
    // phone; this machine and CI are faster, so the budget is tighter in release builds).
    let book = Book::open_bytes(novel("Long", 40, 300_000), ORIGIN).unwrap();
    let t = Instant::now();
    let (list, _) = hits(&book.search_json("remembered the"));
    let took = t.elapsed();
    assert!(!list.is_empty());
    let budget = if cfg!(debug_assertions) { 20_000 } else { 500 };
    println!("search 300k words: {:.1} ms", took.as_secs_f64() * 1000.0);
    assert!(took.as_millis() < budget, "took {took:?}");
}

#[test]
fn each_chapter_names_its_book_by_a_hash_that_is_stable_and_private() {
    let meta = |book: &Book, i: usize| {
        let (html, _) = book.resource(&book.meta.spine[i].href).unwrap();
        let html = String::from_utf8(html).unwrap();
        let marker = "name=\"reader-book\" content=\"";
        let at = html.find(marker).expect("reader-book meta") + marker.len();
        html[at..at + 16].to_string()
    };
    let a = Book::open_bytes(novel("Alpha", 3, 600), ORIGIN).unwrap();
    let a_again = Book::open_bytes(novel("Alpha", 3, 600), ORIGIN).unwrap();
    let b = Book::open_bytes(novel("Beta", 3, 600), ORIGIN).unwrap();
    let key = meta(&a, 0);
    assert!(key.bytes().all(|c| c.is_ascii_hexdigit()), "{key}");
    assert_eq!(meta(&a, 2), key, "the same for every chapter");
    assert_eq!(meta(&a_again, 1), key, "the same each time the book opens");
    assert_ne!(meta(&b, 0), key, "another book, another key");
    let (html, _) = a.resource(&a.meta.spine[0].href).unwrap();
    assert!(!String::from_utf8(html).unwrap().contains("content=\"Alpha\""), "never the title itself");
}
