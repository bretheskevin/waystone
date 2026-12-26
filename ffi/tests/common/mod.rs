//! Helpers shared by the FFI integration tests: each test file is its own crate (`mod common;`).
#![allow(dead_code)]

use std::ffi::{CStr, c_char};
use waystone_ffi::buffer::{WsBuf, ws_buf_free, ws_string_free};
use waystone_ffi::error::ws_last_error;

/// Copies a non-null FFI buffer out, then frees it.
pub unsafe fn take_buf(buf: WsBuf) -> Vec<u8> {
    assert!(!buf.ptr.is_null());
    let v = unsafe { std::slice::from_raw_parts(buf.ptr, buf.len) }.to_vec();
    unsafe { ws_buf_free(buf) };
    v
}

/// Copies a non-null FFI string out, then frees it.
pub unsafe fn take_str(p: *mut c_char) -> String {
    assert!(!p.is_null());
    let s = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string();
    unsafe { ws_string_free(p) };
    s
}

pub fn last_error_string() -> String {
    let err = unsafe { ws_last_error() };
    assert!(!err.is_null());
    unsafe { CStr::from_ptr(err) }.to_str().unwrap().to_string()
}
