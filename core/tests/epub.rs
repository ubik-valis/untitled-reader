//! Opening books and serving their files.

mod common;
use common::*;
use reader_core::{Book, Error};

const ORIGIN: &str = "https://book.local";

#[test]
fn opens_a_book_and_reads_its_package() {
    let book = Book::open_bytes(novel("The Keeper", 3, 3000), ORIGIN).unwrap();
    let m = &book.meta;
    assert_eq!(m.title, "The Keeper");
    assert_eq!(m.authors, vec!["Test Author"]);
    assert_eq!(m.language, "en");
    assert_eq!(m.spine.len(), 3);
    assert_eq!(m.spine[0].href, "OEBPS/text/ch001.xhtml");
    assert!(m.spine.iter().all(|s| s.linear && s.size > 0));
    assert_eq!(m.toc.len(), 3);
    assert_eq!(m.toc[1].title, "Chapter 2");
    assert_eq!(m.toc[1].href, "OEBPS/text/ch002.xhtml#c2");
}

#[test]
fn serves_prepared_chapters_and_the_reader_files() {
    let book = Book::open_bytes(novel("x", 2, 500), ORIGIN).unwrap();
    let (html, mime) = book.resource("/OEBPS/text/ch001.xhtml?x=1#c1").unwrap();
    assert_eq!(mime, "application/xhtml+xml");
    let html = String::from_utf8(html).unwrap();
    assert!(html.contains("/__reader/reader.js"));
    assert!(html.contains("Content-Security-Policy"));
    assert!(html.contains("<h1 id=\"c1\">Chapter 1</h1>"));
    // The page must stay well-formed XML, or the web view shows an error instead of the text.
    roxmltree::Document::parse_with_options(
        &html,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .expect("prepared chapter is not well-formed");

    let (js, mime) = book.resource("__reader/reader.js").unwrap();
    assert!(mime.starts_with("text/javascript"));
    assert!(String::from_utf8(js).unwrap().contains("window.reader"));
    book.set_settings(reader_core::Settings::parse("theme=night;font_size=22"));
    let (css, _) = book.resource("__reader/settings.css").unwrap();
    let css = String::from_utf8(css).unwrap();
    assert!(css.contains("--r-font-size:22px") && css.contains("--r-bg:#000000"));
}

#[test]
fn chapters_link_the_current_settings_version() {
    // Web views cache the settings style sheet; a new version in the link after every change
    // makes them fetch the new one. The page script counts the same way (reader.restyle()).
    let book = Book::open_bytes(novel("x", 1, 100), ORIGIN).unwrap();
    let chapter = |b: &Book| String::from_utf8(b.resource("OEBPS/text/ch001.xhtml").unwrap().0).unwrap();
    assert!(chapter(&book).contains("/__reader/settings.css?v=0"));
    book.set_settings(reader_core::Settings::parse("theme=sepia"));
    book.set_settings(reader_core::Settings::parse("theme=night"));
    assert!(chapter(&book).contains("/__reader/settings.css?v=2"));
    let (css, _) = book.resource("/__reader/settings.css?v=2").unwrap();
    assert!(String::from_utf8(css).unwrap().contains("--r-bg:#000000"));
}

#[test]
fn serves_only_files_the_package_lists() {
    let book = Book::open_bytes(novel("x", 1, 100), ORIGIN).unwrap();
    assert!(matches!(book.resource("META-INF/container.xml"), Err(Error::NotFound(_))));
    assert!(matches!(book.resource("../../etc/passwd"), Err(Error::NotFound(_))));
    assert!(matches!(book.resource("__reader/other.js"), Err(Error::NotFound(_))));
}

#[test]
fn refuses_protected_books() {
    let drm = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("META-INF/rights.xml", "<rights/>")
        .build();
    assert!(matches!(Book::open_bytes(drm, ORIGIN), Err(Error::Protected)));

    let encrypted = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file(
            "META-INF/encryption.xml",
            r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/></enc:EncryptedData></encryption>"#,
        )
        .build();
    assert!(matches!(Book::open_bytes(encrypted, ORIGIN), Err(Error::Protected)));
}

#[test]
fn rejects_broken_files_without_panicking() {
    assert!(matches!(Book::open_bytes(b"not a zip".to_vec(), ORIGIN), Err(Error::Invalid(_))));
    let no_container = Epub::new().file("x.txt", "hi").build();
    assert!(matches!(Book::open_bytes(no_container, ORIGIN), Err(Error::Invalid(_))));
    let bad_opf = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("OEBPS/content.opf", "<package><unclosed>")
        .build();
    assert!(matches!(Book::open_bytes(bad_opf, ORIGIN), Err(Error::Invalid(_))));
    // An entity expansion bomb in the package is refused, not expanded.
    let mut entities = String::from("<!ENTITY e0 \"lol\">");
    for i in 1..10 {
        entities.push_str(&format!("<!ENTITY e{i} \"{}\">", format!("&e{};", i - 1).repeat(10)));
    }
    let bomb = format!(
        "<?xml version=\"1.0\"?><!DOCTYPE package [{entities}]><package xmlns=\"http://www.idpf.org/2007/opf\">&e9;</package>"
    );
    let bombed = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("OEBPS/content.opf", bomb)
        .build();
    assert!(Book::open_bytes(bombed, ORIGIN).is_err());
}

#[test]
fn reads_epub2_contents() {
    let opf = r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="2.0">
 <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Old</dc:title></metadata>
 <manifest>
  <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
  <item id="a" href="a.html" media-type="application/xhtml+xml"/>
 </manifest>
 <spine toc="ncx" page-progression-direction="rtl"><itemref idref="a"/></spine>
</package>"#;
    let ncx = r#"<?xml version="1.0"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap>
 <navPoint id="p1"><navLabel><text>First</text></navLabel><content src="a.html#s1"/>
  <navPoint id="p2"><navLabel><text>Inner</text></navLabel><content src="a.html#s2"/></navPoint>
 </navPoint></navMap></ncx>"#;
    let epub = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("OEBPS/content.opf", opf)
        .file("OEBPS/toc.ncx", ncx)
        .file("OEBPS/a.html", "<html><body><p>x</p></body></html>")
        .build();
    let book = Book::open_bytes(epub, ORIGIN).unwrap();
    assert!(book.meta.rtl);
    assert_eq!(book.meta.toc[0].title, "First");
    assert_eq!(book.meta.toc[0].children[0].href, "OEBPS/a.html#s2");
}

#[test]
fn progression_through_the_whole_book() {
    let book = Book::open_bytes(novel("x", 4, 4000), ORIGIN).unwrap();
    assert_eq!(book.total_progression(0, 0.0), 0.0);
    let mid = book.total_progression(2, 0.0);
    assert!((mid - 0.5).abs() < 0.05, "{mid}");
    assert!((book.total_progression(3, 1.0) - 1.0).abs() < 1e-9);
}

#[test]
fn status_line_names_the_chapter() {
    let book = Book::open_bytes(novel("x", 4, 4000), ORIGIN).unwrap();
    assert_eq!(book.chapter_title(1), "Chapter 2");
    assert_eq!(book.chapter_title(99), "Chapter 4");
    let s = book.status_json(2, 3, 12, 0.0);
    // (Another test in this file may have taught a speed: either form is right here.)
    assert!(s.starts_with("{\"chapter\":\"Chapter 3\",\"status\":\"") && s.contains("left in chapter · 50%"), "{s}");
}

#[test]
fn reads_the_series_and_its_number() {
    let book = |metadata: &str| {
        let opf = format!(
            r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
 <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf"><dc:title>Mort</dc:title>{metadata}</metadata>
 <manifest><item id="a" href="a.html" media-type="application/xhtml+xml"/></manifest>
 <spine><itemref idref="a"/></spine>
</package>"#
        );
        let epub = Epub::new()
            .file("META-INF/container.xml", CONTAINER)
            .file("OEBPS/content.opf", opf.as_bytes())
            .file("OEBPS/a.html", "<html><body><p>x</p></body></html>")
            .build();
        let b = Book::open_bytes(epub, ORIGIN).unwrap();
        (b.meta.series.clone(), b.meta.series_index)
    };
    // EPUB 3: a collection of type series, with its place.
    assert_eq!(
        book(r##"<meta property="belongs-to-collection" id="c1">Discworld</meta>
                 <meta refines="#c1" property="collection-type">series</meta>
                 <meta refines="#c1" property="group-position">4</meta>"##),
        ("Discworld".to_string(), Some(4.0))
    );
    // A set (an anthology) is not a series; Calibre's field is used then.
    assert_eq!(
        book(r##"<meta property="belongs-to-collection" id="s">Box Set</meta>
                 <meta refines="#s" property="collection-type">set</meta>
                 <meta name="calibre:series" content=" The Expanse "/>
                 <meta name="calibre:series_index" content="2.5"/>"##),
        ("The Expanse".to_string(), Some(2.5))
    );
    // A collection with no type counts; one marked series wins over it.
    assert_eq!(
        book(r##"<meta property="belongs-to-collection" id="x">Loose</meta>
                 <meta property="belongs-to-collection" id="y">Proper</meta>
                 <meta refines="#y" property="collection-type">series</meta>"##),
        ("Proper".to_string(), None)
    );
    // Nothing, or a number that isn't one.
    assert_eq!(book(""), (String::new(), None));
    assert_eq!(book(r#"<meta name="calibre:series" content="Odd"/><meta name="calibre:series_index" content="NaN-ish"/>"#), ("Odd".to_string(), None));
}
