//! Make a simple, valid EPUB 3 from plain text: used to turn a PDF's text into a book whose
//! text reflows. The platform reads the text (on Apple with PDFKit) and hands it over as a
//! small text document; the core writes the package, the contents and one file per chapter.
//!
//! The text document: line 1 is the title, line 2 the author (may be empty), then one
//! paragraph per line. A line starting with U+001E (record separator) starts a chapter; the
//! rest of that line is the chapter's title. Text before the first chapter mark goes into a
//! chapter titled like the book.

use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The record separator that starts a chapter in the text document.
pub const CHAPTER: char = '\u{1e}';

/// One chapter: its title and paragraphs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    pub title: String,
    pub paragraphs: Vec<String>,
}

/// Read the text document (see the module comment).
pub fn parse(doc: &str) -> (String, String, Vec<Chapter>) {
    let mut lines = doc.lines();
    let title = clean(lines.next().unwrap_or(""));
    let author = clean(lines.next().unwrap_or(""));
    let title = if title.is_empty() { "Untitled".to_string() } else { title };
    let mut chapters: Vec<Chapter> = Vec::new();
    for line in lines {
        if let Some(rest) = line.strip_prefix(CHAPTER) {
            chapters.push(Chapter { title: clean(rest), paragraphs: Vec::new() });
            continue;
        }
        let p = clean(line);
        if p.is_empty() {
            continue;
        }
        if chapters.is_empty() {
            chapters.push(Chapter { title: title.clone(), paragraphs: Vec::new() });
        }
        chapters.last_mut().unwrap().paragraphs.push(p);
    }
    chapters.retain(|c| !c.paragraphs.is_empty() || !c.title.is_empty());
    if chapters.is_empty() {
        chapters.push(Chapter { title: title.clone(), paragraphs: Vec::new() });
    }
    for (i, c) in chapters.iter_mut().enumerate() {
        if c.title.is_empty() {
            c.title = format!("Part {}", i + 1);
        }
    }
    (title, author, chapters)
}

/// Make the EPUB from the text document. `id` should be stable for the same source (the
/// platform passes a hash of the PDF), so converting the same PDF twice gives the same book.
pub fn from_text(doc: &str, id: &str) -> Result<Vec<u8>, String> {
    let (title, author, chapters) = parse(doc);
    write(&title, &author, &chapters, id)
}

/// Write the EPUB 3 package.
pub fn write(title: &str, author: &str, chapters: &[Chapter], id: &str) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let err = |e: &dyn std::fmt::Display| e.to_string();

    // The mimetype comes first and is not compressed (EPUB OCF).
    zip.start_file("mimetype", stored).map_err(|e| err(&e))?;
    zip.write_all(b"application/epub+zip").map_err(|e| err(&e))?;

    zip.start_file("META-INF/container.xml", deflated).map_err(|e| err(&e))?;
    zip.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>
"#,
    )
    .map_err(|e| err(&e))?;

    let id = if id.trim().is_empty() { "converted".to_string() } else { esc(id.trim()) };
    let mut manifest = String::new();
    let mut spine = String::new();
    let mut nav = String::new();
    for (i, c) in chapters.iter().enumerate() {
        let name = format!("c{:04}.xhtml", i + 1);
        manifest.push_str(&format!(
            "    <item id=\"c{n}\" href=\"{name}\" media-type=\"application/xhtml+xml\"/>\n",
            n = i + 1
        ));
        spine.push_str(&format!("    <itemref idref=\"c{}\"/>\n", i + 1));
        nav.push_str(&format!("      <li><a href=\"{name}\">{}</a></li>\n", esc(&c.title)));

        let mut body = format!("<h2>{}</h2>\n", esc(&c.title));
        for p in &c.paragraphs {
            body.push_str(&format!("<p>{}</p>\n", esc(p)));
        }
        zip.start_file(format!("OEBPS/{name}"), deflated).map_err(|e| err(&e))?;
        zip.write_all(page(&c.title, &body).as_bytes()).map_err(|e| err(&e))?;
    }

    zip.start_file("OEBPS/nav.xhtml", deflated).map_err(|e| err(&e))?;
    let nav_body = format!("<nav epub:type=\"toc\" id=\"toc\"><h1>Contents</h1>\n    <ol>\n{nav}    </ol>\n</nav>\n");
    zip.write_all(page("Contents", &nav_body).as_bytes()).map_err(|e| err(&e))?;

    let creator = if author.trim().is_empty() { String::new() } else { format!("    <dc:creator>{}</dc:creator>\n", esc(author)) };
    let opf = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:converted:{id}</dc:identifier>
    <dc:title>{title}</dc:title>
{creator}    <dc:language>und</dc:language>
    <meta property="dcterms:modified">2000-01-01T00:00:00Z</meta>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
{manifest}  </manifest>
  <spine>
{spine}  </spine>
</package>
"#,
        title = esc(title)
    );
    zip.start_file("OEBPS/content.opf", deflated).map_err(|e| err(&e))?;
    zip.write_all(opf.as_bytes()).map_err(|e| err(&e))?;

    Ok(zip.finish().map_err(|e| err(&e))?.into_inner())
}

fn page(title: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">\n<head><meta charset=\"utf-8\"/><title>{}</title></head>\n<body>\n{body}</body>\n</html>\n",
        esc(title)
    )
}

/// Text safe for XML: no markup, no control characters XML forbids.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if (c as u32) < 0x20 || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_document_becomes_a_book_the_core_opens() {
        let doc = "My <Title>\nAnn Author\nIntro line before any chapter.\n\u{1e}One\nFirst & only.\n\n\u{1e}\nSecond part.\n";
        let bytes = from_text(doc, "abc").unwrap();
        assert_eq!(&bytes[30..38], b"mimetype");
        let book = crate::Book::open_bytes(bytes.clone(), "https://book.test/").unwrap();
        assert_eq!(book.meta.title, "My <Title>");
        assert_eq!(book.meta.authors, vec!["Ann Author".to_string()]);
        assert_eq!(book.meta.spine.len(), 3);
        let titles: Vec<_> = book.meta.toc.iter().map(|t| t.title.clone()).collect();
        assert_eq!(titles, vec!["My <Title>", "One", "Part 3"]);
        let (html, _) = book.resource(&format!("/{}", book.meta.spine[1].href)).unwrap();
        let html = String::from_utf8(html).unwrap();
        assert!(html.contains("First &amp; only."), "{html}");
    }

    #[test]
    fn empty_and_odd_input_still_makes_a_valid_book() {
        for doc in ["", "\n\n", "T\nA\n\u{1e}", "T\n\nx\u{0}y\u{7}z \u{fffe}"] {
            let bytes = from_text(doc, "").unwrap();
            assert!(crate::Book::open_bytes(bytes, "https://book.test/").is_ok(), "{doc:?}");
        }
    }
}
