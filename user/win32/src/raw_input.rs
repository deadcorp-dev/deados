//! Legacy keyboard and mouse delivery does not expose any raw input
//! collections, registration targets, or retained WM_INPUT packets.
use crate::{Handle, SetLastError};
use core::ffi::c_void;

const LIST_SIZE: u32 = 2 * size_of::<Handle>() as u32;
const HEADER_SIZE: u32 = 8 + 2 * size_of::<Handle>() as u32;
const DEVICE_SIZE: u32 = 8 + size_of::<Handle>() as u32;
fn fail(code: u32) -> u32 {
    unsafe { SetLastError(code) };
    u32::MAX
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputDeviceList(
    list: *mut c_void,
    count: *mut u32,
    size: u32,
) -> u32 {
    if size != LIST_SIZE {
        return fail(87);
    }
    if count.is_null() {
        return fail(998);
    }
    if list.is_null() {
        unsafe { count.write(0) };
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputDeviceInfoW(
    _h: Handle,
    _command: u32,
    _data: *mut c_void,
    _size: *mut u32,
) -> u32 {
    fail(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputData(
    _h: Handle,
    _command: u32,
    _data: *mut c_void,
    _size: *mut u32,
    _header: u32,
) -> u32 {
    fail(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterRawInputDevices(
    devices: *const c_void,
    count: u32,
    size: u32,
) -> i32 {
    let code = if devices.is_null() || count == 0 || size != DEVICE_SIZE {
        87
    } else {
        50
    };
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DefRawInputProc(
    _packets: *const *const c_void,
    _count: i32,
    size: u32,
) -> isize {
    if size == HEADER_SIZE { 0 } else { -1 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetRawInputDeviceInfoA(
    h: Handle,
    command: u32,
    data: *mut c_void,
    count: *mut u32,
) -> u32 {
    // No registered raw devices, so there is no device name to transcode.
    unsafe { GetRawInputDeviceInfoW(h, command, data, count) }
}
