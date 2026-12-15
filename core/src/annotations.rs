//! Highlights, notes and bookmarks. See `docs/ANNOTATIONS.md`.
//!
//! Everything lives in the sync session's key-value store, one key per field, so two devices
//! changing different fields of the same highlight (one the colour, one the note) both keep
//! their change:
//!
//! - `ann/<book>/<id>/at` = `<spine> <start> <end> <progression>`: the chapter (spine index),
//!   the start and end of the marked text in that chapter, counted in UTF-16 units over the text
//!   under `<body>` (so fonts, screen sizes and themes never move it), and how far through the
//!   chapter it starts (0 to 1, for sorting and jumping).
//! - `…/quote` = the marked text (at most 2000 characters), `…/context` = up to 32 characters
//!   before and after it, separated by a line break. When the book file changes, the reader
//!   script finds the quote again with these.
//! - `…/color` = one of [`COLORS`], `…/note` = the person's note (at most 10 000 characters),
//!   `…/kind` = `bookmark` for a bookmark (absent: a highlight), `…/made` = when (ms).
//! - `…/deleted` = when it was deleted (ms); `…/edited` = when the colour or note last changed.
//!   An edit made after a delete on another device wins (the highlight comes back); deleted
//!   ones stay in "Recently deleted" for 30 days.
//!
//! `<book>` is the same key as in `pos/<book>` and may contain `/`; `<id>` never does.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::epub::{Metadata, TocEntry};
use crate::json::{self, Value, quote, string};
use crate::sync::session::Session;

/// The highlight colours, in the order the reader shows them. Named, so each app and theme can
/// draw them in its own shades.
pub const COLORS: [&str; 6] = ["yellow", "green", "blue", "pink", "purple", "orange"];
const MAX_QUOTE: usize = 2000;
const MAX_NOTE: usize = 10_000;
const MAX_CONTEXT: usize = 32;
/// Deleted highlights can be brought back for this long.
pub const KEEP_DELETED_MS: u64 = 30 * 24 * 3600 * 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub id: String,
    pub spine: u32,
    pub start: u64,
    pub end: u64,
    pub progression: f64,
    pub quote: String,
    pub before: String,
    pub after: String,
    pub color: String,
    pub note: String,
    pub bookmark: bool,
    pub made: u64,
    /// When it was deleted, if it is.
    pub deleted: Option<u64>,
}

/// A new highlight or bookmark, as the reader script describes it.
#[derive(Clone, Debug, Default)]
pub struct New {
    pub spine: u32,
    pub start: u64,
    pub end: u64,
    pub progression: f64,
    pub quote: String,
    pub before: String,
    pub after: String,
    pub color: String,
    pub note: String,
    pub bookmark: bool,
}

fn prefix(book: &str) -> String {
    format!("ann/{book}/")
}

fn key(book: &str, id: &str, field: &str) -> String {
    format!("ann/{book}/{id}/{field}")
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn cut_end(s: &str, max: usize) -> String {
    let n = s.chars().count();
    s.chars().skip(n.saturating_sub(max)).collect()
}

fn color(c: &str) -> &'static str {
    COLORS.iter().find(|k| **k == c).copied().unwrap_or(COLORS[0])
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A new id: the time in hex (so ids sort by age), part of the device id, and a counter, so two
/// devices or two quick taps never make the same one.
fn new_id(session: &Session, now: u64) -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let device: String = session.device().chars().filter(char::is_ascii_hexdigit).take(8).collect();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed) & 0xffff;
    format!("{now:012x}{device}{n:04x}")
}

fn parse_at(v: &str) -> Option<(u32, u64, u64, f64)> {
    let mut f = v.split(' ');
    let spine = f.next()?.parse().ok()?;
    let start = f.next()?.parse().ok()?;
    let end: u64 = f.next()?.parse().ok()?;
    let p: f64 = f.next()?.parse().ok()?;
    (end >= start && p.is_finite()).then_some((spine, start, end, p.clamp(0.0, 1.0)))
}

fn at_value(spine: u32, start: u64, end: u64, progression: f64) -> String {
    format!("{spine} {start} {end} {:.5}", progression.clamp(0.0, 1.0))
}

/// Every highlight and bookmark of `book`, deleted ones included, in reading order.
pub fn list(session: &Session, book: &str) -> Vec<Annotation> {
    let pre = prefix(book);
    let mut fields: BTreeMap<String, HashMap<String, String>> = BTreeMap::new();
    for (k, v) in session.values_with_prefix(&pre) {
        // `<id>/<field>`; more slashes means another book whose key starts like this one's.
        let Some((id, field)) = k[pre.len()..].split_once('/') else { continue };
        if field.contains('/') || !valid_id(id) {
            continue;
        }
        fields.entry(id.to_string()).or_default().insert(field.to_string(), v);
    }
    let mut out: Vec<Annotation> = fields
        .into_iter()
        .filter_map(|(id, f)| {
            let (spine, start, end, progression) = parse_at(f.get("at")?)?;
            let (before, after) = f.get("context").and_then(|c| c.split_once('\n')).unwrap_or(("", ""));
            let num = |name: &str| f.get(name).and_then(|v| v.parse::<u64>().ok());
            let deleted = num("deleted").filter(|d| num("edited").is_none_or(|e| e <= *d));
            Some(Annotation {
                spine,
                start,
                end,
                progression,
                quote: f.get("quote").cloned().unwrap_or_default(),
                before: before.to_string(),
                after: after.to_string(),
                color: color(f.get("color").map_or("", String::as_str)).to_string(),
                note: f.get("note").cloned().unwrap_or_default(),
                bookmark: f.get("kind").map(String::as_str) == Some("bookmark"),
                made: num("made").unwrap_or(0),
                deleted,
                id,
            })
        })
        .collect();
    out.sort_by(|a, b| (a.spine, a.start, &a.id).cmp(&(b.spine, b.start, &b.id)));
    out
}

/// Adds a highlight (or bookmark) and returns its id; `None` when there is nothing to mark.
pub fn add(session: &Session, book: &str, n: &New, now: u64) -> Option<String> {
    if !n.bookmark && (n.end <= n.start || n.quote.trim().is_empty()) {
        return None;
    }
    let id = new_id(session, now);
    let end = if n.bookmark { n.start } else { n.end };
    session.set(&key(book, &id, "at"), Some(&at_value(n.spine, n.start, end, n.progression)), now);
    session.set(&key(book, &id, "quote"), Some(&cut(&n.quote, MAX_QUOTE)), now);
    let context = format!("{}\n{}", cut_end(&n.before.replace('\n', " "), MAX_CONTEXT), cut(&n.after.replace('\n', " "), MAX_CONTEXT));
    session.set(&key(book, &id, "context"), Some(&context), now);
    if n.bookmark {
        session.set(&key(book, &id, "kind"), Some("bookmark"), now);
    } else {
        session.set(&key(book, &id, "color"), Some(color(&n.color)), now);
    }
    if !n.note.trim().is_empty() {
        session.set(&key(book, &id, "note"), Some(&cut(&n.note, MAX_NOTE)), now);
    }
    session.set(&key(book, &id, "made"), Some(&now.to_string()), now);
    Some(id)
}

fn exists(session: &Session, book: &str, id: &str) -> bool {
    valid_id(id) && session.get(&key(book, id, "at")).is_some()
}

pub fn set_color(session: &Session, book: &str, id: &str, c: &str, now: u64) {
    if exists(session, book, id) {
        session.set(&key(book, id, "color"), Some(color(c)), now);
        session.set(&key(book, id, "edited"), Some(&now.to_string()), now);
    }
}

/// Sets the note; an empty one removes it.
pub fn set_note(session: &Session, book: &str, id: &str, note: &str, now: u64) {
    if exists(session, book, id) {
        let note = cut(note, MAX_NOTE);
        session.set(&key(book, id, "note"), (!note.trim().is_empty()).then_some(note.as_str()), now);
        session.set(&key(book, id, "edited"), Some(&now.to_string()), now);
    }
}

/// The text moved (the book file changed): keeps the highlight on the same words.
pub fn moved(session: &Session, book: &str, id: &str, start: u64, end: u64, now: u64) {
    if let Some((spine, _, _, p)) = session.get(&key(book, id, "at")).as_deref().and_then(parse_at)
        && end >= start
    {
        session.set(&key(book, id, "at"), Some(&at_value(spine, start, end, p)), now);
    }
}

pub fn delete(session: &Session, book: &str, id: &str, now: u64) {
    if exists(session, book, id) {
        session.set(&key(book, id, "deleted"), Some(&now.to_string()), now);
    }
}

pub fn restore(session: &Session, book: &str, id: &str, now: u64) {
    if exists(session, book, id) {
        session.set(&key(book, id, "deleted"), None, now);
        session.set(&key(book, id, "edited"), Some(&now.to_string()), now);
    }
}

/// Removes for good what was deleted more than [`KEEP_DELETED_MS`] ago.
pub fn purge(session: &Session, book: &str, now: u64) {
    for a in list(session, book) {
        if a.deleted.is_some_and(|d| now.saturating_sub(d) > KEEP_DELETED_MS) {
            for (k, _) in session.values_with_prefix(&format!("{}{}/", prefix(book), a.id)) {
                session.set(&k, None, now);
            }
        }
    }
}

/// Chapter titles by spine index, from the contents. Files the contents don't list take the
/// title of the file before them (long chapters are often split into several files).
pub fn chapter_titles(meta: &Metadata) -> Vec<String> {
    fn walk(entries: &[TocEntry], meta: &Metadata, out: &mut Vec<Option<String>>) {
        for e in entries {
            let path = e.href.split('#').next().unwrap_or("");
            if let Some(i) = meta.spine.iter().position(|s| s.href == path)
                && out[i].is_none()
                && !e.title.trim().is_empty()
            {
                out[i] = Some(e.title.trim().to_string());
            }
            walk(&e.children, meta, out);
        }
    }
    let mut found = vec![None; meta.spine.len()];
    walk(&meta.toc, meta, &mut found);
    let mut last = String::new();
    found
        .into_iter()
        .map(|t| {
            if let Some(t) = t {
                last = t;
            }
            last.clone()
        })
        .collect()
}

fn color_label(c: &str) -> String {
    let mut s = c.to_string();
    if let Some(f) = s.get_mut(0..1) {
        f.make_ascii_uppercase();
    }
    s
}

fn date(ms: u64) -> String {
    crate::reading::date_of((ms / 86_400_000) as i64)
}

/// Every highlight, note and bookmark of the book as Markdown, for copying or saving.
/// Each one carries its id in a comment, so a later export can be matched with this one.
pub fn markdown(meta: Option<&Metadata>, items: &[Annotation]) -> String {
    let titles = meta.map(chapter_titles).unwrap_or_default();
    let mut out = String::new();
    if let Some(m) = meta {
        let _ = writeln!(out, "# {}", if m.title.is_empty() { "Untitled" } else { &m.title });
        if !m.authors.is_empty() {
            let _ = writeln!(out, "\n{}", m.authors.join(", "));
        }
    } else {
        out.push_str("# Notes\n");
    }
    let mut chapter = None;
    for a in items.iter().filter(|a| a.deleted.is_none()) {
        if chapter != Some(a.spine) {
            chapter = Some(a.spine);
            let t = titles.get(a.spine as usize).filter(|t| !t.is_empty()).cloned().unwrap_or_else(|| format!("Chapter {}", a.spine + 1));
            let _ = writeln!(out, "\n## {t}");
        }
        out.push('\n');
        if a.bookmark {
            let _ = writeln!(out, "Bookmark: {}", a.quote.trim());
        } else {
            for line in a.quote.trim().lines() {
                let _ = writeln!(out, "> {line}");
            }
        }
        if !a.note.trim().is_empty() {
            let _ = writeln!(out, "\n{}", a.note.trim());
        }
        let kind = if a.bookmark { "Bookmark".to_string() } else { color_label(&a.color) };
        let _ = writeln!(out, "\n*{kind} · {}* <!-- ann:{} -->", date(a.made), a.id);
    }
    out
}

/// The chapter's name for an export.
fn chapter_name(titles: &[String], spine: u32) -> String {
    titles.get(spine as usize).filter(|t| !t.is_empty()).cloned().unwrap_or_else(|| format!("Chapter {}", spine + 1))
}

/// One CSV cell: quoted when it has to be, and never read as a formula by a spreadsheet (a cell
/// starting with `=`, `+`, `-`, `@` or a tab gets a `'` in front).
fn csv_cell(out: &mut String, s: &str) {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) {
        out.push('"');
        out.push_str(&s.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(&s);
    }
}

/// Every highlight, note and bookmark as CSV (one a row, with a header row), for spreadsheets.
/// Starts with a byte-order mark so spreadsheet apps read it as UTF-8.
pub fn csv(meta: Option<&Metadata>, items: &[Annotation]) -> String {
    let titles = meta.map(chapter_titles).unwrap_or_default();
    let book = meta.map(|m| m.title.as_str()).unwrap_or("");
    let authors = meta.map(|m| m.authors.join(", ")).unwrap_or_default();
    let mut out = String::from("\u{feff}Book,Author,Chapter,Type,Color,Quote,Note,Date,Position\r\n");
    for a in items.iter().filter(|a| a.deleted.is_none()) {
        let kind = if a.bookmark { "Bookmark" } else if a.note.trim().is_empty() { "Highlight" } else { "Note" };
        let color = if a.bookmark { String::new() } else { color_label(&a.color) };
        let position = format!("{}%", (a.progression.clamp(0.0, 1.0) * 100.0).round() as u32);
        let chapter = chapter_name(&titles, a.spine);
        let day = date(a.made);
        let cells = [book, authors.as_str(), chapter.as_str(), kind, color.as_str(), a.quote.trim(), a.note.trim(), day.as_str(), position.as_str()];
        for (i, c) in cells.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            csv_cell(&mut out, c);
        }
        out.push_str("\r\n");
    }
    out
}

/// Every highlight, note and bookmark as JSON, for other apps and scripts:
/// `{"book":{"title","authors","identifier"},"items":[{"chapter","type","color","quote","note",
/// "date","made","progression"}]}`. `progression` is how far through the chapter (0 to 1).
pub fn export_json(meta: Option<&Metadata>, items: &[Annotation]) -> String {
    let titles = meta.map(chapter_titles).unwrap_or_default();
    let mut out = String::from("{\"book\":{\"title\":");
    string(&mut out, meta.map(|m| m.title.as_str()).unwrap_or(""));
    out.push_str(",\"authors\":[");
    for (i, a) in meta.map(|m| m.authors.as_slice()).unwrap_or(&[]).iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        string(&mut out, a);
    }
    out.push_str("],\"identifier\":");
    string(&mut out, meta.map(|m| m.identifier.as_str()).unwrap_or(""));
    out.push_str("},\"items\":[");
    for (i, a) in items.iter().filter(|a| a.deleted.is_none()).enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("\n{\"chapter\":");
        string(&mut out, &chapter_name(&titles, a.spine));
        let kind = if a.bookmark { "bookmark" } else if a.note.trim().is_empty() { "highlight" } else { "note" };
        let _ = write!(out, ",\"type\":\"{kind}\",\"color\":");
        string(&mut out, if a.bookmark { "" } else { &a.color });
        out.push_str(",\"quote\":");
        string(&mut out, a.quote.trim());
        out.push_str(",\"note\":");
        string(&mut out, a.note.trim());
        let _ = write!(out, ",\"date\":\"{}\",\"made\":{},\"progression\":{:.5}}}", date(a.made), a.made, a.progression.clamp(0.0, 1.0));
    }
    out.push_str("\n]}\n");
    out
}

/// A file name for an export: the book's title (without characters file systems refuse) and
/// " - Notes" with the format's extension.
pub fn export_name(meta: Option<&Metadata>, extension: &str) -> String {
    let cleaned: String = meta
        .map(|m| m.title.trim())
        .filter(|t| !t.is_empty())
        .unwrap_or("Book")
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let title: String = joined.trim_matches('.').trim().chars().take(80).collect();
    format!("{} - Notes.{extension}", if title.trim().is_empty() { "Book" } else { title.trim() })
}

fn item_json(out: &mut String, a: &Annotation, titles: &[String]) {
    let _ = write!(out, "{{\"id\":\"{}\",\"spine\":{},\"start\":{},\"end\":{},\"progression\":{:.5},\"quote\":", a.id, a.spine, a.start, a.end, a.progression);
    string(out, &a.quote);
    out.push_str(",\"before\":");
    string(out, &a.before);
    out.push_str(",\"after\":");
    string(out, &a.after);
    let _ = write!(out, ",\"color\":\"{}\",\"note\":", a.color);
    string(out, &a.note);
    out.push_str(",\"chapter\":");
    string(out, titles.get(a.spine as usize).map_or("", String::as_str));
    let _ = write!(out, ",\"bookmark\":{},\"made\":{},\"date\":\"{}\",\"deleted\":", a.bookmark, a.made, date(a.made));
    match a.deleted {
        Some(d) => {
            let _ = write!(out, "{d}");
        }
        None => out.push_str("null"),
    }
    out.push('}');
}

/// Carries out one message from the reader script (the `annotations` message, see
/// `reader-js/reader.js`) for `book` while chapter `spine` is shown, and answers with the
/// book's annotations as JSON for `reader.annotations(…)`:
///
/// ```json
/// {"spine":3,"added":"…id…"|null,"colors":["yellow",…],"markdown":"…"|null,
///  "items":[{"id","spine","start","end","progression","quote","before","after","color",
///            "note","chapter","bookmark","made","date","deleted"}]}
/// ```
///
/// Messages: `{"op":"list"}`, `{"op":"add",start,end,progression,quote,before,after,color,note}`,
/// `{"op":"bookmark",progression,quote}`, `{"op":"color",id,color}`, `{"op":"note",id,note}`,
/// `{"op":"delete",id}`, `{"op":"restore",id}`, `{"op":"moved",id,start,end}`, `{"op":"export"}`.
pub fn apply(session: &Session, meta: Option<&Metadata>, book: &str, spine: u32, message: &str, now: u64) -> String {
    // The apps hold the position key (`pos/<book>`); annotations use the `<book>` part.
    let book = book.strip_prefix("pos/").unwrap_or(book);
    let msg = json::parse(message).unwrap_or(Value::Null);
    let op = msg.str("op").unwrap_or("list");
    let text = |k: &str| msg.str(k).unwrap_or("").to_string();
    let int = |k: &str| msg.num(k).map_or(0, |n| n.clamp(0.0, 1e12) as u64);
    let id = msg.str("id").unwrap_or("");
    let mut added = None;
    let mut export = false;
    // A file to save: Markdown, CSV or JSON (`{"op":"export","format":"csv"}`).
    let format = msg.str("format").filter(|f| matches!(*f, "markdown" | "csv" | "json"));
    match op {
        "add" | "bookmark" => {
            let n = New {
                spine,
                start: int("start"),
                end: int("end"),
                progression: msg.num("progression").unwrap_or(0.0),
                quote: text("quote"),
                before: text("before"),
                after: text("after"),
                color: text("color"),
                note: text("note"),
                bookmark: op == "bookmark",
            };
            added = add(session, book, &n, now);
        }
        "color" => set_color(session, book, id, msg.str("color").unwrap_or(""), now),
        "note" => set_note(session, book, id, msg.str("note").unwrap_or(""), now),
        "delete" => delete(session, book, id, now),
        "restore" => restore(session, book, id, now),
        "moved" => moved(session, book, id, int("start"), int("end"), now),
        "export" => export = true,
        _ => purge(session, book, now),
    }
    let items = list(session, book);
    let titles = meta.map(chapter_titles).unwrap_or_default();
    let mut out = String::with_capacity(256 + items.len() * 256);
    let _ = write!(out, "{{\"spine\":{spine},\"added\":");
    match &added {
        Some(id) => string(&mut out, id),
        None => out.push_str("null"),
    }
    out.push_str(",\"colors\":[");
    for (i, c) in COLORS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&quote(c));
    }
    out.push_str("],\"markdown\":");
    if export && format.is_none() {
        string(&mut out, &markdown(meta, &items));
    } else {
        out.push_str("null");
    }
    // `"file":{"name","mime","text"}` for the app to save.
    out.push_str(",\"file\":");
    match format.filter(|_| export) {
        Some(f) => {
            let (text, ext, mime) = match f {
                "csv" => (csv(meta, &items), "csv", "text/csv"),
                "json" => (export_json(meta, &items), "json", "application/json"),
                _ => (markdown(meta, &items), "md", "text/markdown"),
            };
            out.push_str("{\"name\":");
            string(&mut out, &export_name(meta, ext));
            let _ = write!(out, ",\"mime\":\"{mime}\",\"text\":");
            string(&mut out, &text);
            out.push('}');
        }
        None => out.push_str("null"),
    }
    out.push_str(",\"items\":[");
    for (i, a) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        item_json(&mut out, a, &titles);
    }
    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::SpineItem;
    use crate::sync::folder::FolderStore;

    const BOOK: &str = "id:http://www.gutenberg.org/84";

    fn session(dir: &std::path::Path, device: &str) -> Session {
        Session::open(dir.join(format!("{device}.state")), device).unwrap()
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("rc-ann-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn highlight(start: u64, quote: &str) -> New {
        New { spine: 2, start, end: start + quote.encode_utf16().count() as u64, progression: 0.25, quote: quote.into(), before: "It was a ".into(), after: " in November".into(), color: "green".into(), ..New::default() }
    }

    #[test]
    fn add_edit_delete_restore() {
        let d = temp("edit");
        let s = session(&d, "aaaaaaaa-0000-4000-8000-000000000001");
        let id = add(&s, BOOK, &highlight(100, "dreary night"), 1_000).unwrap();
        assert!(valid_id(&id), "{id}");
        let a = &list(&s, BOOK)[0];
        assert_eq!((a.spine, a.start, a.end, a.color.as_str(), a.quote.as_str()), (2, 100, 112, "green", "dreary night"));
        assert_eq!((a.before.as_str(), a.after.as_str()), ("It was a ", " in November"));
        set_color(&s, BOOK, &id, "purple", 2_000);
        set_note(&s, BOOK, &id, "Mood: grim.\nSecond line", 2_000);
        let a = &list(&s, BOOK)[0];
        assert_eq!((a.color.as_str(), a.note.as_str()), ("purple", "Mood: grim.\nSecond line"));
        set_color(&s, BOOK, &id, "chartreuse", 2_100);
        assert_eq!(list(&s, BOOK)[0].color, "yellow");
        set_note(&s, BOOK, &id, "  ", 2_200);
        assert_eq!(list(&s, BOOK)[0].note, "");
        delete(&s, BOOK, &id, 3_000);
        assert_eq!(list(&s, BOOK)[0].deleted, Some(3_000));
        restore(&s, BOOK, &id, 4_000);
        assert_eq!(list(&s, BOOK)[0].deleted, None);
        // Nothing to mark, unknown ids and ids with slashes do nothing.
        assert_eq!(add(&s, BOOK, &New { start: 5, end: 5, quote: "x".into(), ..New::default() }, 5_000), None);
        assert_eq!(add(&s, BOOK, &New { start: 5, end: 9, quote: " ".into(), ..New::default() }, 5_000), None);
        set_note(&s, BOOK, "nope", "x", 5_000);
        delete(&s, BOOK, "../x", 5_000);
        assert_eq!(list(&s, BOOK).len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn books_with_slashes_stay_apart() {
        let d = temp("slash");
        let s = session(&d, "aaaaaaaa-0000-4000-8000-000000000001");
        add(&s, "file:a", &highlight(1, "one"), 1).unwrap();
        add(&s, "file:a/b", &highlight(1, "two"), 2).unwrap();
        assert_eq!(list(&s, "file:a").iter().map(|a| a.quote.as_str()).collect::<Vec<_>>(), ["one"]);
        assert_eq!(list(&s, "file:a/b").iter().map(|a| a.quote.as_str()).collect::<Vec<_>>(), ["two"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sorted_in_reading_order_and_limits_kept() {
        let d = temp("order");
        let s = session(&d, "aaaaaaaa-0000-4000-8000-000000000001");
        let mut later = highlight(10, "later chapter");
        later.spine = 5;
        add(&s, BOOK, &later, 1).unwrap();
        add(&s, BOOK, &highlight(500, "second"), 2).unwrap();
        let mut long = highlight(20, &"ü".repeat(5000));
        long.before = "b".repeat(100);
        long.note = "n".repeat(20_000);
        add(&s, BOOK, &long, 3).unwrap();
        let l = list(&s, BOOK);
        assert_eq!(l.iter().map(|a| (a.spine, a.start)).collect::<Vec<_>>(), [(2, 20), (2, 500), (5, 10)]);
        assert_eq!(l[0].quote.chars().count(), MAX_QUOTE);
        assert_eq!(l[0].before.len(), MAX_CONTEXT);
        assert_eq!(l[0].note.len(), MAX_NOTE);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn two_devices_merge_by_field() {
        let d = temp("merge");
        let store = FolderStore::new(d.join("cloud"));
        let a = session(&d, "aaaaaaaa-0000-4000-8000-000000000001");
        let b = session(&d, "bbbbbbbb-0000-4000-8000-000000000002");
        let id = add(&a, BOOK, &highlight(100, "dreary night"), 1_000).unwrap();
        // Two highlights made at the same moment on two devices never share an id.
        let other = add(&b, BOOK, &highlight(300, "candle"), 1_000).unwrap();
        assert_ne!(id, other);
        assert!(a.run(&store, 1_500).is_done());
        assert!(b.run(&store, 1_600).is_done());
        assert!(a.run(&store, 1_700).is_done());
        assert_eq!(list(&a, BOOK).len(), 2);
        // A changes the colour, B writes a note on the same highlight: both stay.
        set_color(&a, BOOK, &id, "blue", 2_000);
        set_note(&b, BOOK, &id, "From the phone", 2_001);
        for (s, t) in [(&a, 3_000), (&b, 3_100), (&a, 3_200)] {
            assert!(s.run(&store, t).is_done());
        }
        for s in [&a, &b] {
            let h = list(s, BOOK).into_iter().find(|x| x.id == id).unwrap();
            assert_eq!((h.color.as_str(), h.note.as_str()), ("blue", "From the phone"));
        }
        // A deletes it, B edits the note later: the edit wins and it comes back.
        delete(&a, BOOK, &id, 4_000);
        set_note(&b, BOOK, &id, "Still want this", 4_500);
        for (s, t) in [(&a, 5_000), (&b, 5_100), (&a, 5_200)] {
            assert!(s.run(&store, t).is_done());
        }
        for s in [&a, &b] {
            let h = list(s, BOOK).into_iter().find(|x| x.id == id).unwrap();
            assert_eq!((h.deleted, h.note.as_str()), (None, "Still want this"));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn deleted_ones_go_after_thirty_days() {
        let d = temp("purge");
        let s = session(&d, "aaaaaaaa-0000-4000-8000-000000000001");
        let id = add(&s, BOOK, &highlight(1, "gone"), 1_000).unwrap();
        add(&s, BOOK, &highlight(9, "kept"), 1_000).unwrap();
        delete(&s, BOOK, &id, 2_000);
        purge(&s, BOOK, 2_000 + KEEP_DELETED_MS);
        assert_eq!(list(&s, BOOK).len(), 2);
        purge(&s, BOOK, 2_001 + KEEP_DELETED_MS);
        assert_eq!(list(&s, BOOK).iter().map(|a| a.quote.as_str()).collect::<Vec<_>>(), ["kept"]);
        assert!(s.values_with_prefix(&format!("ann/{BOOK}/{id}/")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn meta() -> Metadata {
        let spine = |h: &str| SpineItem { href: h.into(), linear: true, size: 1 };
        Metadata {
            title: "Frankenstein".into(),
            authors: vec!["Mary Shelley".into()],
            spine: vec![spine("c0.xhtml"), spine("c1.xhtml"), spine("c2.xhtml"), spine("c3.xhtml")],
            toc: vec![
                TocEntry { title: "Letter 1".into(), href: "c1.xhtml".into(), children: vec![] },
                TocEntry { title: " Chapter 5 ".into(), href: "c2.xhtml#ch5".into(), children: vec![] },
            ],
            ..Metadata::default()
        }
    }

    #[test]
    fn chapter_titles_follow_the_contents() {
        assert_eq!(chapter_titles(&meta()), ["", "Letter 1", "Chapter 5", "Chapter 5"]);
    }

    #[test]
    fn messages_from_the_reader_script() {
        let d = temp("apply");
        let s = session(&d, "aaaaaaaa-0000-4000-8000-000000000001");
        let m = meta();
        let r = apply(&s, Some(&m), BOOK, 2, r#"{"op":"add","start":100,"end":112,"progression":0.25,"quote":"dreary \"night\"","before":"a ","after":" b","color":"pink","note":""}"#, 1_000);
        let v = json::parse(&r).unwrap();
        let id = v.str("added").unwrap().to_string();
        let Some(Value::Arr(items)) = v.get("items") else { panic!("{r}") };
        assert_eq!(items[0].str("quote"), Some("dreary \"night\""));
        assert_eq!(items[0].str("chapter"), Some("Chapter 5"));
        assert_eq!(items[0].str("color"), Some("pink"));
        apply(&s, Some(&m), BOOK, 2, &format!(r#"{{"op":"note","id":"{id}","note":"Grim"}}"#), 2_000);
        apply(&s, Some(&m), BOOK, 3, r#"{"op":"bookmark","progression":0.5,"quote":"Page text"}"#, 3_000);
        let r = apply(&s, Some(&m), BOOK, 3, r#"{"op":"export"}"#, 4_000);
        let md = json::parse(&r).unwrap().str("markdown").unwrap().to_string();
        assert!(md.starts_with("# Frankenstein\n\nMary Shelley\n\n## Chapter 5\n\n> dreary \"night\"\n\nGrim\n\n*Pink · 1970-01-01* <!-- ann:"), "{md}");
        assert!(md.contains("Bookmark: Page text"), "{md}");
        // Files to save: CSV for spreadsheets, JSON for other apps, Markdown.
        let file = |format: &str| {
            let v = json::parse(&apply(&s, Some(&m), BOOK, 3, &format!(r#"{{"op":"export","format":"{format}"}}"#), 4_500)).unwrap();
            assert_eq!(v.get("markdown"), Some(&Value::Null), "copying is separate");
            let f = v.get("file").unwrap().clone();
            (f.str("name").unwrap().to_string(), f.str("mime").unwrap().to_string(), f.str("text").unwrap().to_string())
        };
        let (name, mime, text) = file("csv");
        assert_eq!((name.as_str(), mime.as_str()), ("Frankenstein - Notes.csv", "text/csv"));
        let rows: Vec<&str> = text.trim_start_matches('\u{feff}').split("\r\n").collect();
        assert_eq!(rows[0], "Book,Author,Chapter,Type,Color,Quote,Note,Date,Position");
        assert_eq!(rows[1], r#"Frankenstein,Mary Shelley,Chapter 5,Note,Pink,"dreary ""night""",Grim,1970-01-01,25%"#);
        assert!(rows[2].contains(",Bookmark,,Page text,,"), "{}", rows[2]);
        let (name, _, text) = file("json");
        assert_eq!(name, "Frankenstein - Notes.json");
        let v = json::parse(&text).unwrap();
        assert_eq!(v.get("book").unwrap().str("title"), Some("Frankenstein"));
        let Some(Value::Arr(rows)) = v.get("items") else { panic!("{text}") };
        assert_eq!((rows[0].str("type"), rows[0].str("note"), rows[0].str("color")), (Some("note"), Some("Grim"), Some("pink")));
        assert_eq!(rows[1].str("type"), Some("bookmark"));
        assert!(file("markdown").2.starts_with("# Frankenstein"));
        // An unknown format saves nothing.
        let v = json::parse(&apply(&s, Some(&m), BOOK, 3, r#"{"op":"export","format":"exe"}"#, 4_600)).unwrap();
        assert_eq!(v.get("file"), Some(&Value::Null));
        // Rubbish is answered with the list and changes nothing.
        for bad in ["", "{", r#"{"op":"delete","id":"x/y"}"#, r#"{"op":"add","start":-5,"end":1e99}"#] {
            let v = json::parse(&apply(&s, Some(&m), BOOK, 2, bad, 5_000)).unwrap();
            let Some(Value::Arr(items)) = v.get("items") else { panic!() };
            assert_eq!(items.len(), 2, "{bad}");
        }
        // The position key works as well as the bare book key.
        apply(&s, None, &format!("pos/{BOOK}"), 2, &format!(r#"{{"op":"moved","id":"{id}","start":140,"end":152}}"#), 6_000);
        let a = list(&s, BOOK).into_iter().find(|a| a.id == id).unwrap();
        assert_eq!((a.spine, a.start, a.end), (2, 140, 152));
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod export_tests {
    use super::*;

    #[test]
    fn spreadsheet_cells_are_never_formulas() {
        let mut out = String::new();
        for c in ["=HYPERLINK(\"x\")", "+1", "-2", "@SUM(A1)", "plain", "a,b", "line\nbreak"] {
            csv_cell(&mut out, c);
            out.push('|');
        }
        assert_eq!(out, "\"'=HYPERLINK(\"\"x\"\")\"|'+1|'-2|'@SUM(A1)|plain|\"a,b\"|\"line\nbreak\"|");
    }

    #[test]
    fn export_names_are_safe_file_names() {
        let m = |t: &str| Metadata { title: t.into(), ..Metadata::default() };
        assert_eq!(export_name(Some(&m("Frankenstein")), "md"), "Frankenstein - Notes.md");
        assert_eq!(export_name(Some(&m("What? A/B: \"C\"")), "csv"), "What A B C - Notes.csv");
        assert_eq!(export_name(Some(&m("  ..  ")), "json"), "Book - Notes.json");
        assert_eq!(export_name(None, "md"), "Book - Notes.md");
        assert_eq!(export_name(Some(&m(&"x".repeat(300))), "md").len(), 80 + " - Notes.md".len());
    }
}
