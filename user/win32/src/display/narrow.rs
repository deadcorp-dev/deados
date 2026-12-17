//! DEVMODEA and DISPLAY_DEVICEA use fixed byte arrays.
use super::*;
use crate::ansi;
use deados_bindings::display::DisplayDeviceW;
#[repr(C)]
pub struct Mode {
    name: [u8; 32],
    spec: u16,
    driver: u16,
    size: u16,
    extra: u16,
    fields: u32,
    position: Point,
    orientation: u32,
    fixed: u32,
    printer: [i16; 5],
    form: [u8; 32],
    pixels: u16,
    bits: u32,
    width: u32,
    height: u32,
    flags: u32,
    frequency: u32,
    other: [u32; 8],
}
#[repr(C)]
pub struct Device {
    size: u32,
    name: [u8; 32],
    description: [u8; 128],
    state: u32,
    id: [u8; 128],
    key: [u8; 128],
}
const _: () = {
    assert!(size_of::<Mode>() == 156);
    assert!(core::mem::offset_of!(Mode, fields) == 40);
    assert!(core::mem::offset_of!(Mode, bits) == 104);
    assert!(core::mem::offset_of!(Mode, frequency) == 120);
    assert!(size_of::<Device>() == 424);
    assert!(core::mem::offset_of!(Device, state) == 164);
    assert!(core::mem::offset_of!(Device, key) == 296);
};
fn narrow(out: &mut [u8], src: &[u16]) {
    let len = src.iter().position(|v| *v == 0).unwrap_or(src.len());
    unsafe {
        ansi::copy(&src[..len], out.as_mut_ptr(), out.len() as u32);
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumDisplayDevicesA(
    parent: *const u8,
    index: u32,
    out: *mut Device,
    flags: u32,
) -> i32 {
    unsafe {
        if out.is_null() || !out.is_aligned() || (*out).size != 424 {
            SetLastError(87);
            return 0;
        }
        let parent = match ansi::wide(parent) {
            Ok(p) => p,
            Err(e) => {
                SetLastError(e);
                return 0;
            }
        };
        let mut w: DisplayDeviceW = core::mem::zeroed();
        w.size = size_of::<DisplayDeviceW>() as u32;
        if crate::monitors::EnumDisplayDevicesW(ansi::optional(&parent), index, &mut w, flags) == 0
        {
            return 0;
        }
        let mut a: Device = core::mem::zeroed();
        a.size = 424;
        a.state = w.state;
        narrow(&mut a.name, &w.name);
        narrow(&mut a.description, &w.description);
        narrow(&mut a.id, &w.id);
        narrow(&mut a.key, &w.key);
        out.write(a);
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumDisplaySettingsA(
    name: *const u8,
    index: u32,
    out: *mut Mode,
) -> i32 {
    unsafe {
        if out.is_null() || !out.is_aligned() || (*out).size != 156 || (*out).extra != 0 {
            SetLastError(87);
            return 0;
        }
        let name = match ansi::wide(name) {
            Ok(p) => p,
            Err(e) => {
                SetLastError(e);
                return 0;
            }
        };
        let mut w = DevModeW::new();
        if EnumDisplaySettingsW(ansi::optional(&name), index, &mut w) == 0 {
            return 0;
        }
        let mut a: Mode = core::mem::zeroed();
        a.size = 156;
        narrow(&mut a.name, &w.device_name);
        a.spec = w.spec_version;
        a.driver = w.driver_version;
        a.fields = w.fields;
        a.bits = w.bits_per_pel;
        a.width = w.pels_width;
        a.height = w.pels_height;
        a.flags = w.display_flags;
        a.frequency = w.display_frequency;
        out.write(a);
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChangeDisplaySettingsExA(
    name: *const u8,
    mode: *const Mode,
    hwnd: Handle,
    flags: u32,
    param: *mut core::ffi::c_void,
) -> i32 {
    unsafe {
        if mode.is_null() || !mode.is_aligned() || (*mode).size != 156 || (*mode).extra != 0 {
            return DISP_CHANGE_BADPARAM;
        }
        let Ok(name) = ansi::wide(name) else {
            return DISP_CHANGE_BADPARAM;
        };
        let a = &*mode;
        let mut w = DevModeW::new();
        w.fields = a.fields;
        w.bits_per_pel = a.bits;
        w.pels_width = a.width;
        w.pels_height = a.height;
        w.display_flags = a.flags;
        w.display_frequency = a.frequency;
        ChangeDisplaySettingsExW(ansi::optional(&name), &w, hwnd, flags, param)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChangeDisplaySettingsA(mode: *const Mode, flags: u32) -> i32 {
    unsafe { ChangeDisplaySettingsExA(core::ptr::null(), mode, 0, flags, core::ptr::null_mut()) }
}
