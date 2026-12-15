//! EPUB 2 and 3: the package (title, authors, language, reading order) and the contents.

use crate::archive::{Archive, MAX_FILE};
use crate::paths::{folder, resolve};
use crate::rewrite;
use crate::settings::Settings;
use crate::Error;
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::HashMap;
use std::sync::RwLock;

/// Package, contents and navigation files are small; anything larger is not trusted.
const MAX_XML: u64 = 8 * 1024 * 1024;

const OPF_NS: &str = "http://www.idpf.org/2007/opf";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const OPS_NS: &str = "http://www.idpf.org/2007/ops";

/// One file in the reading order.
#[derive(Clone, Debug, PartialEq)]
pub struct SpineItem {
    /// Path inside the book, e.g. `OEBPS/text/ch01.xhtml`.
    pub href: String,
    /// `false` for items outside the main reading order (`linear="no"`).
    pub linear: bool,
    /// Uncompressed size in bytes: the weight of this item in the whole book's progress.
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TocEntry {
    pub title: String,
    /// Path inside the book, with `#fragment` when there is one.
    pub href: String,
    pub children: Vec<TocEntry>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    pub title: String,
    pub authors: Vec<String>,
    /// BCP 47, e.g. `en` or `de-DE`; empty when the book doesn't say.
    pub language: String,
    /// The book's own identifier (ISBN, UUID, …) from the package; empty when it has none.
    /// Used to recognise the same book on another device.
    pub identifier: String,
    /// `true` when pages run right to left (spine `page-progression-direction="rtl"`).
    pub rtl: bool,
    /// Fixed-layout books (`rendition:layout pre-paginated`) are shown page by page.
    pub fixed_layout: bool,
    pub spine: Vec<SpineItem>,
    pub toc: Vec<TocEntry>,
    pub cover: Option<String>,
    /// The series the book belongs to (EPUB 3 `belongs-to-collection` of type series, or
    /// Calibre's `calibre:series`); empty when it says none.
    pub series: String,
    /// The book's number in the series (`group-position`, `calibre:series_index`).
    pub series_index: Option<f64>,
}

struct Item {
    mime: String,
}

/// An open book.
pub struct Book {
    archive: Archive,
    pub meta: Metadata,
    /// Every file the package lists, by path, with its media type.
    manifest: HashMap<String, Item>,
    /// Where the web view loads the book from, e.g. `https://book.local`. Used to lock scripts
    /// to the reader's own files.
    origin: String,
    settings: RwLock<Settings>,
    /// Goes up with every settings change; see `rewrite::chapter_with`.
    settings_version: std::sync::atomic::AtomicU64,
    /// The page last shown in the status line and when (crate::pace learns from the turns).
    seen: std::sync::Mutex<Option<Seen>>,
    /// Each chapter's "words" (crate::pace::words_in), counted when first needed.
    words: std::sync::Mutex<Vec<Option<f64>>>,
}

#[derive(Clone, Copy)]
struct Seen {
    spine: usize,
    page: i64,
    pages: i64,
    at: std::time::Instant,
}

fn parse(text: &str) -> Result<Document<'_>, Error> {
    // DTDs are allowed (EPUB 2 files carry one) but limited: roxmltree never loads external
    // entities, and the node limit stops entity expansion bombs.
    let opts = ParsingOptions {
        allow_dtd: true,
        nodes_limit: 2_000_000,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, opts).map_err(|e| Error::Invalid(e.to_string()))
}

fn text_of(n: Node) -> String {
    let s: String = n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Book {
    /// Open the book in the file at `path`.
    pub fn open_path(path: &str, origin: &str) -> Result<Book, Error> {
        let file = std::fs::File::open(path).map_err(|e| Error::Io(e.to_string()))?;
        Book::open(Box::new(std::io::BufReader::new(file)), origin)
    }

    /// Open a book held in memory (tests, or a file the platform hands over as bytes).
    pub fn open_bytes(bytes: Vec<u8>, origin: &str) -> Result<Book, Error> {
        Book::open(Box::new(std::io::Cursor::new(bytes)), origin)
    }

    fn open(source: Box<dyn crate::archive::Source>, origin: &str) -> Result<Book, Error> {
        let archive = Archive::new(source)?;
        // Protected books are refused, never decrypted (§ 95a UrhG).
        for drm in ["META-INF/rights.xml", "META-INF/sinf.xml", "META-INF/license.lcpl"] {
            if archive.contains(drm) {
                return Err(Error::Protected);
            }
        }
        if archive.contains("META-INF/encryption.xml") {
            let enc = archive.read_text("META-INF/encryption.xml", MAX_XML)?;
            // Font obfuscation is not DRM; any other encrypted file is.
            let doc = parse(&enc)?;
            let protected = doc.descendants().filter(|n| n.has_tag_name("EncryptionMethod")).any(|n| {
                let alg = n.attribute("Algorithm").unwrap_or("");
                alg != "http://www.idpf.org/2008/embedding" && alg != "http://ns.adobe.com/pdf/enc#RC"
            });
            if protected {
                return Err(Error::Protected);
            }
        }

        let container = archive
            .read_text("META-INF/container.xml", MAX_XML)
            .map_err(|_| Error::Invalid("META-INF/container.xml is missing".into()))?;
        let opf_path = {
            let doc = parse(&container)?;
            let full = doc
                .descendants()
                .find(|n| n.has_tag_name("rootfile") && n.attribute("media-type").is_none_or(|m| m == "application/oebps-package+xml"))
                .and_then(|n| n.attribute("full-path"))
                .ok_or_else(|| Error::Invalid("no package file named in container.xml".into()))?;
            crate::paths::normalize(full).ok_or_else(|| Error::Invalid("bad package path".into()))?
        };
        let opf = archive.read_text(&opf_path, MAX_XML)?;
        let doc = parse(&opf)?;
        let base = folder(&opf_path).to_string();
        let root = doc.root_element();

        let mut meta = Metadata::default();
        let mut manifest = HashMap::new();
        let mut by_id: HashMap<&str, (String, Option<&str>)> = HashMap::new();
        let mut nav_path = None;
        let mut cover_id = None;
        // EPUB 3 collections: (id, name), and what refines them: (id, property, value).
        let mut collections: Vec<(Option<&str>, String)> = Vec::new();
        let mut refines: Vec<(&str, &str, String)> = Vec::new();
        let mut calibre_series = String::new();
        let mut calibre_index = None;

        for n in root.descendants().filter(|n| n.is_element()) {
            let ns = n.tag_name().namespace();
            match (ns, n.tag_name().name()) {
                (Some(DC_NS), "title") if meta.title.is_empty() => meta.title = text_of(n),
                (Some(DC_NS), "creator") => {
                    let a = text_of(n);
                    if !a.is_empty() {
                        meta.authors.push(a);
                    }
                }
                (Some(DC_NS), "language") if meta.language.is_empty() => meta.language = text_of(n),
                (Some(DC_NS), "identifier") => {
                    let main = root.attribute("unique-identifier").is_some_and(|u| n.attribute("id") == Some(u));
                    if main || meta.identifier.is_empty() {
                        meta.identifier = text_of(n);
                    }
                }
                (Some(OPF_NS), "meta") => {
                    if n.attribute("property") == Some("rendition:layout") && text_of(n) == "pre-paginated" {
                        meta.fixed_layout = true;
                    }
                    if n.attribute("name") == Some("cover") {
                        cover_id = n.attribute("content");
                    }
                    match (n.attribute("property"), n.attribute("refines")) {
                        (Some("belongs-to-collection"), None) => collections.push((n.attribute("id"), text_of(n))),
                        (Some(p), Some(r)) => refines.push((r.trim_start_matches('#'), p, text_of(n))),
                        _ => {}
                    }
                    match n.attribute("name") {
                        Some("calibre:series") => calibre_series = n.attribute("content").unwrap_or("").trim().to_string(),
                        Some("calibre:series_index") => calibre_index = n.attribute("content").and_then(|c| c.trim().parse::<f64>().ok()).filter(|i| i.is_finite()),
                        _ => {}
                    }
                }
                (Some(OPF_NS), "item") => {
                    let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) else { continue };
                    let Some(path) = resolve(&base, href) else { continue };
                    let mime = n.attribute("media-type").unwrap_or("application/octet-stream").to_string();
                    let props = n.attribute("properties");
                    if props.is_some_and(|p| p.split_whitespace().any(|p| p == "nav")) {
                        nav_path = Some(path.clone());
                    }
                    if props.is_some_and(|p| p.split_whitespace().any(|p| p == "cover-image")) {
                        meta.cover = Some(path.clone());
                    }
                    by_id.insert(id, (path.clone(), Some(n.attribute("media-type").unwrap_or(""))));
                    manifest.insert(path, Item { mime });
                }
                _ => {}
            }
        }
        if meta.cover.is_none() {
            meta.cover = cover_id.and_then(|id| by_id.get(id)).map(|(p, _)| p.clone());
        }
        // A collection that says it is a series wins over one that says nothing, which wins
        // over Calibre's field; a "set" (a box set, an anthology) is not a series.
        let refined = |id: Option<&str>, prop: &str| id.and_then(|id| refines.iter().find(|r| r.0 == id && r.1 == prop)).map(|r| r.2.trim().to_string());
        let mut best: Option<(u8, String, Option<f64>)> = None;
        for (id, name) in &collections {
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let rank = match refined(*id, "collection-type").as_deref() {
                Some("series") => 2,
                None => 1,
                Some(_) => 0,
            };
            if rank > 0 && best.as_ref().is_none_or(|b| rank > b.0) {
                let index = refined(*id, "group-position").and_then(|p| p.parse::<f64>().ok()).filter(|i| i.is_finite());
                best = Some((rank, name.to_string(), index));
            }
        }
        match best {
            Some((_, name, index)) => {
                meta.series = name;
                meta.series_index = index.or(if calibre_series.is_empty() { None } else { calibre_index });
            }
            None if !calibre_series.is_empty() => {
                meta.series = calibre_series;
                meta.series_index = calibre_index;
            }
            None => {}
        }

        let spine = root
            .children()
            .find(|n| n.has_tag_name((OPF_NS, "spine")))
            .ok_or_else(|| Error::Invalid("the package has no reading order".into()))?;
        meta.rtl = spine.attribute("page-progression-direction") == Some("rtl");
        for r in spine.children().filter(|n| n.has_tag_name((OPF_NS, "itemref"))) {
            let Some((href, _)) = r.attribute("idref").and_then(|id| by_id.get(id)) else { continue };
            let Some(size) = archive.size(href) else { continue };
            meta.spine.push(SpineItem {
                href: href.clone(),
                linear: r.attribute("linear") != Some("no"),
                size,
            });
        }
        if meta.spine.is_empty() {
            return Err(Error::Invalid("the reading order is empty".into()));
        }

        // Contents: the EPUB 3 navigation document, else the EPUB 2 NCX. A broken one is
        // skipped; the book still opens.
        if let Some(nav) = nav_path
            && let Ok(text) = archive.read_text(&nav, MAX_XML)
                && let Ok(d) = parse(&text) {
                    meta.toc = nav_toc(&d, folder(&nav));
                }
        if meta.toc.is_empty() {
            let ncx = spine
                .attribute("toc")
                .and_then(|id| by_id.get(id))
                .map(|(p, _)| p.clone())
                .or_else(|| manifest.iter().find(|(_, i)| i.mime == "application/x-dtbncx+xml").map(|(p, _)| p.clone()));
            if let Some(ncx) = ncx
                && let Ok(text) = archive.read_text(&ncx, MAX_XML)
                    && let Ok(d) = parse(&text) {
                        meta.toc = ncx_toc(&d, folder(&ncx));
                    }
        }
        if meta.title.is_empty() {
            meta.title = "Untitled".into();
        }

        Ok(Book {
            archive,
            meta,
            manifest,
            origin: origin.trim_end_matches('/').to_string(),
            settings: RwLock::new(Settings::default()),
            settings_version: std::sync::atomic::AtomicU64::new(0),
            seen: std::sync::Mutex::new(None),
            words: std::sync::Mutex::new(Vec::new()),
        })
    }

    /// Change how pages look. A chapter loaded later gets the new settings; the chapter on
    /// screen picks them up with `reader.restyle()`.
    pub fn set_settings(&self, s: Settings) {
        *self.settings.write().unwrap_or_else(|p| p.into_inner()) = s;
        self.settings_version.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// The bytes and media type to answer a web view request for `path` (the URL path, with or
    /// without a leading `/`, query or fragment). Chapters are prepared for the reader; the
    /// reader's own script and style come from `__reader/`.
    pub fn resource(&self, path: &str) -> Result<(Vec<u8>, String), Error> {
        let path = crate::paths::resolve("", path).ok_or_else(|| Error::NotFound(path.to_string()))?;
        if let Some(own) = path.strip_prefix("__reader/") {
            return rewrite::reader_file(own, &self.settings(), &self.meta).ok_or(Error::NotFound(path));
        }
        let mime = self
            .manifest
            .get(&path)
            .map(|i| i.mime.clone())
            .unwrap_or_else(|| guess_mime(&path).to_string());
        // Only files the package lists, and the container's own, are served.
        if !self.manifest.contains_key(&path) {
            return Err(Error::NotFound(path));
        }
        let bytes = self.archive.read(&path, MAX_FILE)?;
        if mime == "application/xhtml+xml" || mime == "text/html" {
            let text = String::from_utf8_lossy(&bytes);
            let lang = if self.meta.language.is_empty() { None } else { Some(self.meta.language.as_str()) };
            let at = self.meta.spine.iter().position(|s| s.href == path);
            let prev = at.and_then(|i| i.checked_sub(1)).map(|i| self.meta.spine[i].href.as_str());
            let next = at.and_then(|i| self.meta.spine.get(i + 1)).map(|s| s.href.as_str());
            let version = self.settings_version.load(std::sync::atomic::Ordering::Relaxed);
            return Ok((rewrite::chapter_with(&text, &self.origin, lang, version, prev, next, &self.page_key()).into_bytes(), mime));
        }
        if mime.starts_with("text/") || mime == "image/svg+xml" {
            // Scripts inside SVG pictures are blocked by the policy in each chapter, and SVG
            // opened on its own carries no reader script.
            return Ok((bytes, format!("{mime}; charset=utf-8")));
        }
        Ok((bytes, mime))
    }

    /// A short name for this book in its pages (`<meta name="reader-book">`): a hash of its
    /// identifier, title and reading order, never the title itself.
    fn page_key(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for part in [self.meta.identifier.as_str(), self.meta.title.as_str()].into_iter().chain(self.meta.spine.iter().map(|s| s.href.as_str())) {
            for b in part.bytes().chain([0u8]) {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        format!("{h:016x}")
    }

    /// Search the whole book (crate::search): the answer for the page script, as JSON. Chapters
    /// that can't be read are skipped.
    pub fn search_json(&self, query: &str) -> String {
        let query: String = query.chars().take(200).collect();
        let mut hits = Vec::new();
        let mut more = false;
        for (i, item) in self.meta.spine.iter().enumerate() {
            let room = crate::search::MAX_HITS - hits.len();
            let Ok(bytes) = self.archive.read(&item.href, MAX_FILE) else { continue };
            let (text, breaks) = crate::search::chapter_text_and_breaks(&String::from_utf8_lossy(&bytes));
            // When the list is full, a later chapter is only read to learn whether there is more.
            let found = crate::search::find_with_breaks(&text, &breaks, &query, i, room + 1);
            if found.len() > room {
                more = true;
                hits.extend(found.into_iter().take(room));
                break;
            }
            hits.extend(found);
        }
        crate::search::json(&query, &hits, more, |s| self.chapter_title(s))
    }

    /// The title of the chapter a spine item belongs to: its own entry in the contents, or the
    /// nearest earlier one (a chapter split over several files). Empty when there is none.
    pub fn chapter_title(&self, spine_index: usize) -> String {
        fn walk<'a>(list: &'a [TocEntry], out: &mut Vec<&'a TocEntry>) {
            for e in list {
                out.push(e);
                walk(&e.children, out);
            }
        }
        let mut flat = Vec::new();
        walk(&self.meta.toc, &mut flat);
        if self.meta.spine.is_empty() {
            return String::new();
        }
        for i in (0..=spine_index.min(self.meta.spine.len() - 1)).rev() {
            let href = self.meta.spine[i].href.as_str();
            if let Some(e) = flat.iter().find(|e| e.href.split('#').next() == Some(href)) {
                return e.title.trim().to_string();
            }
        }
        String::new()
    }

    /// What the status line under the page shows, as JSON: `{"chapter":…,"status":…}`. The apps
    /// ask for it whenever the page changes; a page turned forward also teaches the reading
    /// speed (crate::pace), so the line can say how long the chapter still takes.
    pub fn status_json(&self, spine_index: usize, page: i64, pages: i64, progression: f64) -> String {
        self.status_json_at(spine_index, page, pages, progression, std::time::Instant::now())
    }

    /// As `status_json`, at a given time (tests).
    pub fn status_json_at(&self, spine_index: usize, page: i64, pages: i64, progression: f64, now: std::time::Instant) -> String {
        let (chapter, status) = self.status_at(spine_index, page, pages, progression, now);
        let mut out = String::from("{\"chapter\":");
        crate::json::string(&mut out, &chapter);
        out.push_str(",\"status\":");
        crate::json::string(&mut out, &status);
        out.push('}');
        out
    }

    /// As `status_json`, for Rust apps: the chapter's name and the status line.
    pub fn status(&self, spine_index: usize, page: i64, pages: i64, progression: f64) -> (String, String) {
        self.status_at(spine_index, page, pages, progression, std::time::Instant::now())
    }

    fn status_at(&self, spine_index: usize, page: i64, pages: i64, progression: f64, now: std::time::Instant) -> (String, String) {
        self.note_page(spine_index, page, pages, now);
        let total = self.total_progression(spine_index, progression);
        let left = self.chapter_words(spine_index) * (1.0 - progression.clamp(0.0, 1.0));
        let minutes = crate::pace::current().minutes(left);
        (self.chapter_title(spine_index), crate::style::status_line(page, pages, total, minutes))
    }

    /// A page shown: if it is the one after the page shown before (in the same layout, or the
    /// first page of the next chapter), the time between them is one reading sample.
    fn note_page(&self, spine: usize, page: i64, pages: i64, now: std::time::Instant) {
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(s) = *seen {
            if (s.spine, s.page, s.pages) == (spine, page, pages) {
                return; // the same page again (the app redrew): keep when it was first shown
            }
            let next_in_chapter = s.spine == spine && s.pages == pages && page == s.page + 1;
            let next_chapter = spine == s.spine + 1 && page == 0 && s.page == s.pages - 1;
            if next_in_chapter || next_chapter {
                let words = self.chapter_words(s.spine) / s.pages.max(1) as f64;
                crate::pace::observe(words, now.saturating_duration_since(s.at).as_secs_f64());
            }
        }
        *seen = Some(Seen { spine, page, pages, at: now });
    }

    /// A chapter's "words" (crate::pace::words_in); 0 when it can't be read.
    pub fn chapter_words(&self, spine: usize) -> f64 {
        if spine >= self.meta.spine.len() {
            return 0.0;
        }
        if let Some(Some(n)) = self.words.lock().unwrap_or_else(|p| p.into_inner()).get(spine) {
            return *n;
        }
        let n = self
            .archive
            .read(&self.meta.spine[spine].href, MAX_FILE)
            .map(|b| crate::pace::words_in(&crate::search::chapter_text(&String::from_utf8_lossy(&b))))
            .unwrap_or(0.0);
        let mut words = self.words.lock().unwrap_or_else(|p| p.into_inner());
        if words.len() < self.meta.spine.len() {
            words.resize(self.meta.spine.len(), None);
        }
        words[spine] = Some(n);
        n
    }

    /// Where a spine item is in the whole book, from 0 to 1, given how far into it the reader is.
    pub fn total_progression(&self, spine_index: usize, progression: f64) -> f64 {
        let sizes: Vec<u64> = self.meta.spine.iter().map(|s| s.size.max(1)).collect();
        let all: u64 = sizes.iter().sum();
        if all == 0 || spine_index >= sizes.len() {
            return 0.0;
        }
        let before: u64 = sizes[..spine_index].iter().sum();
        ((before as f64 + progression.clamp(0.0, 1.0) * sizes[spine_index] as f64) / all as f64).clamp(0.0, 1.0)
    }
}

fn guess_mime(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "xhtml" | "xht" => "application/xhtml+xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" => "audio/mp4",
        _ => "application/octet-stream",
    }
}

fn nav_toc(doc: &Document, base: &str) -> Vec<TocEntry> {
    let toc_nav = doc
        .descendants()
        .filter(|n| n.has_tag_name("nav"))
        .find(|n| n.attribute((OPS_NS, "type")).is_some_and(|t| t.split_whitespace().any(|t| t == "toc")));
    let Some(nav) = toc_nav else { return Vec::new() };
    match nav.children().find(|n| n.has_tag_name("ol")) {
        Some(ol) => nav_list(ol, base, 0),
        None => Vec::new(),
    }
}

fn nav_list(ol: Node, base: &str, depth: usize) -> Vec<TocEntry> {
    if depth > 16 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for li in ol.children().filter(|n| n.has_tag_name("li")) {
        let label = li.children().find(|n| n.has_tag_name("a") || n.has_tag_name("span"));
        let title = label.map(text_of).unwrap_or_default();
        let href = label
            .and_then(|a| a.attribute("href"))
            .and_then(|h| with_fragment(base, h))
            .unwrap_or_default();
        let children = li
            .children()
            .find(|n| n.has_tag_name("ol"))
            .map(|o| nav_list(o, base, depth + 1))
            .unwrap_or_default();
        if !title.is_empty() || !children.is_empty() {
            out.push(TocEntry { title, href, children });
        }
    }
    out
}

fn ncx_toc(doc: &Document, base: &str) -> Vec<TocEntry> {
    fn points(n: Node, base: &str, depth: usize) -> Vec<TocEntry> {
        if depth > 16 {
            return Vec::new();
        }
        n.children()
            .filter(|c| c.tag_name().name() == "navPoint")
            .map(|p| TocEntry {
                title: p
                    .children()
                    .find(|c| c.tag_name().name() == "navLabel")
                    .map(text_of)
                    .unwrap_or_default(),
                href: p
                    .children()
                    .find(|c| c.tag_name().name() == "content")
                    .and_then(|c| c.attribute("src"))
                    .and_then(|h| with_fragment(base, h))
                    .unwrap_or_default(),
                children: points(p, base, depth + 1),
            })
            .collect()
    }
    match doc.descendants().find(|n| n.tag_name().name() == "navMap") {
        Some(map) => points(map, base, 0),
        None => Vec::new(),
    }
}

fn with_fragment(base: &str, href: &str) -> Option<String> {
    let path = resolve(base, href)?;
    Some(match href.split_once('#') {
        Some((_, frag)) if !frag.is_empty() => format!("{path}#{frag}"),
        _ => path,
    })
}
