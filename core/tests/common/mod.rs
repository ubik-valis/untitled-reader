//! Builds EPUB files for tests and benchmarks. The text is made up from a fixed word list, so it
//! carries no one's copyright.
#![allow(dead_code)]

use std::io::Write;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub struct Epub {
    pub files: Vec<(String, Vec<u8>)>,
    /// Write `mimetype` first and uncompressed, as the format asks.
    pub proper_mimetype: bool,
}

impl Epub {
    pub fn new() -> Epub {
        Epub { files: Vec::new(), proper_mimetype: true }
    }
    pub fn file(mut self, path: &str, body: impl Into<Vec<u8>>) -> Epub {
        self.files.push((path.to_string(), body.into()));
        self
    }
    pub fn build(&self) -> Vec<u8> {
        let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        if self.proper_mimetype {
            zip.start_file("mimetype", stored).unwrap();
            zip.write_all(b"application/epub+zip").unwrap();
        }
        for (p, b) in &self.files {
            zip.start_file(p.as_str(), deflated).unwrap();
            zip.write_all(b).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }
}

pub const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

/// A deterministic word stream.
pub struct Words(u64);

const WORDS: &[&str] = &[
    "the", "keeper", "lamp", "harbour", "evening", "light", "stone", "river", "quiet", "window",
    "letter", "morning", "garden", "winter", "bridge", "voice", "paper", "storm", "island", "road",
    "and", "of", "a", "to", "in", "was", "had", "never", "long", "after", "before", "under",
    "remembered", "carried", "listened", "waited", "opened", "followed", "slowly", "again",
];

impl Words {
    pub fn new(seed: u64) -> Words {
        Words(seed.wrapping_mul(6364136223846793005).wrapping_add(1))
    }
    pub fn next(&mut self) -> &'static str {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        WORDS[((self.0 >> 33) as usize) % WORDS.len()]
    }
    pub fn sentence(&mut self, n: usize) -> String {
        let mut s = String::new();
        for i in 0..n {
            let w = self.next();
            if i == 0 {
                let mut c = w.chars();
                s.extend(c.next().map(|c| c.to_ascii_uppercase()));
                s.push_str(c.as_str());
            } else {
                s.push(' ');
                s.push_str(w);
            }
        }
        s.push('.');
        s
    }
}

/// A book of `chapters` chapters with about `words` words in all.
pub fn novel(title: &str, chapters: usize, words: usize) -> Vec<u8> {
    let mut w = Words::new(7);
    let per = words / chapters.max(1);
    let mut epub = Epub::new().file("META-INF/container.xml", CONTAINER);
    let mut manifest = String::new();
    let mut spine = String::new();
    let mut nav = String::new();
    for c in 1..=chapters {
        let mut body = format!("<h1 id=\"c{c}\">Chapter {c}</h1>\n");
        let mut n = 0;
        while n < per {
            body.push_str("<p>");
            for _ in 0..5 {
                body.push_str(&w.sentence(12));
                body.push(' ');
                n += 12;
            }
            body.push_str("</p>\n");
        }
        let xhtml = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Chapter {c}</title></head><body>{body}</body></html>"
        );
        epub = epub.file(&format!("OEBPS/text/ch{c:03}.xhtml"), xhtml);
        manifest.push_str(&format!("<item id=\"ch{c}\" href=\"text/ch{c:03}.xhtml\" media-type=\"application/xhtml+xml\"/>\n"));
        spine.push_str(&format!("<itemref idref=\"ch{c}\"/>\n"));
        nav.push_str(&format!("<li><a href=\"text/ch{c:03}.xhtml#c{c}\">Chapter {c}</a></li>\n"));
    }
    let opf = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="id">urn:uuid:00000000-0000-4000-8000-000000000001</dc:identifier>
    <dc:title>{title}</dc:title><dc:creator>Test Author</dc:creator><dc:language>en</dc:language>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    {manifest}
  </manifest>
  <spine>{spine}</spine>
</package>"#
    );
    let navdoc = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head>
<body><nav epub:type="toc"><ol>{nav}</ol></nav></body></html>"#
    );
    epub.file("OEBPS/content.opf", opf).file("OEBPS/nav.xhtml", navdoc).build()
}
