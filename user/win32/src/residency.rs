//! Page residency and working set queries. The private service uses one
//! native pointer-sized output slot per address on both caller architectures.
use crate::{Handle, SetLastError};
use core::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Range {
    address: usize,
    bytes: usize,
}
#[repr(C)]
pub struct Entry {
    address: usize,
    flags: usize,
}
const _: () = {
    assert!(size_of::<Entry>() == 2 * size_of::<usize>());
    assert!(size_of::<Range>() == 2 * size_of::<usize>());
    assert!(core::mem::offset_of!(Entry, flags) == size_of::<usize>());
};
fn request(process: Handle, op: u64, base: usize, arg: usize) -> u32 {
    let status = unsafe {
        crate::ntdll::invoke(
            deados_abi::MEMORY_RESIDENCY_SERVICE,
            crate::arch::signed(process),
            op,
            base as u64,
            arg as u64,
            0,
            0,
        )
    };
    match status as u32 {
        0xc000002a => 158,
        0xc00000a1 => 1453,
        _ => crate::files::status_error(status),
    }
}
fn checked(error: u32) -> i32 {
    if error == 0 {
        return 1;
    }
    unsafe { SetLastError(error) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualLock(address: *mut c_void, bytes: usize) -> i32 {
    checked(request(usize::MAX, 1, address as usize, bytes))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualUnlock(address: *mut c_void, bytes: usize) -> i32 {
    checked(request(usize::MAX, 2, address as usize, bytes))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DiscardVirtualMemory(address: *mut c_void, bytes: usize) -> u32 {
    request(usize::MAX, 4, address as usize, bytes)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PrefetchVirtualMemory(
    process: Handle,
    count: usize,
    ranges: *const Range,
    flags: u32,
) -> i32 {
    if flags != 0
        || count == 0
        || count > isize::MAX as usize / size_of::<Range>()
        || ranges.is_null()
    {
        return checked(87);
    }
    for i in 0..count {
        let r = unsafe { ranges.add(i).read_unaligned() };
        let error = request(process, 3, r.address, r.bytes);
        if error != 0 {
            return checked(error);
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32QueryWorkingSetEx(
    process: Handle,
    entries: *mut Entry,
    bytes: u32,
) -> i32 {
    let count = bytes as usize / size_of::<Entry>();
    if count == 0 || entries.is_null() || bytes as usize > isize::MAX as usize {
        return checked(87);
    }
    for i in 0..count {
        let item = unsafe { entries.add(i) };
        let base = unsafe { (&raw const (*item).address).read_unaligned() };
        let flags = unsafe { &raw mut (*item).flags };
        let error = request(process, 0, base, flags as usize);
        if error != 0 {
            return checked(error);
        }
    }
    1
}

// Address-by-address residency cannot enumerate a complete working set.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32QueryWorkingSet(_: Handle, _: *mut c_void, _: u32) -> i32 {
    checked(50)
}
