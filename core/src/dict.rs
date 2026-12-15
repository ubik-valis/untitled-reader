//! Dictionaries the person adds (StarDict format), for looking up a word where the system has
//! no dictionary (Windows, Linux, Android). See `docs/DICTIONARIES.md`.
//!
//! A StarDict dictionary is three files with one name: `.ifo` (a short text header), `.idx`
//! (the headwords, sorted, each with where its entry starts in the `.dict` file and how long it
//! is) and `.dict` (the entries), often compressed as `.idx.gz` and `.dict.dz`. An optional
//! `.syn` lists other spellings. They usually come in a `.zip` or `.tar.gz`.
//!
//! [`install`] unpacks them into `<dir>/<id>/` as `dict.ifo`, `dict.idx`, `dict.dict` (and
//! `dict.syn`), uncompressed, so a lookup only reads the entries it needs. Nothing is sent
//! anywhere and nothing is bundled: which dictionaries to use is up to the person.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use crate::json::{quote, string};

/// Largest file accepted from a dictionary, after unpacking (the biggest common ones are
/// a few hundred MB).
const MAX_FILE: u64 = 1 << 30;
/// Longest word looked up, in characters.
const MAX_WORD: usize = 64;
/// Entries shown per dictionary, and characters per entry.
const MAX_HITS: usize = 5;
const MAX_TEXT: usize = 20_000;

/// One installed dictionary.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// The folder name under the dictionaries folder.
    pub id: String,
    /// The dictionary's own name (`bookname`).
    pub name: String,
    pub words: u64,
}

/// A dictionary ready for lookups: the headword index in memory, the entries read on demand.
struct Loaded {
    name: String,
    /// `sametypesequence`: the entry's parts and their types when every entry has the same
    /// ones; empty when each entry says its own.
    types: Vec<u8>,
    idx: Vec<u8>,
    /// Where each headword starts in `idx`, in ASCII-case-insensitive order.
    words: Vec<u32>,
    wide: bool,
    /// Other spellings: where each starts in `syn`, sorted the same way, and the bytes.
    syn: Vec<u8>,
    syns: Vec<u32>,
    dict: PathBuf,
}

// ---- Reading the files ----

/// The `.ifo` header's keys and values, or `None` when it isn't one.
fn ifo(text: &str) -> Option<HashMap<String, String>> {
    let mut lines = text.lines();
    if !lines.next()?.trim_start_matches('\u{feff}').trim().starts_with("StarDict's dict ifo file") {
        return None;
    }
    Some(
        lines
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect(),
    )
}

/// The headword (bytes without its trailing NUL) at `at` in an index.
fn word_at(bytes: &[u8], at: u32) -> &[u8] {
    let rest = &bytes[at as usize..];
    &rest[..rest.iter().position(|&b| b == 0).unwrap_or(rest.len())]
}

/// StarDict's order: ASCII letters compared without case (as `g_ascii_strcasecmp`).
fn ascii_cmp(a: &[u8], b: &[u8]) -> Ordering {
    a.iter().map(u8::to_ascii_lowercase).cmp(b.iter().map(u8::to_ascii_lowercase))
}

/// Starts of the records in an index of NUL-terminated words, each followed by `tail` bytes.
/// `None` if the file is cut short or has more than `limit` records.
fn records(bytes: &[u8], tail: usize, limit: usize) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let end = i + bytes[i..].iter().position(|&b| b == 0)?;
        if end + 1 + tail > bytes.len() || out.len() >= limit || i > u32::MAX as usize {
            return None;
        }
        out.push(i as u32);
        i = end + 1 + tail;
    }
    Some(out)
}

/// Sorts record starts in StarDict order (most files are sorted already; this keeps a lookup
/// right when one isn't).
fn sort_records(bytes: &[u8], starts: &mut [u32]) {
    if starts.windows(2).any(|w| ascii_cmp(word_at(bytes, w[0]), word_at(bytes, w[1])) == Ordering::Greater) {
        starts.sort_by(|&a, &b| ascii_cmp(word_at(bytes, a), word_at(bytes, b)));
    }
}

fn load(folder: &Path) -> Option<Loaded> {
    let head = ifo(&fs::read_to_string(folder.join("dict.ifo")).ok()?)?;
    let wide = head.get("idxoffsetbits").map(String::as_str) == Some("64");
    let idx = fs::read(folder.join("dict.idx")).ok()?;
    let mut words = records(&idx, if wide { 12 } else { 8 }, 50_000_000)?;
    sort_records(&idx, &mut words);
    let syn = fs::read(folder.join("dict.syn")).unwrap_or_default();
    let mut syns = records(&syn, 4, 50_000_000).unwrap_or_default();
    sort_records(&syn, &mut syns);
    // An entry's index in the `.idx` file is its place in file order, which `words` may not keep.
    Some(Loaded {
        name: head.get("bookname").cloned().unwrap_or_default(),
        types: head.get("sametypesequence").map(|s| s.as_bytes().to_vec()).unwrap_or_default(),
        idx,
        words,
        wide,
        syn,
        syns,
        dict: folder.join("dict.dict"),
    })
}

/// Dictionaries loaded so far, by folder, with the `.idx` file's change time.
type Cache = Mutex<HashMap<PathBuf, (SystemTime, Arc<Loaded>)>>;

fn loaded(folder: &Path) -> Option<Arc<Loaded>> {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let stamp = fs::metadata(folder.join("dict.idx")).and_then(|m| m.modified()).ok()?;
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, d)) = cache.get(folder)
        && *t == stamp
    {
        return Some(d.clone());
    }
    let d = Arc::new(load(folder)?);
    cache.insert(folder.to_path_buf(), (stamp, d.clone()));
    Some(d)
}

impl Loaded {
    /// The entry (offset, size) of the headword record starting at `at`.
    fn entry(&self, at: u32) -> (u64, u32) {
        let p = at as usize + word_at(&self.idx, at).len() + 1;
        let b = &self.idx[p..];
        if self.wide {
            (u64::from_be_bytes(b[..8].try_into().unwrap()), u32::from_be_bytes(b[8..12].try_into().unwrap()))
        } else {
            (u32::from_be_bytes(b[..4].try_into().unwrap()) as u64, u32::from_be_bytes(b[4..8].try_into().unwrap()))
        }
    }

    /// The records in `starts` (sorted) whose word matches `word` ignoring ASCII case.
    fn range(bytes: &[u8], starts: &[u32], word: &[u8]) -> std::ops::Range<usize> {
        let lo = starts.partition_point(|&s| ascii_cmp(word_at(bytes, s), word) == Ordering::Less);
        let hi = starts.partition_point(|&s| ascii_cmp(word_at(bytes, s), word) != Ordering::Greater);
        lo..hi.max(lo)
    }

    /// Headword record starts for `word`: exact matches first, then other casings, then the
    /// words `word` is another spelling of.
    fn find(&self, word: &str) -> Vec<u32> {
        let lower = word.to_lowercase();
        let mut exact = Vec::new();
        let mut other = Vec::new();
        for &s in &self.words[Self::range(&self.idx, &self.words, word.as_bytes())] {
            let w = String::from_utf8_lossy(word_at(&self.idx, s));
            if w == word {
                exact.push(s);
            } else if w.to_lowercase() == lower {
                other.push(s);
            }
        }
        exact.append(&mut other);
        if !self.syn.is_empty() {
            // Other spellings point at a headword by its place in the `.idx` file.
            let mut by_place: Option<Vec<u32>> = None;
            for &s in &self.syns[Self::range(&self.syn, &self.syns, word.as_bytes())] {
                if String::from_utf8_lossy(word_at(&self.syn, s)).to_lowercase() != lower {
                    continue;
                }
                let p = s as usize + word_at(&self.syn, s).len() + 1;
                let n = u32::from_be_bytes(self.syn[p..p + 4].try_into().unwrap()) as usize;
                let places = by_place.get_or_insert_with(|| {
                    let mut v = self.words.clone();
                    v.sort_unstable();
                    v
                });
                if let Some(&w) = places.get(n)
                    && !exact.contains(&w)
                {
                    exact.push(w);
                }
            }
        }
        exact
    }

    /// The entry's text: its text parts as plain text, markup removed.
    fn text(&self, file: &mut fs::File, at: u32) -> Option<(String, String)> {
        let (offset, size) = self.entry(at);
        if size as u64 > MAX_FILE {
            return None;
        }
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut data = vec![0u8; size as usize];
        file.read_exact(&mut data).ok()?;
        let word = String::from_utf8_lossy(word_at(&self.idx, at)).into_owned();
        Some((word, entry_text(&self.types, &data)))
    }
}

/// The text parts of an entry. With `types` (the dictionary's `sametypesequence`) the parts
/// come without their type letters; the last part runs to the end. Lower-case types are text
/// ending in NUL; upper-case ones are binary (sound, pictures) with a 4-byte size, and skipped.
fn entry_text(types: &[u8], data: &[u8]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut n = 0usize;
    while i < data.len() {
        let t = if types.is_empty() {
            let t = data[i];
            i += 1;
            t
        } else if n < types.len() {
            types[n]
        } else {
            break;
        };
        n += 1;
        let last = !types.is_empty() && n == types.len();
        let (body, next) = if t.is_ascii_lowercase() {
            let end = if last { data.len() } else { i + data[i..].iter().position(|&b| b == 0).unwrap_or(data.len() - i) };
            (&data[i..end], end + 1)
        } else if last {
            (&data[i..i], data.len())
        } else {
            let Some(len) = data.get(i..i + 4) else { break };
            let len = u32::from_be_bytes(len.try_into().unwrap()) as usize;
            (&data[i..i], i + 4 + len)
        };
        if t.is_ascii_lowercase() && t != b'r' {
            let s = String::from_utf8_lossy(body);
            let s = if matches!(t, b'h' | b'g' | b'x' | b'k') { plain(&s) } else { s.trim().to_string() };
            if !s.is_empty() {
                parts.push(if matches!(t, b't' | b'y') { format!("/{s}/") } else { s });
            }
        }
        i = next;
    }
    let mut text = parts.join("\n\n");
    if text.chars().count() > MAX_TEXT {
        text = text.chars().take(MAX_TEXT).collect::<String>() + "…";
    }
    text
}

/// Markup (HTML, Pango, XDXF) as plain text: tags dropped, line-making tags turned into line
/// breaks, entities decoded. The page shows the result as text, never as markup.
pub fn plain(markup: &str) -> String {
    let mut out = String::new();
    let mut rest = markup;
    while let Some(lt) = rest.find('<') {
        out.push_str(&decode(&rest[..lt]));
        let Some(gt) = rest[lt..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[lt + 1..lt + gt].trim_start_matches('/').to_ascii_lowercase();
        let name: String = tag.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if matches!(name.as_str(), "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "blockquote" | "def" | "ex") && !out.ends_with('\n') {
            out.push('\n');
        }
        if name == "li" && !rest[lt + 1..].starts_with('/') {
            out.push_str("• ");
        }
        rest = &rest[lt + gt + 1..];
        // Scripts and styles say nothing to a reader.
        for skip in ["script", "style"] {
            if name == skip
                && let Some(end) = rest.to_ascii_lowercase().find(&format!("</{skip}"))
            {
                rest = &rest[end..];
            }
        }
    }
    out.push_str(&decode(rest));
    let lines: Vec<String> = out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let mut text = String::new();
    for l in lines {
        if l.is_empty() {
            if !text.is_empty() && !text.ends_with("\n\n") {
                text.push('\n');
            }
            continue;
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&l);
    }
    text.trim().to_string()
}

fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('&') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        let end = after.find(';').filter(|&e| e <= 10);
        let ch = end.and_then(|e| match &after[..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &after[e + 1..];
            }
            _ => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

// ---- Looking up ----

/// The word as it is looked up: surrounding punctuation and spaces removed, at most
/// [`MAX_WORD`] characters.
pub fn clean(word: &str) -> String {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric());
    w.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_WORD).collect()
}

/// Forms to try when a word isn't found as written: "Cats" → "Cats", "cats", "Cats" with a
/// capital, then (for English-looking words) "cat", and the like. A small guess, not grammar.
fn forms(word: &str) -> Vec<String> {
    let mut out = vec![word.to_string()];
    let mut push = |w: String| {
        if !w.is_empty() && !out.contains(&w) {
            out.push(w);
        }
    };
    let lower = word.to_lowercase();
    push(lower.clone());
    let mut c = lower.chars();
    if let Some(f) = c.next() {
        push(f.to_uppercase().collect::<String>() + c.as_str());
    }
    let w = lower.replace('’', "'");
    let w = w.strip_suffix("'s").unwrap_or(&w).to_string();
    push(w.clone());
    if w.chars().count() > 3 && w.chars().all(|c| c.is_ascii_alphabetic()) {
        let stem = |s: &str| w.strip_suffix(s).map(str::to_string);
        let doubled = |s: String| {
            let b = s.as_bytes();
            if b.len() > 2 && b[b.len() - 1] == b[b.len() - 2] && !b"aeiouls".contains(&b[b.len() - 1]) {
                Some(s[..s.len() - 1].to_string())
            } else {
                None
            }
        };
        for f in [
            stem("ies").map(|s| s + "y"),
            stem("es"),
            stem("s").filter(|s| !s.ends_with('s')),
            stem("ied").map(|s| s + "y"),
            stem("ed").and_then(doubled),
            stem("ed").map(|s| s + "e"),
            stem("ed"),
            stem("d"),
            stem("ing").and_then(doubled),
            stem("ing").map(|s| s + "e"),
            stem("ing"),
            stem("ily").map(|s| s + "y"),
            stem("ly"),
            stem("ier").map(|s| s + "y"),
            stem("iest").map(|s| s + "y"),
            stem("er"),
            stem("est"),
        ]
        .into_iter()
        .flatten()
        {
            if f.len() > 1 {
                push(f);
            }
        }
    }
    out
}

/// The installed dictionaries, by name.
pub fn list(dir: &Path) -> Vec<Info> {
    let mut out: Vec<Info> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let head = ifo(&fs::read_to_string(e.path().join("dict.ifo")).ok()?)?;
            Some(Info {
                id: e.file_name().to_string_lossy().into_owned(),
                name: head.get("bookname").cloned().filter(|n| !n.is_empty()).unwrap_or_else(|| e.file_name().to_string_lossy().into_owned()),
                words: head.get("wordcount").and_then(|n| n.parse().ok()).unwrap_or(0),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    out
}

/// Looks `word` up in every installed dictionary, for the page's `reader.lookupResults`:
/// `{"word","results":[{"dictionary","word","text"}],"dictionaries":[{"id","name","words"}]}`.
pub fn lookup_json(dir: &Path, word: &str) -> String {
    let word = clean(word);
    let dicts = list(dir);
    let mut out = String::from("{\"word\":");
    string(&mut out, &word);
    out.push_str(",\"results\":[");
    let mut first = true;
    if !word.is_empty() {
        for info in &dicts {
            let Some(d) = loaded(&dir.join(&info.id)) else { continue };
            let Ok(mut file) = fs::File::open(&d.dict) else { continue };
            let mut found = Vec::new();
            for f in forms(&word) {
                found = d.find(&f);
                if !found.is_empty() {
                    break;
                }
            }
            for at in found.into_iter().take(MAX_HITS) {
                let Some((head, text)) = d.text(&mut file, at) else { continue };
                if text.is_empty() {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str("{\"dictionary\":");
                string(&mut out, if d.name.is_empty() { &info.name } else { &d.name });
                out.push_str(",\"word\":");
                string(&mut out, &head);
                out.push_str(",\"text\":");
                string(&mut out, &text);
                out.push('}');
            }
        }
    }
    out.push_str("],\"dictionaries\":");
    list_json_of(&mut out, &dicts);
    out.push('}');
    out
}

fn list_json_of(out: &mut String, dicts: &[Info]) {
    out.push('[');
    for (i, d) in dicts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"id\":{},\"name\":", quote(&d.id));
        string(out, &d.name);
        let _ = write!(out, ",\"words\":{}}}", d.words);
    }
    out.push(']');
}

/// The installed dictionaries as JSON: `[{"id","name","words"}]`.
pub fn list_json(dir: &Path) -> String {
    let mut out = String::new();
    list_json_of(&mut out, &list(dir));
    out
}

/// Removes an installed dictionary. Refuses ids that aren't a plain folder name.
pub fn remove(dir: &Path, id: &str) -> bool {
    if !safe_id(id) {
        return false;
    }
    let folder = dir.join(id);
    folder.join("dict.ifo").is_file() && fs::remove_dir_all(folder).is_ok()
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !id.starts_with('-')
}

// ---- Adding ----

/// What [`install`] did with each file it was given.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// Names of the dictionaries added (or updated).
    pub added: Vec<String>,
    /// File name and the reason, for each file that gave no dictionary.
    pub failed: Vec<(String, String)>,
}

impl Report {
    pub fn json(&self) -> String {
        let mut out = String::from("{\"added\":[");
        for (i, a) in self.added.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            string(&mut out, a);
        }
        out.push_str("],\"failed\":[");
        for (i, (f, why)) in self.failed.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"file\":");
            string(&mut out, f);
            out.push_str(",\"reason\":");
            string(&mut out, why);
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

/// A dictionary's file kinds.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Part {
    Ifo,
    Idx,
    Dict,
    Syn,
}

/// The part and the dictionary's name (the file name without its extensions), and whether it
/// is gzip-compressed.
fn part_of(name: &str) -> Option<(String, Part, bool)> {
    let lower = name.to_ascii_lowercase();
    for (ext, part, gz) in [
        (".ifo", Part::Ifo, false),
        (".idx.gz", Part::Idx, true),
        (".idx", Part::Idx, false),
        (".dict.dz", Part::Dict, true),
        (".dict.gz", Part::Dict, true),
        (".dict", Part::Dict, false),
        (".syn.dz", Part::Syn, true),
        (".syn.gz", Part::Syn, true),
        (".syn", Part::Syn, false),
    ] {
        if lower.ends_with(ext) {
            return Some((name[..name.len() - ext.len()].to_string(), part, gz));
        }
    }
    None
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Unpacks gzip data, at most [`MAX_FILE`] bytes.
fn gunzip(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(data)
        .take(MAX_FILE + 1)
        .read_to_end(&mut out)
        .map_err(|_| "The file is damaged (it couldn't be unpacked).".to_string())?;
    if out.len() as u64 > MAX_FILE {
        return Err("The file is too large.".into());
    }
    Ok(out)
}

/// The files in a tar archive: (name, contents). Only plain files.
fn untar(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut long_name: Option<String> = None;
    while i + 512 <= data.len() {
        let h = &data[i..i + 512];
        if h.iter().all(|&b| b == 0) {
            break;
        }
        let field = |a: usize, b: usize| String::from_utf8_lossy(&h[a..b]).trim_end_matches('\0').to_string();
        let size_text = field(124, 136);
        let size = u64::from_str_radix(size_text.trim(), 8).map_err(|_| "This isn't a tar archive.".to_string())?;
        if size > MAX_FILE {
            return Err("A file in the archive is too large.".into());
        }
        let start = i + 512;
        let end = start.checked_add(size as usize).filter(|&e| e <= data.len()).ok_or("The archive is cut short.")?;
        let kind = h[156];
        let mut name = field(0, 100);
        if &h[257..262] == b"ustar" {
            let prefix = field(345, 500);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        match kind {
            b'L' => long_name = Some(String::from_utf8_lossy(&data[start..end]).trim_end_matches('\0').to_string()),
            b'0' | 0 => out.push((long_name.take().unwrap_or(name), data[start..end].to_vec())),
            _ => long_name = None,
        }
        i = start + (size as usize).div_ceil(512) * 512;
    }
    Ok(out)
}

/// Adds the dictionaries in `paths` to `dir`: StarDict files (`.ifo`, `.idx`, `.dict`, `.syn`,
/// compressed or not, all of one dictionary picked together), or a `.zip`, `.tar.gz`, `.tgz`
/// or `.tar` holding them. A dictionary added again replaces the old copy.
pub fn install(dir: &Path, paths: &[PathBuf]) -> Report {
    let mut report = Report::default();
    // name → part → (bytes, compressed, where it came from)
    type Parts = HashMap<Part, (Vec<u8>, bool, String)>;
    let mut found: HashMap<String, Parts> = HashMap::new();
    let take = |file: &str, name: &str, data: Vec<u8>, found: &mut HashMap<String, Parts>| -> bool {
        let Some((stem, part, gz)) = part_of(base_name(name)) else { return false };
        found.entry(stem).or_default().insert(part, (data, gz, file.to_string()));
        true
    };
    for path in paths {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let lower = file.to_ascii_lowercase();
        let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if size > MAX_FILE {
            report.failed.push((file, "The file is too large.".into()));
            continue;
        }
        let Ok(data) = fs::read(path) else {
            report.failed.push((file, "The file couldn't be read.".into()));
            continue;
        };
        let members: Result<Vec<(String, Vec<u8>)>, String> = if lower.ends_with(".zip") {
            unzip(&data)
        } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            gunzip(&data).and_then(|t| untar(&t))
        } else if lower.ends_with(".tar") {
            untar(&data)
        } else if lower.ends_with(".tar.bz2") || lower.ends_with(".tar.xz") || lower.ends_with(".7z") || lower.ends_with(".rar") {
            Err("This kind of archive can't be opened here. Unpack it first and add the files inside, or use a .zip or .tar.gz.".into())
        } else if part_of(&file).is_some() {
            take(&file, &file, data, &mut found);
            continue;
        } else {
            Err("This isn't a StarDict dictionary (.ifo, .idx and .dict files, or an archive of them).".into())
        };
        match members {
            Ok(members) => {
                let mut any = false;
                for (name, bytes) in members {
                    any |= take(&file, &name, bytes, &mut found);
                }
                if !any {
                    report.failed.push((file, "There is no StarDict dictionary in this archive.".into()));
                }
            }
            Err(why) => report.failed.push((file, why)),
        }
    }
    let mut stems: Vec<String> = found.keys().cloned().collect();
    stems.sort();
    for stem in stems {
        let parts = found.remove(&stem).unwrap();
        let from = parts.values().next().map(|p| p.2.clone()).unwrap_or_default();
        let label = if from.is_empty() { stem.clone() } else { from };
        match add_one(dir, &stem, parts) {
            Ok(name) => report.added.push(name),
            Err(why) => report.failed.push((label, why)),
        }
    }
    report
}

fn unzip(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|_| "This isn't a zip archive, or it is damaged.".to_string())?;
    let mut out = Vec::new();
    for i in 0..z.len() {
        let Ok(mut f) = z.by_index(i) else { continue };
        let Ok(name) = f.name().map(|n| n.to_string()) else { continue };
        if !f.is_file() || part_of(base_name(&name)).is_none() {
            continue;
        }
        if f.size() > MAX_FILE {
            return Err("A file in the archive is too large.".into());
        }
        let mut bytes = Vec::new();
        (&mut f).take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|_| "The archive is damaged.".to_string())?;
        out.push((name, bytes));
    }
    Ok(out)
}

/// Checks one dictionary's parts and writes them to `dir/<id>`. Returns its name.
fn add_one(dir: &Path, stem: &str, mut parts: HashMap<Part, (Vec<u8>, bool, String)>) -> Result<String, String> {
    let mut get = |p: Part| -> Result<Option<Vec<u8>>, String> {
        match parts.remove(&p) {
            Some((bytes, true, _)) => gunzip(&bytes).map(Some),
            Some((bytes, false, _)) => Ok(Some(bytes)),
            None => Ok(None),
        }
    };
    let missing = |what: &str| format!("“{stem}” has no {what} file. Add all of its files together (.ifo, .idx and .dict).");
    let ifo_bytes = get(Part::Ifo)?.ok_or_else(|| missing(".ifo"))?;
    let idx = get(Part::Idx)?.ok_or_else(|| missing(".idx"))?;
    let dict = get(Part::Dict)?.ok_or_else(|| missing(".dict"))?;
    let syn = get(Part::Syn)?;
    let head_text = String::from_utf8_lossy(&ifo_bytes).into_owned();
    let head = ifo(&head_text).ok_or_else(|| format!("“{stem}.ifo” isn't a StarDict dictionary header."))?;
    let wide = head.get("idxoffsetbits").map(String::as_str) == Some("64");
    let tail = if wide { 12 } else { 8 };
    let starts = records(&idx, tail, 50_000_000).ok_or_else(|| format!("“{stem}.idx” is damaged."))?;
    if starts.is_empty() {
        return Err(format!("“{stem}” has no words."));
    }
    // Every entry must lie inside the .dict file.
    for &s in &starts {
        let p = s as usize + word_at(&idx, s).len() + 1;
        let b = &idx[p..p + tail];
        let (off, len) = if wide {
            (u64::from_be_bytes(b[..8].try_into().unwrap()), u32::from_be_bytes(b[8..12].try_into().unwrap()) as u64)
        } else {
            (u32::from_be_bytes(b[..4].try_into().unwrap()) as u64, u32::from_be_bytes(b[4..8].try_into().unwrap()) as u64)
        };
        if off.checked_add(len).is_none_or(|e| e > dict.len() as u64) {
            return Err(format!("“{stem}” doesn't match its .dict file (it may be a different version)."));
        }
    }
    let id: String = {
        let mut id: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(60).collect();
        id = id.trim_start_matches('-').to_string();
        if id.trim_matches('_').is_empty() {
            id = format!("dict_{:08x}", crate::sync::segment::fnv1a(head_text.as_bytes()) as u32);
        }
        id
    };
    let name = head.get("bookname").cloned().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| stem.to_string());
    fs::create_dir_all(dir).map_err(|e| format!("The dictionaries folder couldn't be made: {e}"))?;
    let tmp = dir.join(format!(".adding-{id}"));
    let _ = fs::remove_dir_all(&tmp);
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(&tmp)?;
        fs::write(tmp.join("dict.idx"), &idx)?;
        fs::write(tmp.join("dict.dict"), &dict)?;
        if let Some(syn) = &syn {
            fs::write(tmp.join("dict.syn"), syn)?;
        }
        // Written last: a folder without it is never listed.
        fs::write(tmp.join("dict.ifo"), &ifo_bytes)?;
        let target = dir.join(&id);
        let _ = fs::remove_dir_all(&target);
        fs::rename(&tmp, &target)
    };
    if let Err(e) = write() {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("“{name}” couldn't be saved: {e}"));
    }
    Ok(name)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rc-dict-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A small StarDict dictionary: (ifo, idx, dict, syn).
    pub fn sample(name: &str, types: &str, entries: &[(&str, &str)], syns: &[(&str, u32)]) -> (String, Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut sorted: Vec<&(&str, &str)> = entries.iter().collect();
        sorted.sort_by(|a, b| ascii_cmp(a.0.as_bytes(), b.0.as_bytes()).then(a.0.cmp(b.0)));
        let (mut idx, mut dict) = (Vec::new(), Vec::new());
        for (w, d) in sorted {
            idx.extend_from_slice(w.as_bytes());
            idx.push(0);
            idx.extend_from_slice(&(dict.len() as u32).to_be_bytes());
            idx.extend_from_slice(&(d.len() as u32).to_be_bytes());
            dict.extend_from_slice(d.as_bytes());
        }
        let mut syn = Vec::new();
        for (w, n) in syns {
            syn.extend_from_slice(w.as_bytes());
            syn.push(0);
            syn.extend_from_slice(&n.to_be_bytes());
        }
        let seq = if types.is_empty() { String::new() } else { format!("sametypesequence={types}\n") };
        let ifo = format!("StarDict's dict ifo file\nversion=2.4.2\nbookname={name}\nwordcount={}\nidxfilesize={}\n{seq}", entries.len(), idx.len());
        (ifo, idx, dict, syn)
    }

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    fn results(json: &str) -> Vec<(String, String, String)> {
        let v = crate::json::parse(json).unwrap();
        let Some(crate::json::Value::Arr(items)) = v.get("results") else { panic!("{json}") };
        items.iter().map(|r| (r.str("dictionary").unwrap().into(), r.str("word").unwrap().into(), r.str("text").unwrap().into())).collect()
    }

    #[test]
    fn a_dictionary_is_added_and_words_are_found() {
        let d = temp("find");
        let src = d.join("src");
        fs::create_dir_all(&src).unwrap();
        let (ifo, idx, dict, syn) = sample(
            "Tiny English",
            "m",
            &[("cat", "A small animal."), ("Cat", "A tool (proper)."), ("run", "To move fast."), ("happy", "Glad."), ("stop", "To halt."), ("über", "Over (German).")],
            &[("feline", 0)],
        );
        fs::write(src.join("tiny.ifo"), &ifo).unwrap();
        fs::write(src.join("tiny.idx"), &idx).unwrap();
        fs::write(src.join("tiny.dict.dz"), gz(&dict)).unwrap();
        fs::write(src.join("tiny.syn"), &syn).unwrap();
        let dir = d.join("dicts");
        let paths: Vec<PathBuf> = ["tiny.ifo", "tiny.idx", "tiny.dict.dz", "tiny.syn"].iter().map(|n| src.join(n)).collect();
        let r = install(&dir, &paths);
        assert_eq!(r, Report { added: vec!["Tiny English".into()], failed: vec![] });
        assert_eq!(list(&dir), vec![Info { id: "tiny".into(), name: "Tiny English".into(), words: 6 }]);

        // Exact case first, then the other casing.
        let hits = results(&lookup_json(&dir, "Cat"));
        assert_eq!(hits.iter().map(|h| h.1.as_str()).collect::<Vec<_>>(), ["Cat", "cat"]);
        assert_eq!(hits[1].2, "A small animal.");
        assert_eq!(hits[0].0, "Tiny English");
        // Punctuation around a selected word, plural and other endings.
        assert_eq!(results(&lookup_json(&dir, "“cats,”"))[0].1, "cat");
        assert_eq!(results(&lookup_json(&dir, "running"))[0].1, "run");
        assert_eq!(results(&lookup_json(&dir, "happiest"))[0].1, "happy");
        assert_eq!(results(&lookup_json(&dir, "stopped"))[0].1, "stop");
        assert_eq!(results(&lookup_json(&dir, "Über"))[0].1, "über");
        // Another spelling (.syn) points at its headword by its place in the .idx file:
        // sorted, "Cat" < "cat" by bytes after the case-insensitive tie, so place 0 is "Cat".
        assert_eq!(results(&lookup_json(&dir, "feline")).len(), 1);
        assert!(results(&lookup_json(&dir, "zebra")).is_empty());
        assert!(results(&lookup_json(&dir, "  ")).is_empty());
        let v = crate::json::parse(&lookup_json(&dir, "cat")).unwrap();
        assert_eq!(v.str("word"), Some("cat"));

        // Added again: replaced, not doubled. Removed: gone.
        install(&dir, &paths);
        assert_eq!(list(&dir).len(), 1);
        assert!(!remove(&dir, "../dicts"));
        assert!(!remove(&dir, ""));
        assert!(remove(&dir, "tiny"));
        assert!(list(&dir).is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn archives_are_unpacked_and_failures_say_why() {
        let d = temp("archives");
        let (ifo, idx, dict, _) = sample("Zipped", "h", &[("word", "<b>Word</b>: a <i>unit</i> of language.<br>See &amp; say.")], &[]);
        // A zip in a folder, as most downloads are.
        let zip_path = d.join("zipped.zip");
        {
            let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let o: zip::write::SimpleFileOptions = Default::default();
            for (n, b) in [("zipped/zipped.ifo", ifo.as_bytes().to_vec()), ("zipped/zipped.idx.gz", gz(&idx)), ("zipped/zipped.dict.dz", gz(&dict))] {
                z.start_file(n, o).unwrap();
                z.write_all(&b).unwrap();
            }
            z.finish().unwrap();
        }
        // A tar.gz.
        let (ifo2, idx2, dict2, _) = sample("Tarred", "", &[("tree", "mA tall plant.\0tTRI:\0")], &[]);
        let mut tar = Vec::new();
        for (n, b) in [("t/tarred.ifo", ifo2.as_bytes()), ("t/tarred.idx", &idx2[..]), ("t/tarred.dict", &dict2[..])] {
            let mut h = [0u8; 512];
            h[..n.len()].copy_from_slice(n.as_bytes());
            let size = format!("{:011o}\0", b.len());
            h[124..136].copy_from_slice(size.as_bytes());
            h[156] = b'0';
            h[257..262].copy_from_slice(b"ustar");
            tar.extend_from_slice(&h);
            tar.extend_from_slice(b);
            tar.resize(tar.len().div_ceil(512) * 512, 0);
        }
        tar.extend_from_slice(&[0u8; 1024]);
        let tgz = d.join("tarred.tar.gz");
        fs::write(&tgz, gz(&tar)).unwrap();
        // Things that are no dictionary.
        let junk = d.join("notes.txt");
        fs::write(&junk, "hello").unwrap();
        let bz = d.join("big.tar.bz2");
        fs::write(&bz, "BZh").unwrap();
        let lonely = d.join("lonely.ifo");
        fs::write(&lonely, "StarDict's dict ifo file\nbookname=Lonely\n").unwrap();
        let badzip = d.join("bad.zip");
        fs::write(&badzip, "PK nope").unwrap();

        let dir = d.join("dicts");
        let r = install(&dir, &[zip_path, tgz, junk, bz, lonely, badzip]);
        assert_eq!(r.added, ["Tarred", "Zipped"]);
        let failed: Vec<&str> = r.failed.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(failed, ["notes.txt", "big.tar.bz2", "bad.zip", "lonely.ifo"], "{:?}", r.failed);
        assert!(r.failed[3].1.contains("no .idx"), "{:?}", r.failed[3]);
        let v = crate::json::parse(&r.json()).unwrap();
        assert!(v.get("failed").is_some());

        // HTML entries come out as plain text; entries with their own types too.
        assert_eq!(results(&lookup_json(&dir, "word"))[0].2, "Word: a unit of language.\nSee & say.");
        assert_eq!(results(&lookup_json(&dir, "trees"))[0].2, "A tall plant.\n\n/TRI:/");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_index_is_refused() {
        let d = temp("damaged");
        let (ifo, mut idx, dict, _) = sample("Broken", "m", &[("a", "x"), ("b", "y")], &[]);
        // An entry that points past the end of the .dict file.
        let n = idx.len();
        idx[n - 1] = 200;
        for (name, b) in [("broken.ifo", ifo.as_bytes()), ("broken.idx", &idx[..]), ("broken.dict", &dict[..])] {
            fs::write(d.join(name), b).unwrap();
        }
        let r = install(&d.join("dicts"), &["broken.ifo", "broken.idx", "broken.dict"].map(|n| d.join(n)));
        assert!(r.added.is_empty());
        assert!(r.failed[0].1.contains("doesn't match"), "{:?}", r.failed);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn markup_becomes_plain_text() {
        assert_eq!(plain("<p>One</p><p>Two &lt;3&gt; &#233;&#x41;</p><script>alert(1)</script>"), "One\nTwo <3> éA");
        assert_eq!(plain("<ul><li>a</li><li>b</li></ul>"), "• a\n• b");
        assert_eq!(plain("x &unknown; & y"), "x &unknown; & y");
        assert_eq!(plain("<b>bold"), "bold");
        assert_eq!(plain("cut <b"), "cut");
    }
}
