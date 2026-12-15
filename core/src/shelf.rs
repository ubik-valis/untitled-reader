//! The library's book details, kept between launches so a library of thousands of books shows
//! at once instead of opening every book again.
//!
//! One small file per book in the app's cache folder (`<cache>/info/<hash>.json`), named after
//! the book's path, size and change time: a changed or replaced file gets a new entry, and an
//! entry is never wrong for the file it names. A book that can't be read is kept too, so it isn't
//! opened again on every launch. Apps keep a small cover picture at `thumb` (they make it once,
//! from the cover in the book, at the size they show).

use std::path::{Path, PathBuf};

use crate::epub::Book;
use crate::sync::segment::fnv1a;

/// What the library shows for a book.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// The book's own title, or the file name without its extension when it has none.
    pub title: String,
    pub authors: Vec<String>,
    pub identifier: String,
    pub language: String,
    /// The book has a cover picture (read it from the book once to make `thumb`).
    pub cover: bool,
    /// The book could be opened.
    pub ok: bool,
    pub series: String,
    pub series_index: Option<f64>,
}

/// The cache entry's name for a book file: its path, size and change time. `None` when the file
/// can't be looked at.
fn key(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    Some(format!("{:016x}", fnv1a(format!("{}|{}|{modified}", path.display(), meta.len()).as_bytes())))
}

/// Where an app keeps the book's cover picture (PNG), made once from the book.
pub fn thumb_path(cache: &Path, path: &Path) -> Option<PathBuf> {
    Some(cache.join("covers").join(format!("{}.png", key(path)?)))
}

/// The book's details, from the cache when the file hasn't changed, otherwise read from the book
/// and kept. Never fails: an unreadable book has its file name as title and `ok: false`.
pub fn info(cache: &Path, path: &Path) -> Info {
    // "info-2": entries since series were added (older ones have no series and are read again).
    let entry = key(path).map(|k| cache.join("info-2").join(format!("{k}.json")));
    if let Some(known) = entry.as_ref().and_then(|e| std::fs::read_to_string(e).ok()).and_then(|t| parse(&t)) {
        return known;
    }
    let info = read(path);
    if let Some(e) = entry {
        let _ = write(&e, &json(&info, None));
    }
    info
}

fn read(path: &Path) -> Info {
    let stem = || path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match path.to_str().map(|p| Book::open_path(p, "readerbook://book")) {
        Some(Ok(b)) => {
            let own = b.meta.title.trim();
            Info {
                title: if own.is_empty() { stem() } else { own.to_string() },
                authors: b.meta.authors.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect(),
                identifier: b.meta.identifier.trim().to_string(),
                language: b.meta.language.clone(),
                cover: b.meta.cover.is_some(),
                ok: true,
                series: b.meta.series.trim().to_string(),
                series_index: b.meta.series_index,
            }
        }
        _ => Info {
            title: stem(),
            authors: Vec::new(),
            identifier: String::new(),
            language: String::new(),
            cover: false,
            ok: false,
            series: String::new(),
            series_index: None,
        },
    }
}

/// `{"title":"…","authors":["…"],"identifier":"…","language":"…","cover":true,"ok":true}`, plus
/// `"thumb":"…"` for the apps.
fn json(info: &Info, thumb: Option<&Path>) -> String {
    let mut out = String::from("{\"title\":");
    crate::json::string(&mut out, &info.title);
    out.push_str(",\"authors\":[");
    for (i, a) in info.authors.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        crate::json::string(&mut out, a);
    }
    out.push_str("],\"identifier\":");
    crate::json::string(&mut out, &info.identifier);
    out.push_str(",\"language\":");
    crate::json::string(&mut out, &info.language);
    out.push_str(&format!(",\"cover\":{},\"ok\":{}", info.cover, info.ok));
    out.push_str(",\"series\":");
    crate::json::string(&mut out, &info.series);
    match info.series_index {
        Some(i) if i.is_finite() => out.push_str(&format!(",\"seriesIndex\":{i}")),
        _ => out.push_str(",\"seriesIndex\":null"),
    }
    // For sorting by author: family name first ("pratchett terry").
    out.push_str(",\"authorSort\":");
    crate::json::string(&mut out, &info.authors.first().map(|a| crate::series::author_sort(a)).unwrap_or_default());
    if let Some(t) = thumb {
        out.push_str(",\"thumb\":");
        crate::json::string(&mut out, &t.to_string_lossy());
    }
    out.push('}');
    out
}

fn parse(text: &str) -> Option<Info> {
    let v = crate::json::parse(text)?;
    let flag = |k| v.get(k) == Some(&crate::json::Value::Bool(true));
    let authors = match v.get("authors")? {
        crate::json::Value::Arr(a) => a.iter().filter_map(|x| if let crate::json::Value::Str(s) = x { Some(s.clone()) } else { None }).collect(),
        _ => return None,
    };
    Some(Info {
        title: v.str("title")?.to_string(),
        authors,
        identifier: v.str("identifier")?.to_string(),
        language: v.str("language")?.to_string(),
        cover: flag("cover"),
        ok: flag("ok"),
        series: v.str("series").unwrap_or("").to_string(),
        series_index: match v.get("seriesIndex") {
            Some(crate::json::Value::Num(n)) if n.is_finite() => Some(*n),
            _ => None,
        },
    })
}

/// A new file next to the entry, then renamed over it, so a crash never leaves half an entry.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// For the apps: the details as JSON, with where to keep the cover picture.
pub fn info_json(cache: &Path, path: &Path) -> String {
    let info = info(cache, path);
    json(&info, thumb_path(cache, path).as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_are_kept_and_follow_changes() {
        let d = std::env::temp_dir().join(format!("ur-shelf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let cache = d.join("cache");
        // Not a book: the file name, not opened again.
        let bad = d.join("Broken Book.epub");
        std::fs::write(&bad, b"not a zip").unwrap();
        let first = info(&cache, &bad);
        assert_eq!((first.title.as_str(), first.ok), ("Broken Book", false));
        assert_eq!(std::fs::read_dir(cache.join("info-2")).unwrap().count(), 1);
        // A kept entry is used as it is (here: edited by hand to show it isn't read again).
        let entry = std::fs::read_dir(cache.join("info-2")).unwrap().next().unwrap().unwrap().path();
        std::fs::write(&entry, json(&Info { title: "Kept".into(), ..first.clone() }, None)).unwrap();
        assert_eq!(info(&cache, &bad).title, "Kept");
        // A changed file is read again.
        std::fs::write(&bad, b"still not a zip, but longer").unwrap();
        assert_eq!(info(&cache, &bad).title, "Broken Book");
        // A damaged entry is read again, not trusted.
        for e in std::fs::read_dir(cache.join("info-2")).unwrap() {
            std::fs::write(e.unwrap().path(), "{\"title\":").unwrap();
        }
        assert_eq!(info(&cache, &bad).title, "Broken Book");
        // The JSON for apps round-trips, with odd characters.
        let odd = Info { title: "A \"quoted\"\ntitle".into(), authors: vec!["Ann".into(), "Bo".into()], identifier: "urn:x".into(), language: "de".into(), cover: true, ok: true, series: "The \"Odd\" Saga".into(), series_index: Some(2.5) };
        assert_eq!(parse(&json(&odd, Some(Path::new("/c/x.png")))), Some(odd));
        let text = info_json(&cache, &bad);
        assert!(text.contains("\"thumb\":") && text.ends_with(".png\"}"), "{text}");
        assert!(thumb_path(&cache, &d.join("missing.epub")).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
