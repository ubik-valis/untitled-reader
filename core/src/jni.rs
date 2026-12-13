//! JNI entry points for the Android app (`com.ubik.reader.core.Core`, see
//! `android/app/src/main/java/com/ubik/reader/core/Core.kt`). Same rules as the C interface:
//! panics are caught, and a handle (`Long`) is freed once with `free`.
//!
//! Strings cross as UTF-16 (`GetStringChars` / `NewString`), not JNI's "modified UTF-8", so
//! every character survives.

#![allow(non_snake_case, clippy::missing_safety_doc)]

use crate::epub::Book;
use crate::settings::Settings;
use jni_sys::{jbyteArray, jclass, jdouble, jint, jlong, jobjectArray, jsize, jstring, JNIEnv};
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
