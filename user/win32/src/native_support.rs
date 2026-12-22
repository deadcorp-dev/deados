//! Native counted strings and key operations. Private request arrays keep
//! the pointer widths of both public ABIs independent of the kernel build.
use crate::{
    GetProcessHeap, Handle, HeapAlloc, HeapFree,
    ntdll::{self, ObjectAttributes, UnicodeString},
};
use core::{ffi::c_void, ptr};
use deados_abi::registry::*;

mod rtl;
mod strings;

fn string(buffer: *const u16, n: usize) -> UnicodeString {
    UnicodeString {
        length: (n * 2) as u16,
        maximum: if buffer.is_null() {
            0
        } else {
            (n * 2 + 2) as u16
        },
        buffer,
        #[cfg(target_pointer_width = "64")]
        padding: 0,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlInitUnicodeString(dest: *mut UnicodeString, source: *const u16) {
    let mut n = 0;
    if !source.is_null() {
        while n < 32766 && unsafe { source.add(n).read() } != 0 {
            n += 1
        }
    }
    unsafe { dest.write(string(source, n)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlFreeUnicodeString(s: *mut UnicodeString) {
    if s.is_null() {
        return;
    }
    let buffer = unsafe { (*s).buffer };
    if !buffer.is_null() {
        unsafe {
            HeapFree(GetProcessHeap(), 0, buffer.cast_mut().cast());
            s.write(string(ptr::null(), 0))
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlFormatCurrentUserKeyPath(out: *mut UnicodeString) -> i32 {
    if out.is_null() {
        return 0xc000000du32 as i32;
    }
    let buffer =
        unsafe { HeapAlloc(GetProcessHeap(), 0, (PROFILE_PATH.len() + 1) * 2) }.cast::<u16>();
    if buffer.is_null() {
        return 0xc0000017u32 as i32;
    }
    for (i, c) in PROFILE_PATH.iter().copied().chain([0]).enumerate() {
        unsafe { buffer.add(i).write(u16::from(c)) }
    }
    unsafe { out.write(string(buffer, PROFILE_PATH.len())) }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn RtlGetLastNtStatus() -> i32 {
    unsafe { ntdll::invoke(deados_abi::THREAD_SERVICE, 25, 0, 0, 0, 0, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn RtlNtStatusToDosError(status: i32) -> u32 {
    let code = status as u32;
    unsafe { ntdll::invoke(deados_abi::THREAD_SERVICE, 26, u64::from(code), 0, 0, 0, 0) };
    if code & 0x20000000 != 0 {
        return code;
    }
    if matches!(code >> 16, 0xc007 | 0x8007) {
        return code & 65535;
    }
    let code = if code >> 28 == 13 {
        code & !0x10000000
    } else {
        code
    };
    // The file APIs have operation-specific mappings for, among others,
    // a name collision and delete-pending. Use the native translations here.
    match code {
        0x80 => 128,
        0x102 => 1460,
        0x103 => 997,
        0x40000000 => 698,
        0x8000001a => 259,
        0xc0000001 => 31,
        0xc0000002 => 1,
        0xc0000003 | 0xc000004e => 87,
        0xc0000035 => 183,
        0xc0000056 => 5,
        0xc0000098 => 1006,
        0xc000009a => 1450,
        0xc0000120 => 995,
        0xc000017c => 1018,
        _ => crate::files::status_error(code as i32),
    }
}

fn key(op: u64, arguments: [u64; 7]) -> i32 {
    unsafe {
        ntdll::invoke(
            deados_abi::REGISTRY_SERVICE,
            op,
            arguments.as_ptr() as u64,
            0,
            0,
            0,
            0,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtOpenKeyEx(
    out: *mut Handle,
    access: u32,
    oa: *const ObjectAttributes,
    options: u32,
) -> i32 {
    key(
        NATIVE_OPEN,
        [
            out as u64,
            access as u64,
            oa as u64,
            0,
            0,
            options as u64,
            0,
        ],
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtCreateKey(
    out: *mut Handle,
    access: u32,
    oa: *const ObjectAttributes,
    title: u32,
    class: *const UnicodeString,
    options: u32,
    disposition: *mut u32,
) -> i32 {
    key(
        NATIVE_CREATE,
        [
            out as u64,
            access as u64,
            oa as u64,
            title as u64,
            class as u64,
            options as u64,
            disposition as u64,
        ],
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtSetValueKey(
    handle: Handle,
    name: *const UnicodeString,
    title: u32,
    kind: u32,
    data: *const c_void,
    len: u32,
) -> i32 {
    key(
        NATIVE_SET,
        [
            handle as u64,
            name as u64,
            title as u64,
            kind as u64,
            data as u64,
            len as u64,
            0,
        ],
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtDeleteKey(handle: Handle) -> i32 {
    key(NATIVE_DELETE, [handle as u64, 0, 0, 0, 0, 0, 0])
}

// The object manager has no public directory handles. A filesystem
// directory handle cannot be substituted for an NT object directory.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtOpenDirectoryObject(
    _: *mut Handle,
    _: u32,
    _: *const ObjectAttributes,
) -> i32 {
    0xc00000bbu32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryDirectoryObject(
    _: Handle,
    _: *mut c_void,
    _: u32,
    _: u8,
    _: u8,
    _: *mut u32,
    _: *mut u32,
) -> i32 {
    0xc00000bbu32 as i32
}
