//! The C interface for sync (see `include/reader_core.h` and `docs/SYNC.md`). Same rules as
//! `ffi.rs`: panics are caught, strings are UTF-8, returned strings are freed with
//! `rc_string_free`. A sync handle may be used from several threads; `rc_sync_run_*` blocks and
//! belongs on a background thread.

#![allow(clippy::missing_safety_doc)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

use crate::sync::folder::FolderStore;
use crate::sync::session::{self, Outcome, Session};
use crate::sync::setup;
use crate::sync::webdav::{Http, Request, Response, UrlError, WebDavStore};

unsafe fn str_in<'a>(s: *const c_char) -> Option<&'a str> {
    if s.is_null() { None } else { unsafe { CStr::from_ptr(s) }.to_str().ok() }
}

fn string_out(s: String) -> *mut c_char {
    CString::new(s.replace('\0', " ")).map(CString::into_raw).unwrap_or(ptr::null_mut())
}

fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

fn failed(message: &str) -> *mut c_char {
    string_out(Outcome::Failed(message.to_string()).json())
}

/// Opens the sync state kept in the file at `state_path` (in the app's own storage), or starts
/// it for `device` (a random lowercase UUID the app made once). Null on failure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_open(state_path: *const c_char, device: *const c_char) -> *mut Session {
    guard(ptr::null_mut(), || {
        let (Some(path), Some(device)) = (unsafe { str_in(state_path) }, unsafe { str_in(device) }) else { return ptr::null_mut() };
        Session::open(path, device).map_or(ptr::null_mut(), |s| Box::into_raw(Box::new(s)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_free(sync: *mut Session) {
    if !sync.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(sync) })));
    }
}

/// Set a value, or delete it when `value` is null. `time_ms`: when the user made the change.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_set(sync: *const Session, key: *const c_char, value: *const c_char, time_ms: u64) {
    guard((), || {
        if let (Some(s), Some(k)) = (unsafe { sync.as_ref() }, unsafe { str_in(key) }) {
            s.set(k, unsafe { str_in(value) }, time_ms);
        }
    })
}

/// Bring in a value the app had before sync was on; it never replaces a newer value from
/// another device. `time_ms`: when it was made, 0 if unknown.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_import(sync: *const Session, key: *const c_char, value: *const c_char, time_ms: u64) {
    guard((), || {
        if let (Some(s), Some(k), Some(v)) = (unsafe { sync.as_ref() }, unsafe { str_in(key) }, unsafe { str_in(value) }) {
            s.set_if_absent(k, v, time_ms);
        }
    })
}

/// The value, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_get(sync: *const Session, key: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || match (unsafe { sync.as_ref() }, unsafe { str_in(key) }) {
        (Some(s), Some(k)) => s.get(k).map_or(ptr::null_mut(), string_out),
        _ => ptr::null_mut(),
    })
}

/// After `"error":"libraryChanged"`, when the user chooses to sync with the folder as it is.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_join_library(sync: *const Session) {
    guard((), || {
        if let Some(s) = unsafe { sync.as_ref() } {
            s.join_library();
        }
    })
}

/// Names this device for the others' device lists by its kind ("iPhone", "Mac", "Windows PC"),
/// never the person's own device name. Call once when sync starts; writes only when it changes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_name_device(sync: *const Session, kind: *const c_char, now_ms: u64) {
    guard((), || {
        if let (Some(s), Some(k)) = (unsafe { sync.as_ref() }, unsafe { str_in(kind) }) {
            s.name_device(k, now_ms);
        }
    })
}

/// The devices sharing this library, this one first:
/// `[{"name":"Mac","last":<ms>,"ago":"2 h ago","self":false},…]`. Free with `rc_string_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_devices_json(sync: *const Session, now_ms: u64) -> *mut c_char {
    guard(ptr::null_mut(), || match unsafe { sync.as_ref() } {
        Some(s) => string_out(s.devices_json(now_ms)),
        None => ptr::null_mut(),
    })
}

/// The key for a book's position (`pos/id:…` or `pos/file:…`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_book_key(identifier: *const c_char, file_name: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || string_out(session::book_key(unsafe { str_in(identifier) }.unwrap_or(""), unsafe { str_in(file_name) }.unwrap_or(""))))
}

/// Sync through a folder on this computer. Returns the outcome as JSON (see `Outcome::json`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_run_folder(sync: *const Session, folder: *const c_char, now_ms: u64) -> *mut c_char {
    guard(failed("internal error"), || {
        let (Some(s), Some(folder)) = (unsafe { sync.as_ref() }, unsafe { str_in(folder) }) else { return failed("no folder") };
        string_out(s.run(&FolderStore::new(folder), now_ms).json())
    })
}

/// Where the platform puts its answer to one request.
pub struct RcHttpResponse {
    status: u16,
    body: Vec<u8>,
    answered: bool,
}

/// Sends one request and calls `rc_http_respond` with the answer, all before returning.
/// `headers` are `Name: value` lines. Returns 0 if answered, anything else if the server
/// couldn't be reached.
pub type RcHttpSend = unsafe extern "C" fn(ctx: *mut c_void, method: *const c_char, url: *const c_char, headers: *const c_char, body: *const u8, body_len: usize, response: *mut RcHttpResponse) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_http_respond(response: *mut RcHttpResponse, status: u16, body: *const u8, body_len: usize) {
    guard((), || {
        if let Some(r) = unsafe { response.as_mut() } {
            r.status = status;
            r.body = if body.is_null() || body_len == 0 { Vec::new() } else { unsafe { std::slice::from_raw_parts(body, body_len) }.to_vec() };
            r.answered = true;
        }
    })
}

struct CHttp {
    send: RcHttpSend,
    ctx: *mut c_void,
}

impl Http for CHttp {
    fn send(&self, r: &Request) -> Result<Response, String> {
        let method = CString::new(r.method).map_err(|e| e.to_string())?;
        let url = CString::new(r.url.as_str()).map_err(|e| e.to_string())?;
        let headers: String = r.headers.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
        let headers = CString::new(headers).map_err(|e| e.to_string())?;
        let mut resp = RcHttpResponse { status: 0, body: Vec::new(), answered: false };
        let rc = unsafe { (self.send)(self.ctx, method.as_ptr(), url.as_ptr(), headers.as_ptr(), r.body.as_ptr(), r.body.len(), &mut resp) };
        if rc != 0 || !resp.answered {
            return Err("The server can't be reached".into());
        }
        Ok(Response { status: resp.status, body: resp.body })
    }
}

pub(crate) fn address_message(e: UrlError) -> String {
    let m = match e {
        UrlError::NotHttps => "Use an address that starts with https://",
        UrlError::Unsupported => "Leave the user name, password, ? and # out of the address",
    };
    format!("{{\"ok\":false,\"error\":\"address\",\"message\":\"{m}\"}}")
}

/// Sync with a WebDAV server; `send` performs each request with the platform's HTTP stack,
/// on the calling thread. Returns the outcome as JSON.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_run_webdav(sync: *const Session, url: *const c_char, user: *const c_char, password: *const c_char, now_ms: u64, send: Option<RcHttpSend>, ctx: *mut c_void) -> *mut c_char {
    guard(failed("internal error"), || {
        let (Some(s), Some(url), Some(send)) = (unsafe { sync.as_ref() }, unsafe { str_in(url) }, send) else { return failed("missing arguments") };
        let user = unsafe { str_in(user) }.unwrap_or("");
        let password = unsafe { str_in(password) }.unwrap_or("");
        match WebDavStore::new(url, user, password, CHttp { send, ctx }) {
            Ok(store) => string_out(s.run(&store, now_ms).json()),
            Err(e) => string_out(address_message(e)),
        }
    })
}

fn nonce() -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    t ^ (std::process::id() as u64).rotate_left(32)
}

/// The providers people can pick for WebDAV, as JSON (see `setup::presets_json`).
#[unsafe(no_mangle)]
pub extern "C" fn rc_sync_presets_json() -> *mut c_char {
    guard(ptr::null_mut(), || string_out(setup::presets_json()))
}

/// The WebDAV address for a preset and what the person typed:
/// `{"ok":true,"address":"https://…"}` or `{"ok":false,"message":"…"}`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_preset_address(id: *const c_char, server: *const c_char, user: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || string_out(preset_address(unsafe { str_in(id) }.unwrap_or(""), unsafe { str_in(server) }.unwrap_or(""), unsafe { str_in(user) }.unwrap_or(""))))
}

pub(crate) fn preset_address(id: &str, server: &str, user: &str) -> String {
    match setup::preset(id).ok_or("Unknown provider").and_then(|p| p.address_for(server, user)) {
        Ok(a) => format!("{{\"ok\":true,\"address\":{}}}", crate::json::quote(&a)),
        Err(m) => format!("{{\"ok\":false,\"message\":{}}}", crate::json::quote(m)),
    }
}

/// Cloud folders found on this computer (OneDrive, Dropbox, iCloud, …), as JSON:
/// `[{"provider":"onedrive","name":"OneDrive","root":"C:\\Users\\…","path":"…\\Reader"}]`.
#[unsafe(no_mangle)]
pub extern "C" fn rc_sync_find_folders() -> *mut c_char {
    guard(ptr::null_mut(), || string_out(setup::found_json(&setup::find_folders_here())))
}

/// Tests a folder before it is saved: `{"ok":true,"createOnly":true}` or
/// `{"ok":false,"message":"…"}`. Writes and removes one test file in this device's own folder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_check_folder(sync: *const Session, folder: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || {
        let (Some(s), Some(folder)) = (unsafe { sync.as_ref() }, unsafe { str_in(folder) }) else { return ptr::null_mut() };
        string_out(setup::check_store(&FolderStore::new(folder), &s.device(), nonce()).json())
    })
}

/// Tests a WebDAV place before it is saved (same answer as `rc_sync_check_folder`; an address
/// that isn't allowed answers with `"error":"address"`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_sync_check_webdav(sync: *const Session, url: *const c_char, user: *const c_char, password: *const c_char, send: Option<RcHttpSend>, ctx: *mut c_void) -> *mut c_char {
    guard(ptr::null_mut(), || {
        let (Some(s), Some(url), Some(send)) = (unsafe { sync.as_ref() }, unsafe { str_in(url) }, send) else { return ptr::null_mut() };
        let user = unsafe { str_in(user) }.unwrap_or("");
        let password = unsafe { str_in(password) }.unwrap_or("");
        match WebDavStore::new(url, user, password, CHttp { send, ctx }) {
            Ok(store) => string_out(setup::check_store(&store, &s.device(), nonce()).json()),
            Err(e) => string_out(address_message(e)),
        }
    })
}

/// Adds `seconds` of reading `book` (its sync key) at local `date` (yyyy-mm-dd) and `hour`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_reading_record(sync: *const Session, date: *const c_char, hour: u32, book: *const c_char, seconds: u64, now_ms: u64) {
    guard((), || {
        let (Some(s), Some(date), Some(book)) = (unsafe { sync.as_ref() }, unsafe { str_in(date) }, unsafe { str_in(book) }) else { return };
        crate::reading::record(s, date, hour, book, seconds, now_ms);
    })
}

/// Adds reading time by hand for `date`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_reading_record_manual(sync: *const Session, date: *const c_char, book: *const c_char, seconds: u64, now_ms: u64) {
    guard((), || {
        let (Some(s), Some(date), Some(book)) = (unsafe { sync.as_ref() }, unsafe { str_in(date) }, unsafe { str_in(book) }) else { return };
        crate::reading::record_manual(s, date, book, seconds, now_ms);
    })
}

/// Goals, rhythm and statistics for local `date` and `hour` as JSON (docs/READING-GOALS.md), or
/// null for a bad date.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_reading_summary(sync: *const Session, date: *const c_char, hour: u32) -> *mut c_char {
    guard(ptr::null_mut(), || {
        let (Some(s), Some(date)) = (unsafe { sync.as_ref() }, unsafe { str_in(date) }) else { return ptr::null_mut() };
        let values = s.values();
        let Some(day) = crate::reading::reading_day(&values, date, hour) else { return ptr::null_mut() };
        crate::reading::summary(&values, &day).map_or(ptr::null_mut(), |sum| string_out(sum.json()))
    })
}

/// Removes all reading time, on every device through sync.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_reading_delete_history(sync: *const Session, now_ms: u64) {
    guard((), || {
        if let Some(s) = unsafe { sync.as_ref() } {
            crate::reading::delete_history(s, now_ms);
        }
    })
}

/// Highlights, notes and bookmarks: carries out one `annotations` message from the reader
/// script for the book with sync key `book_key`, while chapter `spine` is shown, and returns the
/// answer for `reader.annotations(…)` (see `crate::annotations::apply`). `book` (may be null)
/// gives chapter titles and the export's heading. Free with `rc_string_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_annotations(sync: *const Session, book: *const crate::epub::Book, book_key: *const c_char, spine: u32, message: *const c_char, now_ms: u64) -> *mut c_char {
    guard(ptr::null_mut(), || {
        let (Some(s), Some(key)) = (unsafe { sync.as_ref() }, unsafe { str_in(book_key) }) else { return ptr::null_mut() };
        let meta = unsafe { book.as_ref() }.map(|b| &b.meta);
        string_out(crate::annotations::apply(s, meta, key, spine, unsafe { str_in(message) }.unwrap_or(""), now_ms))
    })
}
