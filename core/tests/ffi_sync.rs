//! The C sync interface, as the apps call it.

use std::ffi::{CStr, CString, c_char, c_void};

use reader_core::ffi::rc_string_free;
use reader_core::ffi_sync::*;

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

unsafe fn take(p: *mut c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string();
    unsafe { rc_string_free(p) };
    Some(s)
}

unsafe extern "C" fn unreachable_server(_: *mut c_void, _: *const c_char, _: *const c_char, _: *const c_char, _: *const u8, _: usize, _: *mut RcHttpResponse) -> i32 {
    1
}

unsafe extern "C" fn refusing_server(_: *mut c_void, _: *const c_char, _: *const c_char, _: *const c_char, _: *const u8, _: usize, r: *mut RcHttpResponse) -> i32 {
    unsafe { rc_http_respond(r, 401, std::ptr::null(), 0) };
    0
}

#[test]
fn sync_through_the_c_interface() {
    let d = std::env::temp_dir().join(format!("ur-ffi-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let folder = c(d.join("cloud").to_str().unwrap());
    unsafe {
        let a = rc_sync_open(c(d.join("a.txt").to_str().unwrap()).as_ptr(), c("device-a").as_ptr());
        let b = rc_sync_open(c(d.join("b.txt").to_str().unwrap()).as_ptr(), c("device-b").as_ptr());
        assert!(!a.is_null() && !b.is_null());
        assert!(rc_sync_open(c("x").as_ptr(), c("Bad Name").as_ptr()).is_null());
        let key = take(rc_sync_book_key(c("urn:uuid:1").as_ptr(), c("a.epub").as_ptr())).unwrap();
        assert_eq!(key, "pos/id:urn:uuid:1");
        rc_sync_set(a, c(&key).as_ptr(), c("2 0.50000").as_ptr(), 1_000);
        rc_sync_import(b, c(&key).as_ptr(), c("0 0.10000").as_ptr(), 0);
        let out = take(rc_sync_run_folder(a, folder.as_ptr(), 2_000)).unwrap();
        assert!(out.starts_with(r#"{"ok":true"#), "{out}");
        let out = take(rc_sync_run_folder(b, folder.as_ptr(), 3_000)).unwrap();
        assert!(out.contains(r#""devices":2"#), "{out}");
        assert_eq!(take(rc_sync_get(b, c(&key).as_ptr())).as_deref(), Some("2 0.50000"));
        assert_eq!(take(rc_sync_get(b, c("nothing").as_ptr())), None);

        let url = c("https://dav.test/x/");
        let out = take(rc_sync_run_webdav(a, url.as_ptr(), c("u").as_ptr(), c("p").as_ptr(), 4_000, Some(unreachable_server), std::ptr::null_mut())).unwrap();
        assert!(out.contains("can't be reached"), "{out}");
        let out = take(rc_sync_run_webdav(a, url.as_ptr(), c("u").as_ptr(), c("p").as_ptr(), 4_000, Some(refusing_server), std::ptr::null_mut())).unwrap();
        assert!(out.contains("password"), "{out}");
        let out = take(rc_sync_run_webdav(a, c("http://dav.test/").as_ptr(), c("u").as_ptr(), c("p").as_ptr(), 4_000, Some(refusing_server), std::ptr::null_mut())).unwrap();
        assert!(out.contains(r#""error":"address""#), "{out}");
        rc_sync_free(a);
        rc_sync_free(b);
    }
    let _ = std::fs::remove_dir_all(&d);
}
