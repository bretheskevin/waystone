use std::ffi::CString;
use std::sync::Mutex;

use waystone_core::path::path_segment;
use waystone_core::users::user_json;
use waystone_ffi::users_abi::{
    ws_user_base_url, ws_user_json, ws_user_name_from_json, ws_user_slug,
};

mod common;
use common::{last_error_string, take_buf, take_str};

static ERROR_TEST_LOCK: Mutex<()> = Mutex::new(());

fn slug_of(name: &str) -> Option<String> {
    let c = CString::new(name).unwrap();
    let p = unsafe { ws_user_slug(c.as_ptr()) };
    (!p.is_null()).then(|| unsafe { take_str(p) })
}

#[test]
fn slug_matches_core() {
    assert_eq!(slug_of("kevin").as_deref(), Some("kevin"));
    assert_eq!(slug_of("Kévin"), Some(path_segment("Kévin")));
    assert_eq!(slug_of("  Bob  ").as_deref(), Some("Bob"));
}

#[test]
fn slug_of_blank_name_is_null_with_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for name in ["", "   "] {
        assert_eq!(slug_of(name), None);
        assert!(last_error_string().contains("empty"));
    }
}

#[test]
fn slug_of_null_or_bad_utf8_is_null_with_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert!(unsafe { ws_user_slug(std::ptr::null()) }.is_null());
    assert!(last_error_string().contains("null"));
    let bad = CString::new(vec![0xffu8, 0xfe]).unwrap();
    assert!(unsafe { ws_user_slug(bad.as_ptr()) }.is_null());
    assert!(!last_error_string().is_empty());
}

#[test]
fn base_url_appends_users_and_slug() {
    let slug = CString::new("kevin").unwrap();
    for server in ["https://h/dav", "https://h/dav/"] {
        let server = CString::new(server).unwrap();
        let url = unsafe { take_str(ws_user_base_url(server.as_ptr(), slug.as_ptr())) };
        assert_eq!(url, "https://h/dav/users/kevin");
    }
}

#[test]
fn base_url_null_argument_is_null_with_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let s = CString::new("x").unwrap();
    for (a, b) in [
        (std::ptr::null(), s.as_ptr()),
        (s.as_ptr(), std::ptr::null()),
    ] {
        assert!(unsafe { ws_user_base_url(a, b) }.is_null());
        assert!(last_error_string().contains("null"));
    }
}

#[test]
fn json_round_trips_through_the_abi() {
    let name = CString::new(" Kévin ").unwrap();
    let bytes = unsafe { take_buf(ws_user_json(name.as_ptr())) };
    assert_eq!(bytes, user_json("Kévin"));

    let back = unsafe { take_str(ws_user_name_from_json(bytes.as_ptr(), bytes.len())) };
    assert_eq!(back, "Kévin");
}

#[test]
fn json_of_null_name_is_null_with_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let buf = unsafe { ws_user_json(std::ptr::null()) };
    assert!(buf.ptr.is_null());
    assert!(last_error_string().contains("null"));
}

#[test]
fn name_from_garbage_or_null_is_null() {
    let garbage = b"not json";
    assert!(unsafe { ws_user_name_from_json(garbage.as_ptr(), garbage.len()) }.is_null());
    assert!(unsafe { ws_user_name_from_json(std::ptr::null(), 0) }.is_null());
    assert!(unsafe { ws_user_name_from_json(std::ptr::null(), 5) }.is_null());
}
