//! The PnP profile publishes no HID collection interfaces. Consequently
//! no file handle or preparsed data belongs to the HID class driver.
use crate::{Handle, SetLastError};
use core::ffi::c_void;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidD_GetHidGuid(out: *mut [u32; 4]) {
    if !out.is_null() {
        unsafe { out.write_unaligned([0x4d1e55b2, 0x11cff16f, 0x1100cb88, 0x30000011]) }
    }
}

fn invalid_handle() -> u8 {
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidD_GetPreparsedData(_: Handle, out: *mut *mut c_void) -> u8 {
    if !out.is_null() {
        unsafe { out.write(core::ptr::null_mut()) }
    }
    invalid_handle()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidD_FreePreparsedData(_: *mut c_void) -> u8 {
    unsafe { SetLastError(87) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidD_GetAttributes(_: Handle, _: *mut c_void) -> u8 {
    invalid_handle()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidD_SetNumInputBuffers(_: Handle, _: u32) -> u8 {
    invalid_handle()
}
macro_rules! collection_buffer {
 ($($name:ident),+) => {$(
 #[cfg_attr(feature = "exports", unsafe(no_mangle))]
 pub unsafe extern "system" fn $name(_:Handle,_:*mut c_void,_:u32)->u8 {invalid_handle()}
 )+}
}
collection_buffer!(
    HidD_GetManufacturerString,
    HidD_GetProductString,
    HidD_GetSerialNumberString,
    HidD_GetFeature,
    HidD_GetInputReport,
    HidD_SetOutputReport,
    HidD_GetPhysicalDescriptor,
    HidD_SetFeature
);
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidD_GetIndexedString(
    _: Handle,
    _: u32,
    _: *mut c_void,
    _: u32,
) -> u8 {
    invalid_handle()
}

const INVALID_PREPARSED_DATA: u32 = 0xc0110001;
type Data = *const c_void;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetButtonCaps(
    _: i32,
    _: *mut c_void,
    _: *mut u16,
    _: Data,
) -> u32 {
    INVALID_PREPARSED_DATA
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetData(
    _: i32,
    _: *mut c_void,
    _: *mut u32,
    _: Data,
    _: *mut u8,
    _: u32,
) -> u32 {
    INVALID_PREPARSED_DATA
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_MaxDataListLength(_: i32, _: Data) -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetCaps(_: Data, _: *mut c_void) -> u32 {
    INVALID_PREPARSED_DATA
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetValueCaps(
    _: i32,
    _: *mut c_void,
    _: *mut u16,
    _: Data,
) -> u32 {
    INVALID_PREPARSED_DATA
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetSpecificValueCaps(
    _: i32,
    _: u16,
    _: u16,
    _: u16,
    _: *mut c_void,
    _: *mut u16,
    _: Data,
) -> u32 {
    INVALID_PREPARSED_DATA
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetUsageValue(
    _: i32,
    _: u16,
    _: u16,
    _: u16,
    _: *mut u32,
    _: Data,
    _: *const u8,
    _: u32,
) -> u32 {
    INVALID_PREPARSED_DATA
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetUsages(
    _: i32,
    _: u16,
    _: u16,
    _: *mut u16,
    _: *mut u32,
    _: Data,
    _: *const u8,
    _: u32,
) -> u32 {
    INVALID_PREPARSED_DATA
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_MaxUsageListLength(_: i32, _: u16, _: Data) -> u32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetScaledUsageValue(
    _: i32,
    _: u16,
    _: u16,
    _: u16,
    _: *mut i32,
    _: Data,
    _: *const u8,
    _: u32,
) -> u32 {
    INVALID_PREPARSED_DATA
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HidP_GetUsagesEx(
    _: i32,
    _: u16,
    _: *mut [u16; 2],
    _: *mut u32,
    _: Data,
    _: *const u8,
    _: u32,
) -> u32 {
    INVALID_PREPARSED_DATA
}
