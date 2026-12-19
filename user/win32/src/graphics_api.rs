//! GDI pixel formats, WGL, OpenGL and graphics device entry points.
pub(crate) mod coverage;
pub(crate) mod timing;
mod d3d10;
mod fixed;
mod gl;
mod programmable;
mod wgl;
#[cfg(target_arch = "x86_64")]
pub(crate) mod frame;
#[cfg(target_arch = "x86_64")]
pub(crate) mod triangles;
use crate::{Handle, SetLastError};
pub(crate) use wgl::{detach_thread, remove_window};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn D3D11CreateDevice(
    adapter: Handle,
    driver: u32,
    software: Handle,
    flags: u32,
    levels: *const u32,
    count: u32,
    sdk: u32,
    device: *mut Handle,
    level: *mut u32,
    context: *mut Handle,
) -> i32 {
    unsafe {
        D3D11CreateDeviceAndSwapChain(
            adapter,
            driver,
            software,
            flags,
            levels,
            count,
            sdk,
            core::ptr::null(),
            core::ptr::null_mut(),
            device,
            level,
            context,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn D3D11CreateDeviceAndSwapChain(
    adapter: Handle,
    driver: u32,
    _software: Handle,
    _flags: u32,
    levels: *const u32,
    count: u32,
    sdk: u32,
    _desc: *const core::ffi::c_void,
    swap: *mut Handle,
    device: *mut Handle,
    level: *mut u32,
    context: *mut Handle,
) -> i32 {
    unsafe {
        if !swap.is_null() {
            swap.write(0)
        }
        if !device.is_null() {
            device.write(0)
        }
        if !context.is_null() {
            context.write(0)
        }
        if !level.is_null() {
            level.write(0)
        }
    }
    if sdk != 7 || adapter != 0 && driver != 0 || levels.is_null() && count != 0 {
        return 0x80070057u32 as i32;
    }
    #[cfg(target_arch = "x86_64")]
    if adapter == 0 && driver == 5 && _software == 0 && count != 0 {
        // Keep the lab opt-in via an explicit feature list. Select the first
        // supported request in caller order, including 10_0 before 10_1.
        let requests = unsafe { core::slice::from_raw_parts(levels, count as usize) };
        if let Some(&selected) = requests.iter().find(|&&v| matches!(v, 0xa000 | 0xa100)) {
            return unsafe {
                crate::dxgi::d3d11::create_device(
                    crate::dxgi::d3d11::Api::Eleven,
                    _flags,
                    selected,
                    _desc,
                    swap,
                    device,
                    level,
                    context,
                )
            };
        }
    }
    0x887a0004u32 as i32 // DXGI_ERROR_UNSUPPORTED
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDeviceGammaRamp(_: Handle, _: *mut u16) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDeviceGammaRamp(_: Handle, _: *const u16) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetLayeredWindowAttributes(_: Handle, _: u32, _: u8, _: u32) -> i32 {
    unsafe { SetLastError(50) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn D2D1CreateFactory(
    kind: u32,
    iid: *const core::ffi::c_void,
    _options: *const core::ffi::c_void,
    out: *mut *mut core::ffi::c_void,
) -> i32 {
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe { out.write(core::ptr::null_mut()) };
    if kind > 1 || iid.is_null() {
        return 0x80070057u32 as i32;
    }
    0x80004001u32 as i32
}
