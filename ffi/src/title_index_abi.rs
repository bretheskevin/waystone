use crate::adapter_abi::{cstr_arg, parse_system_ptr};
use crate::buffer::{WsBuf, owned_c_string};
use crate::crypto_abi::WsVault;
use crate::error::{catch_and_set_error, set_last_error};
use core::ffi::c_char;
use waystone_core::title_index;

/// Seals a title index from `lines` (UTF-8, one `"<TID>\t<name>\n"` per title).
/// Returns a null buffer (last error set) on a null pointer, bad UTF-8 or a crypto failure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ws_title_index_encode(
    vault: *const WsVault,
    device_id: *const c_char,
    lines: *const c_char,
) -> WsBuf {
    if vault.is_null() {
        set_last_error("null pointer argument");
        return WsBuf::null();
    }
    catch_and_set_error(|| {
        // SAFETY: non-null (checked); a live vault per FFI contract.
        let vault = unsafe { &*vault };
        let device_id = unsafe { cstr_arg(device_id)? };
        let titles = title_index::parse_title_lines(unsafe { cstr_arg(lines)? });
        let bytes = title_index::encode(vault, device_id, titles)?;
        Ok(WsBuf::from_vec(bytes))
    })
    .unwrap_or_else(WsBuf::null)
}

/// Remote path of `device_id`'s title index for `system`. Free with `ws_string_free`.
/// Returns null (last error set) on a null pointer, bad UTF-8 or an unknown system.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ws_title_index_path(
    vault: *const WsVault,
    system: *const c_char,
    device_id: *const c_char,
) -> *mut c_char {
    if vault.is_null() {
        set_last_error("null pointer argument");
        return core::ptr::null_mut();
    }
    let Some(system) = parse_system_ptr(system) else {
        return core::ptr::null_mut();
    };
    catch_and_set_error(|| {
        // SAFETY: non-null (checked); a live vault per FFI contract.
        let vault = unsafe { &*vault };
        let device_id = unsafe { cstr_arg(device_id)? };
        Ok(owned_c_string(title_index::index_path(
            vault, system, device_id,
        )))
    })
    .unwrap_or(core::ptr::null_mut())
}
