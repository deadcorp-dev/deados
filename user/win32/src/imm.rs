//! The installed US keyboard layout has no IME or associated contexts.
use crate::Handle;
use core::ffi::c_void;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetContext(_: Handle) -> Handle {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmAssociateContext(_: Handle, _: Handle) -> Handle {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmReleaseContext(_: Handle, _: Handle) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetIMEFileNameA(_: Handle, _: *mut u8, _: u32) -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetCandidateListW(
    _: Handle,
    _: u32,
    _: *mut c_void,
    _: u32,
) -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetCompositionStringW(
    _: Handle,
    _: u32,
    _: *mut c_void,
    _: u32,
) -> i32 {
    -1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmNotifyIME(_: Handle, _: u32, _: u32, _: u32) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCompositionWindow(_: Handle, _: *const c_void) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCandidateWindow(_: Handle, _: *const c_void) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCompositionStringW(
    _: Handle,
    _: u32,
    _: *const c_void,
    _: u32,
    _: *const c_void,
    _: u32,
) -> i32 {
    0
}
