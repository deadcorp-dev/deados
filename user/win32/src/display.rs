//! Public USER display-mode functions over the admitted physical driver modes.
use crate::*;
mod narrow;
use deados_bindings::display::*;
const FIELDS: u32 =
    DM_BITSPERPEL | DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFLAGS | DM_DISPLAYFREQUENCY;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumDisplaySettingsW(
    device: *const u16,
    mode: u32,
    output: *mut DevModeW,
) -> i32 {
    if output.is_null() || !output.is_aligned() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if !device.is_null() && !unsafe { equal(device, wide::<13>("\\\\.\\DISPLAY1\0").as_ptr()) } {
        unsafe { SetLastError(87) };
        return 0;
    }
    if unsafe { (*output).size } != core::mem::size_of::<DevModeW>() as u16
        || unsafe { (*output).driver_extra } != 0
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    let result = match mode {
        ENUM_CURRENT_SETTINGS => native(abi::SCREEN, 0, 0, 0),
        ENUM_REGISTRY_SETTINGS => return 0,
        index => native(abi::DISPLAY_MODE, u64::from(index), 0, 0),
    };
    if result == u64::MAX {
        return 0;
    }
    let mut value = DevModeW::new();
    value.device_name[..12].copy_from_slice(&wide::<12>("\\\\.\\DISPLAY1"));
    value.spec_version = 0x401;
    value.driver_version = 1;
    value.fields = FIELDS;
    value.bits_per_pel = 32;
    value.pels_width = result as u32;
    value.pels_height = (result >> 32) as u32;
    unsafe { output.write(value) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChangeDisplaySettingsW(mode: *const DevModeW, flags: u32) -> i32 {
    if flags == CDS_UPDATEREGISTRY {
        return DISP_CHANGE_NOTUPDATED;
    }
    if !matches!(flags, 0 | CDS_TEST) {
        return DISP_CHANGE_BADFLAGS;
    }
    if mode.is_null() || !mode.is_aligned() {
        return DISP_CHANGE_BADPARAM;
    }
    let mode = unsafe { &*mode };
    if mode.size as usize != core::mem::size_of::<DevModeW>()
        || mode.driver_extra != 0
        || mode.fields & (DM_PELSWIDTH | DM_PELSHEIGHT) != DM_PELSWIDTH | DM_PELSHEIGHT
    {
        return DISP_CHANGE_BADPARAM;
    }
    if mode.fields & !FIELDS != 0
        || mode.fields & DM_BITSPERPEL != 0 && mode.bits_per_pel != 32
        || mode.fields & DM_DISPLAYFLAGS != 0 && mode.display_flags != 0
        || mode.fields & DM_DISPLAYFREQUENCY != 0 && mode.display_frequency > 1
    {
        return DISP_CHANGE_BADMODE;
    }
    native(
        abi::DISPLAY_CHANGE,
        u64::from(mode.pels_width),
        u64::from(mode.pels_height),
        u64::from(flags == CDS_TEST),
    ) as i64 as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChangeDisplaySettingsExW(
    name: *const u16,
    mode: *const DevModeW,
    window: Handle,
    flags: u32,
    param: *mut core::ffi::c_void,
) -> i32 {
    if window != 0 || !param.is_null() {
        return DISP_CHANGE_BADPARAM;
    }
    if !name.is_null() && !unsafe { equal(name, wide::<13>("\\\\.\\DISPLAY1\0").as_ptr()) } {
        return DISP_CHANGE_BADPARAM;
    }
    unsafe { ChangeDisplaySettingsW(mode, flags) }
}
