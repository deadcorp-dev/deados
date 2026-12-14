//! The software desktop has no OpenGL pixel formats, WGL contexts or
//! Direct3D device. GDI bitmap presentation does not need a pixel format.
use crate::{Handle, SetLastError};
use core::ffi::c_void;
fn no_format() -> i32 {
    unsafe { SetLastError(2000) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChoosePixelFormat(_: Handle, _: *const c_void) -> i32 {
    no_format()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DescribePixelFormat(
    _: Handle,
    _: i32,
    _: u32,
    _: *mut c_void,
) -> i32 {
    no_format()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPixelFormat(_: Handle) -> i32 {
    no_format()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPixelFormat(_: Handle, _: i32, _: *const c_void) -> i32 {
    no_format()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SwapBuffers(_: Handle) -> i32 {
    no_format()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglCreateContext(_: Handle) -> Handle {
    no_format();
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglGetCurrentContext() -> Handle {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglGetProcAddress(_: *const u8) -> usize {
    unsafe { SetLastError(127) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglMakeCurrent(_: Handle, ctx: Handle) -> i32 {
    if ctx == 0 {
        return 1;
    }
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglDeleteContext(_: Handle) -> i32 {
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn D3D11CreateDevice(
    adapter: Handle,
    driver: u32,
    _: Handle,
    _: u32,
    levels: *const u32,
    count: u32,
    sdk: u32,
    device: *mut Handle,
    level: *mut u32,
    context: *mut Handle,
) -> i32 {
    unsafe {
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
