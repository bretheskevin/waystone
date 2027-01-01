use std::ffi::CString;
use std::sync::Mutex;

use waystone_ffi::title_index_abi::{ws_title_index_encode, ws_title_index_path};

mod common;
use common::{last_error_string, take_buf, take_str};

static ERROR_TEST_LOCK: Mutex<()> = Mutex::new(());

const LINES: &str =
    "0100000000010000\tSuper Mario Odyssey\n01006a800016e000\tSmash\nnot-a-tid\tIgnored\n";

#[test]
fn encode_returns_json_with_parsed_titles() {
    let device = CString::new("dev1").unwrap();
    let lines = CString::new(LINES).unwrap();

    let bytes = unsafe { take_buf(ws_title_index_encode(device.as_ptr(), lines.as_ptr())) };

    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["device_id"], "dev1");
    let titles = json["titles"].as_object().unwrap();
    assert_eq!(titles.len(), 2);
    assert_eq!(titles["0100000000010000"], "Super Mario Odyssey");
    assert_eq!(titles["01006A800016E000"], "Smash");
}

#[test]
fn encode_null_arguments_return_null_and_set_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let device = CString::new("dev1").unwrap();
    let lines = CString::new(LINES).unwrap();

    for (d, l) in [
        (std::ptr::null(), lines.as_ptr()),
        (device.as_ptr(), std::ptr::null()),
    ] {
        let buf = unsafe { ws_title_index_encode(d, l) };
        assert!(buf.ptr.is_null());
        assert!(last_error_string().contains("null"));
    }
}

#[test]
fn encode_invalid_utf8_returns_null_and_sets_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let device = CString::new("dev1").unwrap();
    let lines = CString::new(vec![0xffu8, 0xfe, b'\t', b'x']).unwrap();

    let buf = unsafe { ws_title_index_encode(device.as_ptr(), lines.as_ptr()) };

    assert!(buf.ptr.is_null());
    assert!(!last_error_string().is_empty());
}

#[test]
fn path_for_switch() {
    let system = CString::new("switch").unwrap();
    let device = CString::new("dev1").unwrap();

    let s = unsafe { take_str(ws_title_index_path(system.as_ptr(), device.as_ptr())) };

    assert_eq!(s, "switch/_titles/dev1.json");
}

#[test]
fn path_for_unknown_system_returns_null_and_sets_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let system = CString::new("gamecube").unwrap();
    let device = CString::new("dev1").unwrap();

    let path = unsafe { ws_title_index_path(system.as_ptr(), device.as_ptr()) };

    assert!(path.is_null());
    assert!(last_error_string().contains("gamecube"));
}

#[test]
fn path_null_arguments_return_null_and_set_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let system = CString::new("switch").unwrap();

    let path = unsafe { ws_title_index_path(system.as_ptr(), std::ptr::null()) };

    assert!(path.is_null());
    assert!(last_error_string().contains("null"));
}
