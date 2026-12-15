//! The C interface used by the Apple apps (Swift), Windows (C#, P/Invoke) and Linux.
//! See `include/reader_core.h`.
//!
//! Rules:
//! - Every function catches panics; a panic never crosses into the platform app.
//! - Strings passed in are UTF-8 and NUL-terminated. Strings and byte buffers passed out are
//!   owned by the caller and freed with `rc_string_free` / `rc_bytes_free`.
//! - A book handle is freed once with `rc_book_free`. Handles can be used from any thread.

use crate::epub::Book;
use crate::settings::Settings;
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

thread_local! {
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

fn set_error(msg: String) {
    let c = CString::new(msg.replace('\0', " ")).unwrap_or_default();
    LAST_ERROR.with(|e| *e.borrow_mut() = Some(c));
}

/// SAFETY: `s` must be null or a valid NUL-terminated string.
unsafe fn str_in<'a>(s: *const c_char) -> Option<&'a str> {
    if s.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(s) }.to_str().ok()
}

fn string_out(s: String) -> *mut c_char {
    CString::new(s.replace('\0', " ")).map(CString::into_raw).unwrap_or(ptr::null_mut())
}

fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => {
            set_error("internal error in the reader core".into());
            fallback
        }
    }
}

/// A buffer handed to the platform app.
#[repr(C)]
pub struct RcBytes {
    pub data: *mut u8,
    pub len: usize,
    /// Media type, e.g. `application/xhtml+xml`. Freed together with the buffer.
    pub mime: *mut c_char,
}

impl RcBytes {
    fn empty() -> RcBytes {
        RcBytes { data: ptr::null_mut(), len: 0, mime: ptr::null_mut() }
    }
}

/// The last error on this thread, or null. Valid until the next call on this thread.
#[unsafe(no_mangle)]
pub extern "C" fn rc_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ref().map_or(ptr::null(), |c| c.as_ptr()))
}

/// The core's version. Static; don't free.
#[unsafe(no_mangle)]
pub extern "C" fn rc_version() -> *const c_char {
    static V: &str = concat!(env!("CARGO_PKG_VERSION"), "\0");
    V.as_ptr() as *const c_char
}

/// Open the EPUB at `path`. `origin` is where the web view will load it from, e.g.
/// `https://book.local` or `readerbook://book`. Null on failure (see `rc_last_error`).
///
/// # Safety
/// `path` and `origin` must be valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_book_open(path: *const c_char, origin: *const c_char) -> *mut Book {
    guard(ptr::null_mut(), || {
        let (Some(path), Some(origin)) = (unsafe { str_in(path) }, unsafe { str_in(origin) }) else {
            set_error("missing path or origin".into());
            return ptr::null_mut();
        };
        match Book::open_path(path, origin) {
            Ok(b) => Box::into_raw(Box::new(b)),
            Err(e) => {
                set_error(e.to_string());
                ptr::null_mut()
            }
        }
    })
}

/// # Safety
/// `book` must come from `rc_book_open` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_book_free(book: *mut Book) {
    if !book.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(book) })));
    }
}

/// The book's metadata, reading order and contents as JSON (see `crate::json`).
///
/// # Safety
/// `book` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_book_metadata_json(book: *const Book) -> *mut c_char {
    guard(ptr::null_mut(), || match unsafe { book.as_ref() } {
        Some(b) => string_out(crate::json::metadata(&b.meta)),
        None => ptr::null_mut(),
    })
}

/// Search the whole book for `query`: JSON for the page script's `reader.searchResults`
/// (`{"query","hits":[…],"more"}`). Free with rc_string_free. Slow for long books: call it off
/// the main thread.
///
/// # Safety
/// `book` must be a live handle, `query` a valid NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_book_search(book: *const Book, query: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || match (unsafe { book.as_ref() }, unsafe { str_in(query) }) {
        (Some(b), Some(q)) => string_out(b.search_json(q)),
        _ => ptr::null_mut(),
    })
}

/// Answer a web view request: the bytes and media type for the URL path `path`.
/// An empty buffer (null `data`) means "not found"; see `rc_last_error`.
///
/// # Safety
/// `book` must be a live handle, `path` a valid NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_book_resource(book: *const Book, path: *const c_char) -> RcBytes {
    guard(RcBytes::empty(), || {
        let (Some(b), Some(path)) = (unsafe { book.as_ref() }, unsafe { str_in(path) }) else {
            return RcBytes::empty();
        };
        match b.resource(path) {
            Ok((bytes, mime)) => {
                let mut boxed = bytes.into_boxed_slice();
                let out = RcBytes { data: boxed.as_mut_ptr(), len: boxed.len(), mime: string_out(mime) };
                std::mem::forget(boxed);
                out
            }
            Err(e) => {
                set_error(e.to_string());
                RcBytes::empty()
            }
        }
    })
}

/// Make an EPUB from a text document (see `crate::make_epub`): used to convert a PDF's text.
/// `id` names the source (a hash of the PDF). An empty buffer means it failed; see
/// `rc_last_error`.
///
/// # Safety
/// `doc` and `id` must be valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_epub_from_text(doc: *const c_char, id: *const c_char) -> RcBytes {
    guard(RcBytes::empty(), || {
        let doc = unsafe { str_in(doc) }.unwrap_or("");
        let id = unsafe { str_in(id) }.unwrap_or("");
        match crate::make_epub::from_text(doc, id) {
            Ok(bytes) => {
                let mut boxed = bytes.into_boxed_slice();
                let out = RcBytes { data: boxed.as_mut_ptr(), len: boxed.len(), mime: string_out("application/epub+zip".into()) };
                std::mem::forget(boxed);
                out
            }
            Err(e) => {
                set_error(e);
                RcBytes::empty()
            }
        }
    })
}

/// Check a release's `update.txt` (`text`, `len` bytes) and its signature (`sig`, hex) against
/// the key built into the core, for this app's `current` version and download `file`. Answers
/// JSON: {"status":"available","version","url","sha256"}, {"status":"current"},
/// {"status":"off"} (no key in this build) or {"status":"invalid","message"}. See `crate::update`.
///
/// # Safety
/// `text` must point to `len` readable bytes; the others must be valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_update_check(text: *const u8, len: usize, sig: *const c_char, current: *const c_char, file: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || {
        let bytes: &[u8] = if text.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(text, len) } };
        let sig = unsafe { str_in(sig) }.unwrap_or("");
        let current = unsafe { str_in(current) }.unwrap_or("");
        let file = unsafe { str_in(file) }.unwrap_or("");
        use crate::json::quote;
        let out = match crate::update::check(bytes, sig, current, file) {
            crate::update::Check::Available { version, url, sha256 } => format!(
                "{{\"status\":\"available\",\"version\":{},\"url\":{},\"sha256\":{}}}",
                quote(&version), quote(&url), quote(&sha256)
            ),
            crate::update::Check::Current => "{\"status\":\"current\"}".to_string(),
            crate::update::Check::Off => "{\"status\":\"off\"}".to_string(),
            crate::update::Check::Invalid(m) => format!("{{\"status\":\"invalid\",\"message\":{}}}", quote(&m)),
        };
        string_out(out)
    })
}

/// The library's details for a book file, kept in the app's cache folder so later launches
/// don't open the book: `{"title","authors":[…],"identifier","language","cover":bool,
/// "ok":bool,"thumb":"<where to keep its cover picture>"}`. Free with `rc_string_free`.
///
/// # Safety
/// Both are null or valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_shelf_info(cache_dir: *const c_char, path: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || match (unsafe { str_in(cache_dir) }, unsafe { str_in(path) }) {
        (Some(c), Some(p)) => string_out(crate::shelf::info_json(std::path::Path::new(c), std::path::Path::new(p))),
        _ => ptr::null_mut(),
    })
}

/// Dictionaries the person adds (crate::dict), kept in `dir`: adds the StarDict files or
/// archives in `paths` (one path a line). Answers `{"added":[names],"failed":[{"file","reason"}]}`.
/// Free with `rc_string_free`.
///
/// # Safety
/// Both are null or valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_dict_install(dir: *const c_char, paths: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || match (unsafe { str_in(dir) }, unsafe { str_in(paths) }) {
        (Some(d), Some(p)) => {
            let paths: Vec<std::path::PathBuf> = p.lines().filter(|l| !l.trim().is_empty()).map(std::path::PathBuf::from).collect();
            string_out(crate::dict::install(std::path::Path::new(d), &paths).json())
        }
        _ => ptr::null_mut(),
    })
}

/// Looks `word` up in the dictionaries in `dir`: JSON for the page's `reader.lookupResults`.
/// Free with `rc_string_free`.
///
/// # Safety
/// Both are null or valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_dict_lookup(dir: *const c_char, word: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || match (unsafe { str_in(dir) }, unsafe { str_in(word) }) {
        (Some(d), Some(w)) => string_out(crate::dict::lookup_json(std::path::Path::new(d), w)),
        _ => ptr::null_mut(),
    })
}

/// The library in series order (crate::series): `books` is `[{"id","title","series","index"}]`,
/// `choices` the person's earlier answers (`{"combine":{spelling:shown},"apart":[key]}`).
/// Answers `{"order":[ids],"labels":{id:"Discworld · 3"},"suggestion":{"key","names","into"}|null}`.
/// Free with `rc_string_free`.
///
/// # Safety
/// Both are null or valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_series_plan(books: *const c_char, choices: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || match (unsafe { str_in(books) }, unsafe { str_in(choices) }) {
        (Some(b), Some(c)) => string_out(crate::series::plan_json(b, c)),
        _ => ptr::null_mut(),
    })
}

/// Removes the dictionary `id` from `dir`. 1 when it was removed.
///
/// # Safety
/// Both are null or valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_dict_remove(dir: *const c_char, id: *const c_char) -> i32 {
    guard(0, || match (unsafe { str_in(dir) }, unsafe { str_in(id) }) {
        (Some(d), Some(i)) => crate::dict::remove(std::path::Path::new(d), i) as i32,
        _ => 0,
    })
}

/// This device's reading speed (crate::pace), for the app to keep: free with `rc_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn rc_pace_get() -> *mut c_char {
    guard(ptr::null_mut(), || string_out(crate::pace::get()))
}

/// The reading speed the app kept (from `rc_pace_get`); anything unreadable starts afresh.
///
/// # Safety
/// `pace` is null or a valid NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_pace_set(pace: *const c_char) {
    guard((), || crate::pace::set(unsafe { str_in(pace) }.unwrap_or("")))
}

/// Whether this build can update itself (a signing key is built in).
#[unsafe(no_mangle)]
pub extern "C" fn rc_update_enabled() -> bool {
    guard(false, || crate::update::key().is_some())
}

/// Whether the file at `path` has the SHA-256 `sha256` (hex): check a download before installing.
///
/// # Safety
/// Both must be valid NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_update_file_matches(path: *const c_char, sha256: *const c_char) -> bool {
    guard(false, || match (unsafe { str_in(path) }, unsafe { str_in(sha256) }) {
        (Some(p), Some(s)) => crate::update::file_matches(std::path::Path::new(p), s),
        _ => false,
    })
}

/// Change how pages look; `settings` is `key=value;…` (font_size, line_height, margin,
/// max_line, theme=paper|sepia|night, justify=0|1, hyphenate=0|1).
///
/// # Safety
/// `book` must be a live handle, `settings` a valid NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_book_set_settings(book: *const Book, settings: *const c_char) {
    guard((), || {
        if let (Some(b), Some(s)) = (unsafe { book.as_ref() }, unsafe { str_in(settings) }) {
            b.set_settings(Settings::parse(s));
        }
    })
}

/// How far through the whole book a place is, 0 to 1.
///
/// # Safety
/// `book` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_book_total_progression(book: *const Book, spine_index: u32, progression: f64) -> f64 {
    guard(0.0, || unsafe { book.as_ref() }.map_or(0.0, |b| b.total_progression(spine_index as usize, progression)))
}

/// The status line for a place in the book, as JSON `{"chapter":…,"status":…}`; `page` counts
/// from 0 within the chapter, `progression` is how far into the chapter (0 to 1).
///
/// # Safety
/// `book` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_book_status_json(book: *const Book, spine_index: u32, page: i64, pages: i64, progression: f64) -> *mut c_char {
    guard(ptr::null_mut(), || match unsafe { book.as_ref() } {
        Some(b) => string_out(b.status_json(spine_index as usize, page, pages, progression)),
        None => ptr::null_mut(),
    })
}

/// All themes with their names and colours, as JSON (see `crate::style::themes_json`).
#[unsafe(no_mangle)]
pub extern "C" fn rc_themes_json() -> *mut c_char {
    guard(ptr::null_mut(), || string_out(crate::style::themes_json()))
}

/// The app's looks (Paper, Night, Nordic, Glass) with their colours, as JSON
/// (see `crate::style::looks_json`).
#[unsafe(no_mangle)]
pub extern "C" fn rc_looks_json() -> *mut c_char {
    guard(ptr::null_mut(), || string_out(crate::style::looks_json()))
}

/// # Safety
/// `bytes` must come from `rc_book_resource` and be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_bytes_free(bytes: RcBytes) {
    if !bytes.data.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(bytes.data, bytes.len)) });
    }
    unsafe { rc_string_free(bytes.mime) };
}

/// # Safety
/// `s` must come from this library and be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}
