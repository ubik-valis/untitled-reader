//! The C interface the Apple and Windows apps call for search, text settings and updates: right
//! answers for good input, and no crash (null answers instead) for missing or broken input.
mod common;
use common::*;
use reader_core::ffi::*;
use std::ffi::{c_char, CStr, CString};
use std::ptr;

fn take(p: *mut c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string();
    unsafe { rc_string_free(p) };
    Some(s)
}

fn open(bytes: Vec<u8>) -> (*mut reader_core::Book, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!("ffi-book-{}-{}.epub", std::process::id(), bytes.len()));
    std::fs::write(&path, bytes).unwrap();
    let p = CString::new(path.to_str().unwrap()).unwrap();
    let origin = CString::new("readerbook://book").unwrap();
    let book = unsafe { rc_book_open(p.as_ptr(), origin.as_ptr()) };
    assert!(!book.is_null());
    (book, path)
}

#[test]
fn search_through_the_c_interface() {
    let (book, path) = open(novel("C search", 2, 2000));
    let q = CString::new("keeper").unwrap();
    let answer = take(unsafe { rc_book_search(book, q.as_ptr()) }).expect("an answer");
    assert!(answer.starts_with("{\"query\":\"keeper\",\"hits\":[{\"spine\":"), "{answer}");
    // Missing pieces give no answer, never a crash.
    assert!(take(unsafe { rc_book_search(ptr::null(), q.as_ptr()) }).is_none());
    assert!(take(unsafe { rc_book_search(book, ptr::null()) }).is_none());
    // Not UTF-8 (an app bug): no answer.
    let bad = [0xffu8, 0xfe, 0];
    assert!(take(unsafe { rc_book_search(book, bad.as_ptr() as *const c_char) }).is_none());
    unsafe { rc_book_free(book) };
    let _ = std::fs::remove_file(path);
}

#[test]
fn text_settings_through_the_c_interface_reach_the_page_styles() {
    let (book, path) = open(novel("C settings", 1, 500));
    let css = |b: *mut reader_core::Book| {
        unsafe { &*b }.resource("/__reader/settings.css").map(|(bytes, _)| String::from_utf8(bytes).unwrap()).unwrap()
    };
    let s = CString::new("font_size=24;font=serif;publisher=0;theme=night").unwrap();
    unsafe { rc_book_set_settings(book, s.as_ptr()) };
    let got = css(book);
    assert!(got.contains("--r-font-size:24px") && got.contains("--r-set-font:serif") && got.contains("--r-set-publisher:0"), "{got}");
    // Null settings or a null book change nothing and don't crash.
    unsafe { rc_book_set_settings(book, ptr::null()) };
    unsafe { rc_book_set_settings(ptr::null(), s.as_ptr()) };
    assert_eq!(css(book), got);
    unsafe { rc_book_free(book) };
    unsafe { rc_book_free(ptr::null_mut()) };
    let _ = std::fs::remove_file(path);
}

#[test]
fn update_calls_survive_missing_input() {
    let empty = CString::new("").unwrap();
    // Without our key built in, or with nothing signed, there is never an update to install.
    let answer = take(unsafe { rc_update_check(ptr::null(), 0, ptr::null(), ptr::null(), ptr::null()) });
    let a = answer.expect("an answer");
    assert!(a == "{\"status\":\"off\"}" || a.starts_with("{\"status\":\"invalid\""), "{a}");
    assert!(!unsafe { rc_update_file_matches(ptr::null(), empty.as_ptr()) });
    assert!(!unsafe { rc_update_file_matches(empty.as_ptr(), ptr::null()) });
}
