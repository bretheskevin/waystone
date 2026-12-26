use crate::buffer::{WsBuf, owned_c_string};
use crate::crypto_abi::WsVault;
use crate::error::{catch_and_set_error, set_last_error};
use alloc::boxed::Box;
use alloc::format;
use core::ffi::{CStr, c_char};
use waystone_core::model::SystemId;
use waystone_core::title_index;

fn c_str<'a>(ptr: *const c_char) -> Result<&'a str, Box<dyn core::error::Error>> {
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|e| Box::new(e) as Box<dyn core::error::Error>)
}

/// Seals a title index from `lines` (UTF-8, one `"<TID>\t<name>\n"` per title).
/// Returns a null buffer (last error set) on a null pointer, bad UTF-8 or a crypto failure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ws_title_index_encode(
    vault: *const WsVault,
    device_id: *const c_char,
    lines: *const c_char,
) -> WsBuf {
    if vault.is_null() || device_id.is_null() || lines.is_null() {
        set_last_error("null pointer argument");
        return WsBuf::null();
    }
    catch_and_set_error(|| {
        let vault = unsafe { &*vault };
        let device_id = c_str(device_id)?;
        let titles = title_index::parse_title_lines(c_str(lines)?);
        let bytes = title_index::encode(vault, device_id, &titles)?;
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
    if vault.is_null() || system.is_null() || device_id.is_null() {
        set_last_error("null pointer argument");
        return core::ptr::null_mut();
    }
    catch_and_set_error(|| {
        let vault = unsafe { &*vault };
        let system_str = c_str(system)?;
        let system =
            SystemId::parse(system_str).ok_or_else(|| format!("unknown system: {system_str}"))?;
        let device_id = c_str(device_id)?;
        Ok(owned_c_string(title_index::index_path(
            vault, system, device_id,
        )))
    })
    .unwrap_or(core::ptr::null_mut())
}
