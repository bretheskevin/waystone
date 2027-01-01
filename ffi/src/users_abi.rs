use crate::adapter_abi::cstr_arg;
use crate::buffer::{WsBuf, owned_c_string};
use crate::error::catch_and_set_error;
use core::ffi::c_char;
use waystone_core::users;

/// Folder name (`users/<slug>`) of the user called `name` (trimmed). Free with `ws_string_free`.
/// Returns null (last error set) on a blank name, a null pointer or bad UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ws_user_slug(name: *const c_char) -> *mut c_char {
    catch_and_set_error(|| {
        let name = unsafe { cstr_arg(name)? };
        let slug = users::user_slug(name).ok_or("user name must not be empty")?;
        Ok(owned_c_string(slug))
    })
    .unwrap_or(core::ptr::null_mut())
}

/// WebDAV base URL of a user's save space: `<server_url>/users/<slug>`. Free with
/// `ws_string_free`. Returns null (last error set) on a null pointer or bad UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ws_user_base_url(
    server_url: *const c_char,
    slug: *const c_char,
) -> *mut c_char {
    catch_and_set_error(|| {
        let server_url = unsafe { cstr_arg(server_url)? };
        let slug = unsafe { cstr_arg(slug)? };
        Ok(owned_c_string(users::user_base_url(server_url, slug)))
    })
    .unwrap_or(core::ptr::null_mut())
}

/// Contents of a user's `user.json` (`{"name":"<trimmed name>"}`). Free with `ws_buf_free`.
/// Returns a null buffer (last error set) on a null pointer or bad UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ws_user_json(name: *const c_char) -> WsBuf {
    catch_and_set_error(|| {
        let name = unsafe { cstr_arg(name)? };
        Ok(WsBuf::from_vec(users::user_json(name)))
    })
    .unwrap_or_else(WsBuf::null)
}

/// Display name stored in a `user.json` of `len` bytes at `ptr`. Free with `ws_string_free`.
/// Returns null when the bytes hold no name (unreadable JSON or a blank name); a null `ptr`
/// also sets the last error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ws_user_name_from_json(ptr: *const u8, len: usize) -> *mut c_char {
    catch_and_set_error(|| {
        if ptr.is_null() {
            return Err("null pointer argument".into());
        }
        // SAFETY: non-null (checked); `ptr` points to `len` readable bytes per FFI contract.
        let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
        Ok(users::user_name_from_json(bytes).map_or(core::ptr::null_mut(), owned_c_string))
    })
    .unwrap_or(core::ptr::null_mut())
}
