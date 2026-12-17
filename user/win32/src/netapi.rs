//! Local standalone workstation. No domain, workgroup, SAM or cloud join.
use crate::{GetProcessHeap, HeapAlloc, HeapFree};
use core::{ffi::c_void, ptr};
use deados_bindings::rpcrt4::Uuid;

#[repr(C)]
struct Basic {
    role: u32,
    flags: u32,
    flat: *mut u16,
    dns: *mut u16,
    forest: *mut u16,
    guid: Uuid,
}
const _: () = {
    assert!(
        size_of::<Basic>()
            == if cfg!(target_pointer_width = "64") {
                48
            } else {
                36
            }
    );
    assert!(core::mem::offset_of!(Basic, flat) == 8);
    assert!(core::mem::offset_of!(Basic, guid) == 8 + 3 * size_of::<usize>());
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NetGetJoinInformation(
    server: *const u16,
    name: *mut *mut u16,
    status: *mut u32,
) -> u32 {
    if name.is_null() || status.is_null() {
        return 87;
    }
    unsafe { name.write(ptr::null_mut()) };
    if !server.is_null() {
        return 50;
    }
    let empty = unsafe { HeapAlloc(GetProcessHeap(), 8, 2) }.cast::<u16>();
    if empty.is_null() {
        return 8;
    }
    unsafe {
        name.write(empty);
        status.write(1); // NetSetupUnjoined
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NetApiBufferFree(buffer: *mut c_void) -> u32 {
    if buffer.is_null() || unsafe { HeapFree(GetProcessHeap(), 0, buffer) } != 0 {
        0
    } else {
        87
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DsRoleGetPrimaryDomainInformation(
    server: *const u16,
    level: u32,
    out: *mut *mut u8,
) -> u32 {
    if out.is_null() {
        return 87;
    }
    unsafe { out.write(ptr::null_mut()) };
    if !server.is_null() || level != 1 {
        return 50;
    }
    // RoleStandaloneWorkstation is zero. No DNS, forest or valid GUID.
    let p = unsafe { HeapAlloc(GetProcessHeap(), 8, size_of::<Basic>() + 2) }.cast::<Basic>();
    if p.is_null() {
        return 8;
    }
    unsafe {
        (*p).flat = p.add(1).cast();
        out.write(p.cast());
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DsRoleFreeMemory(buffer: *mut c_void) {
    unsafe { NetApiBufferFree(buffer) };
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NetGetAadJoinInformation(
    _tenant: *const u16,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return 0x80070057u32 as i32;
    }
    unsafe { out.write(ptr::null_mut()) };
    1 // S_FALSE with no joined account on Windows build 26100.
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NetFreeAadJoinInformation(_info: *mut c_void) {
    // The local provider only returns a null account pointer.
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NetUserGetInfo(
    _server: *const u16,
    _username: *const u16,
    _level: u32,
    out: *mut *mut u8,
) -> u32 {
    if out.is_null() {
        return 87;
    }
    unsafe { out.write(ptr::null_mut()) };
    50
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NetShareEnum(
    server: *const u16,
    level: u32,
    buffer: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
    _resume: *mut u32,
) -> u32 {
    if buffer.is_null() || read.is_null() || total.is_null() {
        return 87;
    }
    unsafe {
        buffer.write(ptr::null_mut());
        read.write(0);
        total.write(0)
    }
    if !matches!(level, 0 | 1 | 2 | 502 | 503) {
        return 124;
    }
    if !server.is_null() && unsafe { server.read() } != 0 {
        return 50;
    }
    // No Server service is installed on the standalone workstation.
    2114
}
