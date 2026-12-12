//! The desktop host has one interactive window station for the session.
use crate::{Handle, SetLastError, wide};
use core::{ffi::c_void, mem::size_of_val, ptr};

static STATION: u8 = 0;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessWindowStation() -> Handle {
    &raw const STATION as Handle
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserObjectInformationW(
    handle: Handle,
    index: i32,
    data: *mut c_void,
    size: u32,
    needed: *mut u32,
) -> i32 {
    if handle != unsafe { GetProcessWindowStation() } {
        unsafe { SetLastError(6) };
        return 0;
    }
    let flags = [0u32, 0, 1]; // USEROBJECTFLAGS, WSF_VISIBLE
    let name = wide::<8>("WinSta0\0");
    let kind = wide::<14>("WindowStation\0");
    let (src, bytes): (*const u8, usize) = match index {
        1 => (flags.as_ptr().cast(), size_of_val(&flags)),
        2 => (name.as_ptr().cast(), size_of_val(&name)),
        3 => (kind.as_ptr().cast(), size_of_val(&kind)),
        _ => {
            unsafe { SetLastError(87) };
            return 0;
        }
    };
    unsafe {
        if !needed.is_null() {
            needed.write(bytes as u32)
        }
        if size < bytes as u32 || data.is_null() {
            SetLastError(122);
            return 0;
        }
        ptr::copy_nonoverlapping(src, data.cast(), bytes);
    }
    1
}
