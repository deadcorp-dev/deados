//! Synchronous ANSI HTTP through Winsock. WinHTTP and wide session creation remain unavailable.
mod http;
use crate::{Handle, SetLastError};
use core::ffi::c_void;
mod url;
mod canonical;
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
    h: Handle,
    n: Count,
    flags: u32,
    ctx: usize,
) -> i32 {
    unsafe { http::available(h, n, flags, ctx) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpQueryDataAvailable(_: Handle, _: Count) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetReadFile(h: Handle, buf: Buffer, n: u32, read: Count) -> i32 {
    unsafe { http::read(h, buf, n, read) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpReadData(_: Handle, _: Buffer, _: u32, _: Count) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InternetCloseHandle(h: Handle) -> i32 {
    http::close(h)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpCloseHandle(_: Handle) -> i32 {
    invalid()
}

// WinHttpOpen cannot issue a handle in the offline profile.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpQueryAuthSchemes(
    _: Handle,
    _: Count,
    _: Count,
    _: Count,
) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpQueryOption(h: Handle, _: u32, _: Buffer, _: Count) -> i32 {
    if h == 0 { unsupported() } else { invalid() }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpSetCredentials(
    _: Handle,
    _: u32,
    _: u32,
    _: Text,
    _: Text,
    _: Buffer,
) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpSetOption(h: Handle, _: u32, _: Buffer, _: u32) -> i32 {
    if h == 0 { unsupported() } else { invalid() }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpSetStatusCallback(
    _: Handle,
    _: usize,
    _: u32,
    _: usize,
) -> usize {
    invalid();
    usize::MAX
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpSetTimeouts(_: Handle, _: i32, _: i32, _: i32, _: i32) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpWriteData(
    _: Handle,
    _: *const c_void,
    _: u32,
    _: Count,
) -> i32 {
    invalid()
}

#[repr(C)]
pub struct ProxyInfo {
    access: u32,
    proxy: *mut u16,
    bypass: *mut u16,
}
const _: () = {
    assert!(size_of::<ProxyInfo>() == 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(ProxyInfo, proxy) == size_of::<usize>());
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHttpGetDefaultProxyConfiguration(out: *mut ProxyInfo) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    // No configured machine proxy (WINHTTP_ACCESS_TYPE_NO_PROXY).
    unsafe {
        out.write(ProxyInfo {
            access: 1,
            proxy: core::ptr::null_mut(),
            bypass: core::ptr::null_mut(),
        })
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoInternetCreateSecurityManager(
    _services: usize,
    out: *mut usize,
    _reserved: u32,
) -> u32 {
    if out.is_null() {
        return 0x80004003;
    }
    unsafe { out.write(0) }
    0x80004001
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUrlCacheEntryInfoExW(
    url: Text,
    _entry: Buffer,
    _size: Count,
    redirect: *mut u16,
    redirect_len: Count,
    reserved: Buffer,
    flags: u32,
) -> i32 {
    if url.is_null()
        || !redirect.is_null()
        || !redirect_len.is_null()
        || !reserved.is_null()
        || flags != 0
    {
        unsafe { SetLastError(87) }
    } else {
        unsafe { SetLastError(2) }
    }
    0
}
