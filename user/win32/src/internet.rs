//! Offline profile. There is no HTTP transport or internet handle table.
//! Distinguish unsupported session setup from invalid dependent handles.
use crate::{Handle, SetLastError};
use core::ffi::c_void;
fn unsupported() -> i32 {
    unsafe { SetLastError(50) };
    0
}
fn invalid() -> i32 {
    unsafe { SetLastError(6) };
    0
}
type Text = *const u16;
type Buffer = *mut c_void;
type Count = *mut u32;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetOpenW(_: Text, _: u32, _: Text, _: Text, _: u32) -> Handle {
    unsupported() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpOpen(_: Text, _: u32, _: Text, _: Text, _: u32) -> Handle {
    unsupported() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetCrackUrlW(_: Text, _: u32, _: u32, _: Buffer) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpCrackUrl(_: Text, _: u32, _: u32, _: Buffer) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetConnectW(
    _: Handle,
    _: Text,
    _: u16,
    _: Text,
    _: Text,
    _: u32,
    _: u32,
    _: usize,
) -> Handle {
    invalid() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpConnect(_: Handle, _: Text, _: u16, _: u32) -> Handle {
    invalid() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HttpOpenRequestW(
    _: Handle,
    _: Text,
    _: Text,
    _: Text,
    _: Text,
    _: *const Text,
    _: u32,
    _: usize,
) -> Handle {
    invalid() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpOpenRequest(
    _: Handle,
    _: Text,
    _: Text,
    _: Text,
    _: Text,
    _: *const Text,
    _: u32,
) -> Handle {
    invalid() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetSetOptionW(_: Handle, _: u32, _: Buffer, _: u32) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HttpAddRequestHeadersW(_: Handle, _: Text, _: u32, _: u32) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpAddRequestHeaders(_: Handle, _: Text, _: u32, _: u32) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HttpSendRequestW(
    _: Handle,
    _: Text,
    _: u32,
    _: Buffer,
    _: u32,
) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpSendRequest(
    _: Handle,
    _: Text,
    _: u32,
    _: Buffer,
    _: u32,
    _: u32,
    _: usize,
) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpReceiveResponse(_: Handle, _: Buffer) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HttpQueryInfoW(
    _: Handle,
    _: u32,
    _: Buffer,
    _: Count,
    _: Count,
) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpQueryHeaders(
    _: Handle,
    _: u32,
    _: Text,
    _: Buffer,
    _: Count,
    _: Count,
) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetQueryDataAvailable(
    _: Handle,
    _: Count,
    _: u32,
    _: usize,
) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpQueryDataAvailable(_: Handle, _: Count) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetReadFile(_: Handle, _: Buffer, _: u32, _: Count) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpReadData(_: Handle, _: Buffer, _: u32, _: Count) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetCloseHandle(_: Handle) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpCloseHandle(_: Handle) -> i32 {
    invalid()
}
