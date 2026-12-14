//! Books are files from anywhere: a hostile or broken one must never run code, reach outside
//! itself, eat all memory or crash the app. Each test names one way a book can try.

mod common;
use common::*;
use reader_core::{Book, Error};
use std::time::Instant;

const ORIGIN: &str = "https://book.local";

/// A one-chapter book around `body`, plus any extra files.
fn book(body: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let chapter = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title></head><body>{body}</body></html>"
    );
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="id">urn:uuid:00000000-0000-4000-8000-0000000000aa</dc:identifier>
    <dc:title>Hostile</dc:title><dc:language>en</dc:language>
  </metadata>
  <manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine><itemref idref="c1"/></spine>
</package>"#;
    let mut e = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("OEBPS/content.opf", opf)
        .file("OEBPS/c1.xhtml", chapter);
    for (p, b) in extra {
        e = e.file(p, b.to_vec());
    }
    e.build()
}

fn served(bytes: Vec<u8>) -> String {
    let b = Book::open_bytes(bytes, ORIGIN).expect("opens");
    String::from_utf8(b.resource("OEBPS/c1.xhtml").unwrap().0).unwrap()
}

#[test]
fn no_script_of_the_book_survives_in_any_spelling() {
    let body = r#"<p>a</p><script>alert(1)</script><SCRIPT type="text/javascript">alert(2)</SCRIPT>
        <script src="evil.js"/><ScRiPt
        >alert(3)</sCrIpT><p>b</p><svg xmlns="http://www.w3.org/2000/svg"><script>alert(4)</script></svg><p>c</p>"#;
    let html = served(book(body, &[]));
    let lower = html.to_lowercase();
    assert_eq!(lower.matches("<script").count(), 1, "only the reader's own script: {html}");
    assert!(lower.contains("/__reader/reader.js"));
    assert!(!lower.contains("alert("), "{html}");
    assert!(html.contains("<p>a</p>") && html.contains("<p>b</p>") && html.contains("<p>c</p>"), "text around scripts is kept");
}

#[test]
fn the_page_rules_forbid_inline_code_frames_forms_and_the_internet() {
    // Inline handlers and javascript: links stay in the text, but the policy stops them.
    let html = served(book(r#"<img src="x" onerror="alert(1)"/><a href="javascript:alert(2)">x</a><iframe src="https://example.com"></iframe>"#, &[]));
    let csp = html.split("Content-Security-Policy\" content=\"").nth(1).expect("policy present").split('"').next().unwrap();
    for rule in ["script-src https://book.local/__reader/", "object-src 'none'", "frame-src 'none'", "form-action 'none'", "base-uri 'none'", "connect-src 'self'"] {
        assert!(csp.contains(rule), "missing {rule} in {csp}");
    }
    let script_rule = csp.split(';').find(|r| r.trim_start().starts_with("script-src")).unwrap();
    assert!(!script_rule.contains("unsafe-inline"), "inline scripts must stay blocked: {csp}");
    assert!(!csp.contains("unsafe-eval"), "{csp}");
    assert!(!csp.contains("http:") && !csp.contains("https://*") && !csp.contains(" *"), "nothing from the internet: {csp}");
}

#[test]
fn the_policy_comes_before_anything_the_book_puts_in_its_head() {
    // A book's own <meta http-equiv="refresh"> or <base> must come after the policy, so the
    // policy already applies to them.
    let chapter = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><meta http-equiv="Content-Security-Policy" content="default-src *"/><base href="https://example.com/"/><title>t</title></head><body><p>x</p></body></html>"#;
    let mut b = book("", &[]);
    // Replace the chapter with one that has its own head entries.
    let e = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("OEBPS/content.opf", String::from_utf8(zip_file(&b, "OEBPS/content.opf")).unwrap())
        .file("OEBPS/c1.xhtml", chapter);
    b = e.build();
    let html = served(b);
    let ours = html.find("Content-Security-Policy").unwrap();
    let theirs = html.find("default-src *").expect("book's own meta kept (policies only add up, never relax)");
    assert!(ours < theirs, "our policy must come first");
    assert!(ours < html.find("<base").unwrap());
}

fn zip_file(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut f = z.by_name(name).unwrap();
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut f, &mut out).unwrap();
    out
}

#[test]
fn paths_never_leave_the_book() {
    let b = Book::open_bytes(book("<p>x</p>", &[("secret.txt", b"outside the package")]), ORIGIN).unwrap();
    for p in [
        "../secret.txt",
        "OEBPS/../secret.txt",
        "OEBPS/../../secret.txt",
        "/OEBPS/%2e%2e/secret.txt",
        "OEBPS/%2E%2E/%2E%2E/etc/passwd",
        "..%2fsecret.txt",
        "OEBPS\\..\\secret.txt",
        "/etc/passwd",
        "C:/Windows/win.ini",
        "file:///etc/passwd",
        "OEBPS/c1.xhtml\0.png",
    ] {
        assert!(b.resource(p).is_err(), "{p} must not be served");
    }
}

#[test]
fn zip_entries_named_to_escape_are_harmless() {
    // Names like "../../x" inside the archive are only names: reading the book never writes a
    // file, and asking for them is refused.
    let bytes = book("<p>x</p>", &[("../../escaped.xhtml", b"<p>no</p>"), ("/abs.xhtml", b"<p>no</p>")]);
    let b = Book::open_bytes(bytes, ORIGIN).unwrap();
    assert!(b.resource("../../escaped.xhtml").is_err());
    assert!(b.resource("/abs.xhtml").is_err());
    assert!(b.resource("OEBPS/c1.xhtml").is_ok());
}

#[test]
fn a_zip_bomb_chapter_is_refused_without_eating_memory() {
    // 200 MB of zeros packs into about 200 KB. The core's file limit (64 MB) stops it.
    let mut body = String::from("<p>");
    body.push_str(&"0".repeat(200 * 1024 * 1024));
    body.push_str("</p>");
    let bytes = book(&body, &[]);
    drop(body);
    assert!(bytes.len() < 2 * 1024 * 1024, "the test bomb packs small ({} bytes)", bytes.len());
    let t = Instant::now();
    if let Ok(b) = Book::open_bytes(bytes, ORIGIN) {
        assert!(b.resource("OEBPS/c1.xhtml").is_err(), "an oversized chapter must be refused");
    }
    assert!(t.elapsed().as_secs() < 10, "refused quickly, took {:?}", t.elapsed());
}

#[test]
fn deep_nesting_and_huge_attributes_do_not_crash() {
    let deep = format!("{}x{}", "<div>".repeat(100_000), "</div>".repeat(100_000));
    let t = Instant::now();
    let html = served(book(&deep, &[]));
    assert!(html.contains("x"));
    let long_attr = format!("<p title=\"{}\">y</p>", "a".repeat(5_000_000));
    let html = served(book(&long_attr, &[]));
    assert!(html.contains(">y</p>"));
    assert!(t.elapsed().as_secs() < 10, "took {:?}", t.elapsed());
}

#[test]
fn broken_packages_fail_cleanly() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty file", Vec::new()),
        ("truncated zip", book("<p>x</p>", &[])[..200].to_vec()),
        ("container points nowhere", Epub::new().file("META-INF/container.xml", CONTAINER).build()),
        (
            "empty spine",
            Epub::new()
                .file("META-INF/container.xml", CONTAINER)
                .file("OEBPS/content.opf", r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata/><manifest/><spine/></package>"#)
                .build(),
        ),
        (
            "container with a rootfile path that climbs out",
            Epub::new()
                .file("META-INF/container.xml", CONTAINER.replace("OEBPS/content.opf", "../../content.opf"))
                .build(),
        ),
        (
            "external entity in the package",
            Epub::new()
                .file("META-INF/container.xml", CONTAINER)
                .file(
                    "OEBPS/content.opf",
                    r#"<?xml version="1.0"?><!DOCTYPE p [<!ENTITY x SYSTEM "file:///etc/passwd">]><package xmlns="http://www.idpf.org/2007/opf">&x;</package>"#,
                )
                .build(),
        ),
    ];
    for (name, bytes) in cases {
        let r = std::panic::catch_unwind(|| Book::open_bytes(bytes, ORIGIN));
        match r {
            Err(_) => panic!("{name}: panicked"),
            Ok(Ok(b)) => assert!(b.meta.spine.is_empty() || b.resource(&b.meta.spine[0].href).is_err(), "{name}: opened as a readable book"),
            Ok(Err(Error::Invalid(_))) | Ok(Err(_)) => {}
        }
    }
}

#[test]
fn chapters_missing_from_the_zip_fail_only_that_chapter() {
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>Gap</dc:title></metadata>
  <manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="missing.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine><itemref idref="a"/><itemref idref="b"/></spine>
</package>"#;
    let bytes = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("OEBPS/content.opf", opf)
        .file("OEBPS/a.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p>here</p></body></html>")
        .build();
    let b = Book::open_bytes(bytes, ORIGIN).expect("a book with one missing chapter still opens");
    assert!(b.resource(&b.meta.spine[0].href).is_ok());
    if b.meta.spine.len() > 1 {
        assert!(b.resource(&b.meta.spine[1].href).is_err());
    }
}

#[test]
fn odd_but_valid_names_and_text_are_served() {
    let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>Ünïcödé – 本 📚</dc:title></metadata>
  <manifest><item id="a" href="Kapitel%20%C3%9Cber%20Bl%C3%BCten.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine><itemref idref="a"/></spine>
</package>"#;
    let bytes = Epub::new()
        .file("META-INF/container.xml", CONTAINER)
        .file("OEBPS/content.opf", opf)
        .file("OEBPS/Kapitel Über Blüten.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p>Blüten 🌸 &amp; mehr</p></body></html>")
        .build();
    let b = Book::open_bytes(bytes, ORIGIN).unwrap();
    assert_eq!(b.meta.title, "Ünïcödé – 本 📚");
    let html = String::from_utf8(b.resource(&b.meta.spine[0].href).unwrap().0).unwrap();
    assert!(html.contains("Blüten 🌸 &amp; mehr"), "{html}");
}

#[test]
fn random_bytes_never_panic() {
    let good = novel("Fuzz", 3, 600);
    let mut seed = 0x9e3779b97f4a7c15u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..300 {
        let mut b = good.clone();
        for _ in 0..(1 + rnd() % 20) {
            let i = (rnd() as usize) % b.len();
            b[i] = rnd() as u8;
        }
        if rnd() % 4 == 0 {
            let cut = (rnd() as usize) % b.len();
            b.truncate(cut);
        }
        let r = std::panic::catch_unwind(|| {
            if let Ok(book) = Book::open_bytes(b, ORIGIN) {
                for s in &book.meta.spine {
                    let _ = book.resource(&s.href);
                }
            }
        });
        assert!(r.is_ok(), "a damaged book made the core panic");
    }
}
