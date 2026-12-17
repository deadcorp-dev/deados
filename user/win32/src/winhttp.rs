//! The local profile has no IE connection settings store. WinHTTP
//! distinguishes this from a configured connection with direct access.
use crate::SetLastError;

#[repr(C)]
pub struct ProxyConfig {
    auto_detect: i32,
    auto_config_url: *mut u16,
    proxy: *mut u16,
    bypass: *mut u16,
}

const _: () = {
    assert!(size_of::<ProxyConfig>() == 4 * size_of::<usize>());
    assert!(core::mem::offset_of!(ProxyConfig, auto_config_url) == size_of::<usize>());
    assert!(core::mem::offset_of!(ProxyConfig, bypass) == 3 * size_of::<usize>());
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpGetIEProxyConfigForCurrentUser(
    config: *mut ProxyConfig,
) -> i32 {
    unsafe { SetLastError(if config.is_null() { 87 } else { 2 }) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpGetProxyForUrl(
    session: usize,
    url: *const u16,
    options: *const core::ffi::c_void,
    proxy: *mut core::ffi::c_void,
) -> i32 {
    let error = if session == 0 {
        6
    } else if url.is_null() || options.is_null() || proxy.is_null() {
        87
    } else {
        50
    };
    unsafe { SetLastError(error) };
    0
}
