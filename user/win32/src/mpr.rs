//! Network provider router for a local-only workstation. There are no
//! redirected devices, remembered shares or provider enumeration handles.
use crate::{GetLastError, Handle, accounts};
use core::ffi::c_void;

const NO_NETWORK: u32 = 1222;
const NOT_CONNECTED: u32 = 2250;
const INVALID_HANDLE: u32 = 6;
const INVALID_PARAMETER: u32 = 87;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WNetGetUserA(name: *const u8, out: *mut u8, size: *mut u32) -> u32 {
    if !name.is_null() && unsafe { name.read() } != 0 {
        return NOT_CONNECTED;
    }
    if size.is_null() {
        return INVALID_PARAMETER;
    }
    // Our local account names are ASCII. GetUserNameA reports bytes of
    // Unicode storage on failure, while WNetGetUserA counts ANSI bytes.
    if unsafe { accounts::GetUserNameA(out, size) } != 0 {
        return 0;
    }
    match unsafe { GetLastError() } {
        122 => {
            unsafe { *size /= 2 };
            234
        }
        code => code,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WNetGetUserW(name: *const u16, out: *mut u16, size: *mut u32) -> u32 {
    if !name.is_null() && unsafe { name.read() } != 0 {
        return NOT_CONNECTED;
    }
    if unsafe { accounts::GetUserNameW(out, size) } != 0 {
        return 0;
    }
    match unsafe { GetLastError() } {
        122 => 234,
        code => code,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetConnectionDialog(_owner: Handle, kind: u32) -> u32 {
    if kind != 1 {
        return INVALID_PARAMETER;
    }
    NO_NETWORK
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetDisconnectDialog(_owner: Handle, kind: u32) -> u32 {
    if kind != 1 {
        return INVALID_PARAMETER;
    }
    NO_NETWORK
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetCloseEnum(_enumeration: Handle) -> u32 {
    INVALID_HANDLE
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetGetConnectionA(name: *const u8, _out: *mut u8, size: *mut u32) -> u32 {
    if name.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    NOT_CONNECTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetAddConnection3A(
    _owner: Handle,
    resource: *const c_void,
    _password: *const u8,
    _user: *const u8,
    _flags: u32,
) -> u32 {
    if resource.is_null() {
        return INVALID_PARAMETER;
    }
    NO_NETWORK
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetCancelConnectionA(name: *const u8, _force: i32) -> u32 {
    if name.is_null() {
        return INVALID_PARAMETER;
    }
    NOT_CONNECTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetOpenEnumA(
    scope: u32,
    kind: u32,
    _usage: u32,
    _resource: *const c_void,
    out: *mut Handle,
) -> u32 {
    if out.is_null() || !(1..=5).contains(&scope) || kind > 2 {
        return INVALID_PARAMETER;
    }
    NO_NETWORK
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetEnumResourceA(
    _enumeration: Handle,
    _count: *mut u32,
    _buffer: *mut c_void,
    _size: *mut u32,
) -> u32 {
    INVALID_HANDLE
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetGetConnectionW(name: *const u16, _out: *mut u16, size: *mut u32) -> u32 {
    if name.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    NOT_CONNECTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetAddConnection3W(
    _owner: Handle,
    resource: *const c_void,
    _password: *const u16,
    _user: *const u16,
    _flags: u32,
) -> u32 {
    if resource.is_null() {
        return INVALID_PARAMETER;
    }
    NO_NETWORK
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetCancelConnectionW(name: *const u16, _force: i32) -> u32 {
    if name.is_null() {
        return INVALID_PARAMETER;
    }
    NOT_CONNECTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetOpenEnumW(
    scope: u32,
    kind: u32,
    _usage: u32,
    _resource: *const c_void,
    out: *mut Handle,
) -> u32 {
    if out.is_null() || !(1..=5).contains(&scope) || kind > 2 {
        return INVALID_PARAMETER;
    }
    NO_NETWORK
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WNetEnumResourceW(
    _enumeration: Handle,
    _count: *mut u32,
    _buffer: *mut c_void,
    _size: *mut u32,
) -> u32 {
    INVALID_HANDLE
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WNetGetUniversalNameW(
    path: *const u16,
    level: u32,
    buffer: *mut c_void,
    size: *mut u32,
) -> u32 {
    if path.is_null() || buffer.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    if !matches!(level, 1 | 2) {
        return 124;
    }
    let Some(path) = (unsafe { crate::process::units(path, 32768) }) else {
        return INVALID_PARAMETER;
    };
    if path.len() < 2 || path[0] > 127 || !(path[0] as u8).is_ascii_alphabetic() || path[1] != 58 {
        return 1200;
    }
    NOT_CONNECTED
}
