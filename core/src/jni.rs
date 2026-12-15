//! JNI entry points for the Android app (`com.ubik.reader.core.Core`, see
//! `android/app/src/main/java/com/ubik/reader/core/Core.kt`). Same rules as the C interface:
//! panics are caught, and a handle (`Long`) is freed once with `free`.
//!
//! Strings cross as UTF-16 (`GetStringChars` / `NewString`), not JNI's "modified UTF-8", so
//! every character survives.

#![allow(non_snake_case, clippy::missing_safety_doc)]

use crate::epub::Book;
use crate::settings::Settings;
use jni_sys::{jboolean, jbyteArray, jclass, jdouble, jint, jlong, jobjectArray, jsize, jstring, JNIEnv};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn set_error(e: String) {
    LAST_ERROR.with(|l| *l.borrow_mut() = Some(e));
}

unsafe fn get_string(env: *mut JNIEnv, s: jstring) -> Option<String> {
    if s.is_null() {
        return None;
    }
    unsafe {
        let f = &**env;
        let len = (f.GetStringLength?)(env, s);
        let chars = (f.GetStringChars?)(env, s, ptr::null_mut());
        if chars.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(chars, len as usize);
        let out = String::from_utf16_lossy(units);
        (f.ReleaseStringChars?)(env, s, chars);
        Some(out)
    }
}

unsafe fn new_string(env: *mut JNIEnv, s: &str) -> jstring {
    let units: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        match (**env).NewString {
            Some(f) => f(env, units.as_ptr(), units.len() as jsize),
            None => ptr::null_mut(),
        }
    }
}

fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        set_error("internal error in the reader core".into());
        fallback
    })
}

unsafe fn book<'a>(handle: jlong) -> Option<&'a Book> {
    unsafe { (handle as usize as *const Book).as_ref() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_open(
    env: *mut JNIEnv,
    _: jclass,
    path: jstring,
    origin: jstring,
) -> jlong {
    guard(0, || {
        let (Some(path), Some(origin)) = (unsafe { get_string(env, path) }, unsafe { get_string(env, origin) }) else {
            return 0;
        };
        match Book::open_path(&path, &origin) {
            Ok(b) => Box::into_raw(Box::new(b)) as usize as jlong,
            Err(e) => {
                set_error(e.to_string());
                0
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_free(_: *mut JNIEnv, _: jclass, handle: jlong) {
    if handle != 0 {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(handle as usize as *mut Book) })));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_lastError(env: *mut JNIEnv, _: jclass) -> jstring {
    match LAST_ERROR.with(|l| l.borrow().clone()) {
        Some(e) => unsafe { new_string(env, &e) },
        None => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_metadataJson(
    env: *mut JNIEnv,
    _: jclass,
    handle: jlong,
) -> jstring {
    guard(ptr::null_mut(), || match unsafe { book(handle) } {
        Some(b) => unsafe { new_string(env, &crate::json::metadata(&b.meta)) },
        None => ptr::null_mut(),
    })
}

/// The bytes for a web view request, or null when there is no such file. The media type is put
/// into `mimeOut[0]`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_resource(
    env: *mut JNIEnv,
    _: jclass,
    handle: jlong,
    path: jstring,
    mime_out: jobjectArray,
) -> jbyteArray {
    guard(ptr::null_mut(), || unsafe {
        let (Some(b), Some(path)) = (book(handle), get_string(env, path)) else {
            return ptr::null_mut();
        };
        match b.resource(&path) {
            Ok((bytes, mime)) => {
                let f = &**env;
                let Some(new_array) = f.NewByteArray else { return ptr::null_mut() };
                let arr = new_array(env, bytes.len() as jsize);
                if arr.is_null() {
                    return ptr::null_mut();
                }
                if let Some(set) = f.SetByteArrayRegion {
                    set(env, arr, 0, bytes.len() as jsize, bytes.as_ptr() as *const i8);
                }
                if !mime_out.is_null()
                    && let Some(set) = f.SetObjectArrayElement {
                        set(env, mime_out, 0, new_string(env, &mime));
                    }
                arr
            }
            Err(e) => {
                set_error(e.to_string());
                ptr::null_mut()
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_setSettings(
    env: *mut JNIEnv,
    _: jclass,
    handle: jlong,
    settings: jstring,
) {
    guard((), || unsafe {
        if let (Some(b), Some(s)) = (book(handle), get_string(env, settings)) {
            b.set_settings(Settings::parse(&s));
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_totalProgression(
    _: *mut JNIEnv,
    _: jclass,
    handle: jlong,
    spine_index: jint,
    progression: jdouble,
) -> jdouble {
    guard(0.0, || unsafe { book(handle) }.map_or(0.0, |b| b.total_progression(spine_index.max(0) as usize, progression)))
}

/// Searches the whole book: JSON for the page's `reader.searchResults`. Blocks: call it off the
/// main thread.
///
/// # Safety
/// Called by the JVM with a live book handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_search(env: *mut JNIEnv, _: jclass, handle: jlong, query: jstring) -> jstring {
    guard(ptr::null_mut(), || match (unsafe { book(handle) }, unsafe { get_string(env, query) }) {
        (Some(b), Some(q)) => unsafe { new_string(env, &b.search_json(&q)) },
        _ => ptr::null_mut(),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_statusJson(
    env: *mut JNIEnv,
    _: jclass,
    handle: jlong,
    spine_index: jint,
    page: jint,
    pages: jint,
    progression: jdouble,
) -> jstring {
    guard(ptr::null_mut(), || match unsafe { book(handle) } {
        Some(b) => unsafe { new_string(env, &b.status_json(spine_index.max(0) as usize, page as i64, pages as i64, progression)) },
        None => ptr::null_mut(),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_themesJson(env: *mut JNIEnv, _: jclass) -> jstring {
    guard(ptr::null_mut(), || unsafe { new_string(env, &crate::style::themes_json()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_looksJson(env: *mut JNIEnv, _: jclass) -> jstring {
    guard(ptr::null_mut(), || unsafe { new_string(env, &crate::style::looks_json()) })
}

// ---- Sync (see ffi_sync.rs and docs/SYNC.md) ----

use crate::sync::session::{self, Session};
use crate::sync::webdav::{Http, Request, Response, WebDavStore};
use jni_sys::{jobject, jvalue};

unsafe fn session<'a>(handle: jlong) -> Option<&'a Session> {
    unsafe { (handle as usize as *const Session).as_ref() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncOpen(env: *mut JNIEnv, _: jclass, path: jstring, device: jstring) -> jlong {
    guard(0, || {
        let (Some(path), Some(device)) = (unsafe { get_string(env, path) }, unsafe { get_string(env, device) }) else { return 0 };
        match Session::open(path, &device) {
            Ok(s) => Box::into_raw(Box::new(s)) as usize as jlong,
            Err(e) => {
                set_error(e);
                0
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncFree(_: *mut JNIEnv, _: jclass, handle: jlong) {
    if handle != 0 {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(handle as usize as *mut Session) })));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncSet(env: *mut JNIEnv, _: jclass, handle: jlong, key: jstring, value: jstring, time: jlong) {
    guard((), || {
        if let (Some(s), Some(k)) = (unsafe { session(handle) }, unsafe { get_string(env, key) }) {
            s.set(&k, unsafe { get_string(env, value) }.as_deref(), time.max(0) as u64);
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncImport(env: *mut JNIEnv, _: jclass, handle: jlong, key: jstring, value: jstring, time: jlong) {
    guard((), || {
        if let (Some(s), Some(k), Some(v)) = (unsafe { session(handle) }, unsafe { get_string(env, key) }, unsafe { get_string(env, value) }) {
            s.set_if_absent(&k, &v, time.max(0) as u64);
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncGet(env: *mut JNIEnv, _: jclass, handle: jlong, key: jstring) -> jstring {
    guard(ptr::null_mut(), || match (unsafe { session(handle) }, unsafe { get_string(env, key) }) {
        (Some(s), Some(k)) => s.get(&k).map_or(ptr::null_mut(), |v| unsafe { new_string(env, &v) }),
        _ => ptr::null_mut(),
    })
}

/// The device list (crate::sync::Session::name_device, devices_json).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncNameDevice(env: *mut JNIEnv, _: jclass, handle: jlong, kind: jstring, now_ms: jlong) {
    guard((), || {
        if let (Some(s), Some(k)) = (unsafe { session(handle) }, unsafe { get_string(env, kind) }) {
            s.name_device(&k, now_ms.max(0) as u64);
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncDevices(env: *mut JNIEnv, _: jclass, handle: jlong, now_ms: jlong) -> jstring {
    guard(ptr::null_mut(), || match unsafe { session(handle) } {
        Some(s) => unsafe { new_string(env, &s.devices_json(now_ms.max(0) as u64)) },
        None => ptr::null_mut(),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncJoinLibrary(_: *mut JNIEnv, _: jclass, handle: jlong) {
    guard((), || {
        if let Some(s) = unsafe { session(handle) } {
            s.join_library();
        }
    })
}

/// The library's details for a book file, kept in the app's cache (crate::shelf).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_shelfInfo(env: *mut JNIEnv, _: jclass, cache_dir: jstring, path: jstring) -> jstring {
    guard(ptr::null_mut(), || match (unsafe { get_string(env, cache_dir) }, unsafe { get_string(env, path) }) {
        (Some(c), Some(p)) => unsafe { new_string(env, &crate::shelf::info_json(std::path::Path::new(&c), std::path::Path::new(&p))) },
        _ => ptr::null_mut(),
    })
}

/// Dictionaries the person adds (crate::dict): add files (one path a line), look up, remove.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_dictInstall(env: *mut JNIEnv, _: jclass, dir: jstring, paths: jstring) -> jstring {
    guard(ptr::null_mut(), || match (unsafe { get_string(env, dir) }, unsafe { get_string(env, paths) }) {
        (Some(d), Some(p)) => {
            let paths: Vec<std::path::PathBuf> = p.lines().filter(|l| !l.trim().is_empty()).map(std::path::PathBuf::from).collect();
            unsafe { new_string(env, &crate::dict::install(std::path::Path::new(&d), &paths).json()) }
        }
        _ => ptr::null_mut(),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_dictLookup(env: *mut JNIEnv, _: jclass, dir: jstring, word: jstring) -> jstring {
    guard(ptr::null_mut(), || match (unsafe { get_string(env, dir) }, unsafe { get_string(env, word) }) {
        (Some(d), Some(w)) => unsafe { new_string(env, &crate::dict::lookup_json(std::path::Path::new(&d), &w)) },
        _ => ptr::null_mut(),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_dictRemove(env: *mut JNIEnv, _: jclass, dir: jstring, id: jstring) -> jboolean {
    guard(0, || match (unsafe { get_string(env, dir) }, unsafe { get_string(env, id) }) {
        (Some(d), Some(i)) => crate::dict::remove(std::path::Path::new(&d), &i) as jboolean,
        _ => 0,
    })
}

/// The library in series order, with at most one "these look like one series" suggestion.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_seriesPlan(env: *mut JNIEnv, _: jclass, books: jstring, choices: jstring) -> jstring {
    guard(ptr::null_mut(), || match (unsafe { get_string(env, books) }, unsafe { get_string(env, choices) }) {
        (Some(b), Some(c)) => unsafe { new_string(env, &crate::series::plan_json(&b, &c)) },
        _ => ptr::null_mut(),
    })
}

/// Time left: this device's reading speed (crate::pace), for the app to keep, and back.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_paceGet(env: *mut JNIEnv, _: jclass) -> jstring {
    guard(ptr::null_mut(), || unsafe { new_string(env, &crate::pace::get()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_paceSet(env: *mut JNIEnv, _: jclass, pace: jstring) {
    guard((), || crate::pace::set(&unsafe { get_string(env, pace) }.unwrap_or_default()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncBookKey(env: *mut JNIEnv, _: jclass, identifier: jstring, file: jstring) -> jstring {
    guard(ptr::null_mut(), || {
        let key = session::book_key(&unsafe { get_string(env, identifier) }.unwrap_or_default(), &unsafe { get_string(env, file) }.unwrap_or_default());
        unsafe { new_string(env, &key) }
    })
}

/// Sends requests through the app's `HttpBridge` (Kotlin), on the calling thread.
struct JniHttp {
    env: *mut JNIEnv,
    bridge: jobject,
}

impl JniHttp {
    unsafe fn call(&self, r: &Request) -> Option<Response> {
        let env = self.env;
        unsafe {
            let f = &**env;
            let class = (f.GetObjectClass?)(env, self.bridge);
            let method = (f.GetMethodID?)(env, class, c"send".as_ptr(), c"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[B)Lcom/ubik/reader/core/HttpResult;".as_ptr());
            (f.DeleteLocalRef?)(env, class);
            if method.is_null() {
                (f.ExceptionClear?)(env);
                return None;
            }
            let headers: String = r.headers.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
            let m = new_string(env, r.method);
            let u = new_string(env, &r.url);
            let h = new_string(env, &headers);
            let body = (f.NewByteArray?)(env, r.body.len() as jsize);
            (f.SetByteArrayRegion?)(env, body, 0, r.body.len() as jsize, r.body.as_ptr() as *const i8);
            let args = [jvalue { l: m }, jvalue { l: u }, jvalue { l: h }, jvalue { l: body }];
            let result = (f.CallObjectMethodA?)(env, self.bridge, method, args.as_ptr());
            for o in [m, u, h, body] {
                (f.DeleteLocalRef?)(env, o);
            }
            if (f.ExceptionCheck?)(env) != 0 {
                (f.ExceptionClear?)(env);
                return None;
            }
            if result.is_null() {
                return None;
            }
            let rc = (f.GetObjectClass?)(env, result);
            let status_id = (f.GetFieldID?)(env, rc, c"status".as_ptr(), c"I".as_ptr());
            let body_id = (f.GetFieldID?)(env, rc, c"body".as_ptr(), c"[B".as_ptr());
            (f.DeleteLocalRef?)(env, rc);
            if status_id.is_null() || body_id.is_null() {
                (f.ExceptionClear?)(env);
                (f.DeleteLocalRef?)(env, result);
                return None;
            }
            let status = (f.GetIntField?)(env, result, status_id);
            let arr = (f.GetObjectField?)(env, result, body_id) as jbyteArray;
            let mut out = Vec::new();
            if !arr.is_null() {
                let len = (f.GetArrayLength?)(env, arr);
                out = vec![0u8; len as usize];
                (f.GetByteArrayRegion?)(env, arr, 0, len, out.as_mut_ptr() as *mut i8);
                (f.DeleteLocalRef?)(env, arr);
            }
            (f.DeleteLocalRef?)(env, result);
            Some(Response { status: status.clamp(0, 999) as u16, body: out })
        }
    }
}

impl Http for JniHttp {
    fn send(&self, r: &Request) -> Result<Response, String> {
        unsafe { self.call(r) }.ok_or_else(|| "The server can't be reached".to_string())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncRunWebDav(
    env: *mut JNIEnv,
    _: jclass,
    handle: jlong,
    url: jstring,
    user: jstring,
    password: jstring,
    now: jlong,
    bridge: jobject,
) -> jstring {
    let json = guard(r#"{"ok":false,"error":"storage","message":"internal error"}"#.to_string(), || {
        let (Some(s), Some(url)) = (unsafe { session(handle) }, unsafe { get_string(env, url) }) else {
            return r#"{"ok":false,"error":"storage","message":"missing arguments"}"#.to_string();
        };
        let user = unsafe { get_string(env, user) }.unwrap_or_default();
        let password = unsafe { get_string(env, password) }.unwrap_or_default();
        match WebDavStore::new(&url, &user, &password, JniHttp { env, bridge }) {
            Ok(store) => s.run(&store, now.max(0) as u64).json(),
            Err(e) => crate::ffi_sync::address_message(e),
        }
    });
    unsafe { new_string(env, &json) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncPresetsJson(env: *mut JNIEnv, _: jclass) -> jstring {
    guard(ptr::null_mut(), || unsafe { new_string(env, &crate::sync::setup::presets_json()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncPresetAddress(env: *mut JNIEnv, _: jclass, id: jstring, server: jstring, user: jstring) -> jstring {
    guard(ptr::null_mut(), || {
        let get = |s| unsafe { get_string(env, s) }.unwrap_or_default();
        let json = crate::ffi_sync::preset_address(&get(id), &get(server), &get(user));
        unsafe { new_string(env, &json) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_syncCheckWebDav(env: *mut JNIEnv, _: jclass, handle: jlong, url: jstring, user: jstring, password: jstring, bridge: jobject) -> jstring {
    let json = guard(r#"{"ok":false,"message":"internal error"}"#.to_string(), || {
        let (Some(s), Some(url)) = (unsafe { session(handle) }, unsafe { get_string(env, url) }) else {
            return r#"{"ok":false,"message":"missing arguments"}"#.to_string();
        };
        let user = unsafe { get_string(env, user) }.unwrap_or_default();
        let password = unsafe { get_string(env, password) }.unwrap_or_default();
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        match WebDavStore::new(&url, &user, &password, JniHttp { env, bridge }) {
            Ok(store) => crate::sync::setup::check_store(&store, &s.device(), nonce).json(),
            Err(e) => crate::ffi_sync::address_message(e),
        }
    });
    unsafe { new_string(env, &json) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_readingRecord(env: *mut JNIEnv, _: jclass, handle: jlong, date: jstring, hour: jint, book: jstring, seconds: jlong, time: jlong) {
    guard((), || {
        if let (Some(s), Some(d), Some(b)) = (unsafe { session(handle) }, unsafe { get_string(env, date) }, unsafe { get_string(env, book) }) {
            crate::reading::record(s, &d, hour.clamp(0, 99) as u32, &b, seconds.max(0) as u64, time.max(0) as u64);
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_readingRecordManual(env: *mut JNIEnv, _: jclass, handle: jlong, date: jstring, book: jstring, seconds: jlong, time: jlong) {
    guard((), || {
        if let (Some(s), Some(d), Some(b)) = (unsafe { session(handle) }, unsafe { get_string(env, date) }, unsafe { get_string(env, book) }) {
            crate::reading::record_manual(s, &d, &b, seconds.max(0) as u64, time.max(0) as u64);
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_readingSummary(env: *mut JNIEnv, _: jclass, handle: jlong, date: jstring, hour: jint) -> jstring {
    guard(ptr::null_mut(), || {
        let (Some(s), Some(d)) = (unsafe { session(handle) }, unsafe { get_string(env, date) }) else { return ptr::null_mut() };
        let values = s.values();
        crate::reading::reading_day(&values, &d, hour.clamp(0, 99) as u32)
            .and_then(|day| crate::reading::summary(&values, &day))
            .map_or(ptr::null_mut(), |sum| unsafe { new_string(env, &sum.json()) })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_readingDeleteHistory(_: *mut JNIEnv, _: jclass, handle: jlong, time: jlong) {
    guard((), || {
        if let Some(s) = unsafe { session(handle) } {
            crate::reading::delete_history(s, time.max(0) as u64);
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_ubik_reader_core_Core_annotations(env: *mut JNIEnv, _: jclass, handle: jlong, book_handle: jlong, key: jstring, spine: jint, message: jstring, time: jlong) -> jstring {
    guard(ptr::null_mut(), || {
        let (Some(s), Some(k)) = (unsafe { session(handle) }, unsafe { get_string(env, key) }) else { return ptr::null_mut() };
        let msg = unsafe { get_string(env, message) }.unwrap_or_default();
        let meta = unsafe { book(book_handle) }.map(|b| &b.meta);
        let out = crate::annotations::apply(s, meta, &k, spine.max(0) as u32, &msg, time.max(0) as u64);
        unsafe { new_string(env, &out) }
    })
}
