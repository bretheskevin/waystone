use std::ffi::{CStr, CString};
use std::sync::Mutex;

use waystone_core::crypto::Vault;
use waystone_core::title_index;
use waystone_ffi::buffer::{WsBuf, ws_buf_free, ws_string_free};
use waystone_ffi::crypto_abi::{ws_vault_free, ws_vault_from_mdk, ws_vault_plain};
use waystone_ffi::error::ws_last_error;
use waystone_ffi::title_index_abi::{ws_title_index_encode, ws_title_index_path};

static ERROR_TEST_LOCK: Mutex<()> = Mutex::new(());

const LINES: &str =
    "0100000000010000\tSuper Mario Odyssey\n01006a800016e000\tSmash\nnot-a-tid\tIgnored\n";

fn buf_bytes(buf: &WsBuf) -> Vec<u8> {
    assert!(!buf.ptr.is_null());
    unsafe { std::slice::from_raw_parts(buf.ptr, buf.len) }.to_vec()
}

fn last_error() -> String {
    let err = unsafe { ws_last_error() };
    assert!(!err.is_null());
    unsafe { CStr::from_ptr(err) }.to_str().unwrap().to_string()
}

#[test]
fn encode_with_plain_vault_returns_json_with_parsed_titles() {
    let vault = unsafe { ws_vault_plain() };
    let device = CString::new("dev1").unwrap();
    let lines = CString::new(LINES).unwrap();

    let buf = unsafe { ws_title_index_encode(vault, device.as_ptr(), lines.as_ptr()) };
    let bytes = buf_bytes(&buf);
    unsafe { ws_buf_free(buf) };
    unsafe { ws_vault_free(vault) };

    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["device_id"], "dev1");
    let titles = json["titles"].as_object().unwrap();
    assert_eq!(titles.len(), 2);
    assert_eq!(titles["0100000000010000"], "Super Mario Odyssey");
    assert_eq!(titles["01006A800016E000"], "Smash");
}

#[test]
fn encode_with_encrypted_vault_decodes_through_core() {
    let mdk = [7u8; 32];
    let vault = unsafe { ws_vault_from_mdk(mdk.as_ptr(), mdk.len()) };
    let device = CString::new("dev1").unwrap();
    let lines = CString::new(LINES).unwrap();

    let buf = unsafe { ws_title_index_encode(vault, device.as_ptr(), lines.as_ptr()) };
    let bytes = buf_bytes(&buf);
    unsafe { ws_buf_free(buf) };
    unsafe { ws_vault_free(vault) };

    assert!(serde_json::from_slice::<serde_json::Value>(&bytes).is_err());
    let index = title_index::decode(&Vault::from_mdk(mdk), &bytes).unwrap();
    assert_eq!(index.device_id, "dev1");
    assert_eq!(index.titles.len(), 2);
    assert_eq!(index.titles["01006A800016E000"], "Smash");
}

#[test]
fn encode_null_arguments_return_null_and_set_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let vault = unsafe { ws_vault_plain() };
    let device = CString::new("dev1").unwrap();
    let lines = CString::new(LINES).unwrap();

    for (v, d, l) in [
        (std::ptr::null(), device.as_ptr(), lines.as_ptr()),
        (vault as *const _, std::ptr::null(), lines.as_ptr()),
        (vault as *const _, device.as_ptr(), std::ptr::null()),
    ] {
        let buf = unsafe { ws_title_index_encode(v, d, l) };
        assert!(buf.ptr.is_null());
        assert!(last_error().contains("null"));
    }
    unsafe { ws_vault_free(vault) };
}

#[test]
fn encode_invalid_utf8_returns_null_and_sets_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let vault = unsafe { ws_vault_plain() };
    let device = CString::new("dev1").unwrap();
    let lines = CString::new(vec![0xffu8, 0xfe, b'\t', b'x']).unwrap();

    let buf = unsafe { ws_title_index_encode(vault, device.as_ptr(), lines.as_ptr()) };
    unsafe { ws_vault_free(vault) };

    assert!(buf.ptr.is_null());
    assert!(!last_error().is_empty());
}

#[test]
fn path_for_switch_with_plain_vault() {
    let vault = unsafe { ws_vault_plain() };
    let system = CString::new("switch").unwrap();
    let device = CString::new("dev1").unwrap();

    let path = unsafe { ws_title_index_path(vault, system.as_ptr(), device.as_ptr()) };
    assert!(!path.is_null());
    let s = unsafe { CStr::from_ptr(path) }
        .to_str()
        .unwrap()
        .to_string();
    unsafe { ws_string_free(path) };
    unsafe { ws_vault_free(vault) };

    assert_eq!(s, "switch/_titles/dev1.json");
}

#[test]
fn path_for_unknown_system_returns_null_and_sets_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let vault = unsafe { ws_vault_plain() };
    let system = CString::new("gamecube").unwrap();
    let device = CString::new("dev1").unwrap();

    let path = unsafe { ws_title_index_path(vault, system.as_ptr(), device.as_ptr()) };
    unsafe { ws_vault_free(vault) };

    assert!(path.is_null());
    assert!(last_error().contains("gamecube"));
}

#[test]
fn path_null_arguments_return_null_and_set_error() {
    let _guard = ERROR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let system = CString::new("switch").unwrap();

    let path = unsafe { ws_title_index_path(std::ptr::null(), system.as_ptr(), std::ptr::null()) };

    assert!(path.is_null());
    assert!(last_error().contains("null"));
}
