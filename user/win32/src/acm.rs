//! No installable Audio Compression Manager drivers or stream handles.
//! Wave output and WASAPI do not provide compressed format conversion.
use crate::Handle;
use core::ffi::c_void;
const NOT_SUPPORTED: u32 = 8;
const INVALID_HANDLE: u32 = 5;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn acmFormatSuggest(
    _driver: Handle,
    _src: *const c_void,
    _dest: *mut c_void,
    _bytes: u32,
    _flags: u32,
) -> u32 {
    NOT_SUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn acmFormatTagDetailsW(
    _driver: Handle,
    _details: *mut c_void,
    _flags: u32,
) -> u32 {
    NOT_SUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn acmStreamOpen(
    _stream: *mut Handle,
    _driver: Handle,
    _src: *const c_void,
    _dest: *const c_void,
    _filter: *const c_void,
    _callback: usize,
    _instance: usize,
    _flags: u32,
) -> u32 {
    NOT_SUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn acmStreamClose(_stream: Handle, _flags: u32) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn acmStreamConvert(
    _stream: Handle,
    _header: *mut c_void,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn acmStreamPrepareHeader(
    _stream: Handle,
    _header: *mut c_void,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn acmStreamUnprepareHeader(
    _stream: Handle,
    _header: *mut c_void,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
