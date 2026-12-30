//! Shell lightweight utility providers. These APIs interpret DOS paths as
//! text. Filesystem queries go through the shared Win32 file provider.
mod path;
pub(crate) mod stream;
mod strings;
mod url;

const MAX_PATH: usize = 260;

/// A caller-owned terminated string that fits the legacy path buffers.
unsafe fn wide_path<'a>(input: *const u16) -> Option<&'a [u16]> {
    unsafe { crate::process::units(input, MAX_PATH - 1) }
}

/// An ANSI path is processed bytewise for the single-byte ANSI profile.
unsafe fn bytes<'a>(input: *const u8, capacity: usize) -> Option<&'a [u8]> {
    if input.is_null() {
        return None;
    }
    let length = (0..capacity).find(|&at| unsafe { input.add(at).read() } == 0)?;
    Some(unsafe { core::slice::from_raw_parts(input, length) })
}

use core::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr,
};
use deados_bindings::rpcrt4::Uuid;

#[repr(C)]
pub struct QueryEntry {
    iid: *const Uuid,
    offset: u32,
}
const _: () = {
    assert!(offset_of!(QueryEntry, offset) == size_of::<usize>());
    assert!(size_of::<QueryEntry>() == 2 * size_of::<usize>());
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QISearch(
    object: *mut c_void,
    mut table: *const QueryEntry,
    iid: *const Uuid,
    out: *mut *mut c_void,
) -> i32 {
    const UNKNOWN: Uuid = Uuid {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe {
        out.write(ptr::null_mut());
        if object.is_null() || table.is_null() || iid.is_null() {
            return 0x80070057u32 as i32;
        }
        let requested = iid.read();
        // SDK QITAB ends with a null IID. The first entry supplies
        // the canonical IUnknown, even when it has a nonzero offset.
        while !(*table).iid.is_null() {
            if requested == UNKNOWN || requested == (*table).iid.read() {
                let interface = object.byte_add((*table).offset as usize);
                out.write(interface);
                crate::ole::add_ref(interface);
                return 0;
            }
            table = table.add(1);
        }
    }
    0x80004002u32 as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHDeleteKeyW(root: crate::Handle, key: *const u16) -> i32 {
    if key.is_null() {
        return 87;
    }
    unsafe { crate::advapi::RegDeleteTreeW(root, key) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHAutoComplete(window: crate::Handle, _flags: u32) -> i32 {
    if unsafe { crate::IsWindow(window) } == 0 {
        return 0x80070057u32 as i32;
    }
    // No autocomplete source or edit subclass is installed.
    0x80004001u32 as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHDeleteKeyA(root: crate::Handle, key: *const u8) -> i32 {
    match unsafe { crate::ansi::wide(key) } {
        Ok(name) => unsafe { SHDeleteKeyW(root, crate::ansi::optional(&name)) },
        Err(error) => error as i32,
    }
}
