//! GDI pixel formats, WGL, OpenGL and graphics device entry points.
pub(crate) mod coverage;
pub(crate) mod timing;
mod d3d10;
mod fixed;
mod gl;
mod programmable;
mod wgl;
pub(crate) mod frame;
#[cfg(target_arch = "x86_64")]
pub(crate) mod triangles;
use crate::{Handle, SetLastError};
pub(crate) use wgl::{detach_thread, remove_window};

const D3D_DRIVER_TYPE_UNKNOWN: u32 = 0;
const D3D_DRIVER_TYPE_WARP: u32 = 5;
const E_INVALIDARG: i32 = 0x80070057u32 as i32;
const DXGI_ERROR_UNSUPPORTED: i32 = 0x887a0004u32 as i32;

#[cfg(target_arch = "x86_64")]
fn d3d11_level(requests: Option<&[u32]>) -> Result<u32, i32> {
    // D3D11CreateDevice uses this descending list only for a null pointer.
    // An explicit list can prefer 10_0 over 10_1, or contain no entries.
    const DEFAULTS: &[u32] = &[0xb000, 0xa100, 0xa000, 0x9300, 0x9200, 0x9100];
    let mut selected = None;
    for &level in requests.unwrap_or(DEFAULTS) {
        match level {
            0xa000 | 0xa100 => {
                selected.get_or_insert(level);
            }
            0x9100 | 0x9200 | 0x9300 | 0xb000 | 0xb100 | 0xc000 | 0xc100 | 0xc200 => {}
            // Windows 26100 validates even entries following a usable one.
            _ => return Err(E_INVALIDARG),
        }
    }
    selected.ok_or(DXGI_ERROR_UNSUPPORTED)
}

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
    if sdk != 7
        || (adapter != 0) != (driver == D3D_DRIVER_TYPE_UNKNOWN)
        || levels.is_null() && count != 0
    {
        return E_INVALIDARG;
    }
    if !matches!(driver, D3D_DRIVER_TYPE_UNKNOWN | D3D_DRIVER_TYPE_WARP) || _software != 0 {
        return DXGI_ERROR_UNSUPPORTED;
    }
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: the caller supplies count readable D3D_FEATURE_LEVELs.
        // On x64 a UINT count of four-byte elements fits in isize.
        let requests = (!levels.is_null())
            .then(|| unsafe { core::slice::from_raw_parts(levels, count as usize) });
        let selected = match d3d11_level(requests) {
            Ok(value) => value,
            Err(hr) => return hr,
        };
        unsafe {
            crate::dxgi::d3d11::create_device(
                crate::dxgi::d3d11::Api::Eleven,
                adapter,
                _flags,
                selected,
                _desc,
                swap,
                device,
                level,
                context,
            )
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        DXGI_ERROR_UNSUPPORTED
    }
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
