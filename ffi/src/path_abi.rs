use crate::adapter_abi::cstr_arg;
use crate::buffer::owned_c_string;
use crate::error::catch_and_set_error;
use core::ffi::c_char;
use waystone_core::path::path_segment;

/// Server path segment for `name` (kept when safe, else a readable slug plus a hash suffix).
/// Free with `ws_string_free`. Returns null (last error set) on a null pointer or bad UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ws_path_segment(name: *const c_char) -> *mut c_char {
    catch_and_set_error(|| {
        let name = unsafe { cstr_arg(name)? };
        Ok(owned_c_string(path_segment(name)))
    })
    .unwrap_or(core::ptr::null_mut())
}
