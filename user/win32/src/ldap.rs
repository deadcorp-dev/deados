//! WinLDAP and WinBER use cdecl even on i386. No directory transport or
//! message allocator is installed. Never hand callers a synthetic session.
use core::{ffi::c_void, ptr::null_mut};
type Ptr = *mut c_void;
const NOT_SUPPORTED: u32 = 0x5c;
const PARAM_ERROR: u32 = 0x59;
fn unavailable<T>() -> *mut T {
    unsafe { crate::SetLastError(50) };
    null_mut()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_err2string(code: u32) -> *const u8 {
    match code {
        0 => c"Success",
        NOT_SUPPORTED => c"Not Supported",
        PARAM_ERROR => c"Parameter Error",
        0x51 => c"Server Down",
        _ => c"Unknown Error",
    }
    .as_ptr()
    .cast()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_init(_: *const u8, _: u32) -> Ptr {
    unavailable()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_set_option(_: Ptr, _: i32, _: *const c_void) -> u32 {
    NOT_SUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_simple_bind_s(_: Ptr, _: *const u8, _: *const u8) -> u32 {
    NOT_SUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_search_s(
    _: Ptr,
    _: *const u8,
    _: u32,
    _: *const u8,
    _: *const *const u8,
    _: u32,
    messages: *mut Ptr,
) -> u32 {
    if messages.is_null() {
        return PARAM_ERROR;
    }
    unsafe { messages.write(null_mut()) };
    NOT_SUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_unbind_s(_: Ptr) -> u32 {
    PARAM_ERROR
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_first_entry(_: Ptr, _: Ptr) -> Ptr {
    unavailable()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_next_entry(_: Ptr, _: Ptr) -> Ptr {
    unavailable()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_get_dn(_: Ptr, _: Ptr) -> *mut u8 {
    unavailable()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_first_attribute(_: Ptr, _: Ptr, ber: *mut Ptr) -> *mut u8 {
    if !ber.is_null() {
        unsafe { ber.write(null_mut()) }
    }
    unavailable()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_next_attribute(_: Ptr, _: Ptr, _: Ptr) -> *mut u8 {
    unavailable()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_get_values_len(_: Ptr, _: Ptr, _: *const u8) -> *mut Ptr {
    unavailable()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_value_free_len(_: *mut Ptr) -> u32 {
    PARAM_ERROR
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_msgfree(_: Ptr) -> u32 {
    PARAM_ERROR
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ldap_memfree(p: *mut u8) {
    if !p.is_null() {
        unsafe { crate::SetLastError(87) }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn ber_free(p: Ptr, _: i32) {
    if !p.is_null() {
        unsafe { crate::SetLastError(87) }
    }
}
