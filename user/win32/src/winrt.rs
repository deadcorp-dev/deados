//! The local WinRT profile shares COM apartments. There are currently
//! no activatable runtime classes installed or registered in this profile.
use crate::ole;
use core::{
    ffi::c_void,
    mem::{align_of, offset_of, size_of},
    ptr,
};
use deados_bindings::rpcrt4::Uuid;

const INVALID: i32 = 0x80070057u32 as i32;
const POINTER: i32 = 0x80004003u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const NOT_TERMINATED: i32 = 0x80000017u32 as i32;

// Only the size and alignment of HSTRING_HEADER are public. Keep our
// private representation inside that opaque storage for fast-pass strings.
#[repr(C)]
pub struct Header {
    data: *const u16,
    len: u32,
    owned: u32,
    reserved: [u32; 2],
}
const _: () = {
    assert!(size_of::<Header>() == 16 + size_of::<usize>());
    assert!(align_of::<Header>() == align_of::<usize>());
    assert!(offset_of!(Header, len) == size_of::<usize>());
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WindowsCreateString(
    src: *const u16,
    len: u32,
    out: *mut *mut Header,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if len == 0 {
            return 0;
        }
        if src.is_null() {
            return POINTER;
        }
        let Some(bytes) = (len as usize)
            .checked_mul(2)
            .and_then(|b| b.checked_add(size_of::<Header>() + 2))
        else {
            return MEMORY;
        };
        if bytes > isize::MAX as usize {
            return MEMORY;
        }
        let h = ole::CoTaskMemAlloc(bytes).cast::<Header>();
        if h.is_null() {
            return MEMORY;
        }
        let data = h.add(1).cast::<u16>();
        ptr::copy_nonoverlapping(src, data, len as usize);
        data.add(len as usize).write(0);
        h.write(Header {
            data,
            len,
            owned: 1,
            reserved: [0; 2],
        });
        out.write(h);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WindowsCreateStringReference(
    src: *const u16,
    len: u32,
    header: *mut Header,
    out: *mut *mut Header,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if header.is_null() {
            return INVALID;
        }
        if src.is_null() {
            return if len == 0 { 0 } else { POINTER };
        }
        if len as usize >= isize::MAX as usize / 2 {
            return MEMORY;
        }
        if src.add(len as usize).read() != 0 {
            return NOT_TERMINATED;
        }
        if len != 0 {
            header.write(Header {
                data: src,
                len,
                owned: 0,
                reserved: [0; 2],
            });
            out.write(header);
        }
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WindowsGetStringRawBuffer(
    h: *const Header,
    len: *mut u32,
) -> *const u16 {
    static EMPTY: u16 = 0;
    unsafe {
        let h = h.as_ref();
        if !len.is_null() {
            len.write(h.map_or(0, |s| s.len));
        }
        h.map_or(&raw const EMPTY, |s| s.data)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WindowsDeleteString(h: *mut Header) -> i32 {
    unsafe {
        if !h.is_null() && (*h).owned != 0 {
            ole::CoTaskMemFree(h.cast());
        }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RoInitialize(mode: u32) -> i32 {
    let flags = match mode {
        0 => 2,
        1 => 0,
        _ => return INVALID,
    };
    unsafe { ole::CoInitializeEx(ptr::null_mut(), flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RoUninitialize() {
    unsafe { ole::CoUninitialize() }
}

unsafe fn activation(name: *const Header, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
    }
    if !ole::initialized() {
        return 0x800401f0u32 as i32;
    }
    if name.is_null() {
        return INVALID;
    }
    0x80040154u32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RoActivateInstance(
    name: *const Header,
    out: *mut *mut c_void,
) -> i32 {
    unsafe { activation(name, out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RoGetActivationFactory(
    name: *const Header,
    iid: *const Uuid,
    out: *mut *mut c_void,
) -> i32 {
    if iid.is_null() {
        return POINTER;
    }
    unsafe { activation(name, out) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RoGetAgileReference(
    options: u32,
    iid: *const core::ffi::c_void,
    object: *mut core::ffi::c_void,
    result: *mut *mut core::ffi::c_void,
) -> i32 {
    if result.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe { result.write(core::ptr::null_mut()) };
    if options > 1 || iid.is_null() || object.is_null() {
        return 0x80070057u32 as i32;
    }
    0x80004001u32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateRandomAccessStreamOnFile(
    path: *const u16,
    _access: u32,
    iid: *const core::ffi::c_void,
    result: *mut *mut core::ffi::c_void,
) -> i32 {
    if result.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe { result.write(core::ptr::null_mut()) };
    if path.is_null() || iid.is_null() {
        return 0x80070057u32 as i32;
    }
    0x80004001u32 as i32
}
