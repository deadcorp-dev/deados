//! Native Direct3D 10 and 10.1 creation exports (d3d10misc.h and d3d10_1.h).
use crate::Handle;
use core::{ffi::c_void, ptr};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn D3D10CreateDevice(
    adapter: Handle,
    driver: u32,
    software: Handle,
    flags: u32,
    sdk: u32,
    device: *mut Handle,
) -> i32 {
    unsafe {
        D3D10CreateDeviceAndSwapChain(
            adapter,
            driver,
            software,
            flags,
            sdk,
            ptr::null(),
            ptr::null_mut(),
            device,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn D3D10CreateDevice1(
    adapter: Handle,
    driver: u32,
    software: Handle,
    flags: u32,
    level: u32,
    sdk: u32,
    device: *mut Handle,
) -> i32 {
    unsafe {
        D3D10CreateDeviceAndSwapChain1(
            adapter,
            driver,
            software,
            flags,
            level,
            sdk,
            ptr::null(),
            ptr::null_mut(),
            device,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn D3D10CreateDeviceAndSwapChain(
    adapter: Handle,
    driver: u32,
    software: Handle,
    flags: u32,
    sdk: u32,
    desc: *const c_void,
    swap: *mut Handle,
    device: *mut Handle,
) -> i32 {
    unsafe {
        create(
            false, adapter, driver, software, flags, 0xa000, sdk, desc, swap, device,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn D3D10CreateDeviceAndSwapChain1(
    adapter: Handle,
    driver: u32,
    software: Handle,
    flags: u32,
    level: u32,
    sdk: u32,
    desc: *const c_void,
    swap: *mut Handle,
    device: *mut Handle,
) -> i32 {
    unsafe {
        create(
            true, adapter, driver, software, flags, level, sdk, desc, swap, device,
        )
    }
}

unsafe fn create(
    newer: bool,
    adapter: Handle,
    driver: u32,
    software: Handle,
    flags: u32,
    level: u32,
    sdk: u32,
    desc: *const c_void,
    swap: *mut Handle,
    device: *mut Handle,
) -> i32 {
    unsafe {
        if !device.is_null() {
            device.write(0)
        }
        if !swap.is_null() {
            swap.write(0)
        }
    }
    if sdk != (if newer { 32 } else { 29 })
        || device.is_null()
        || (!swap.is_null() && desc.is_null())
    {
        return 0x80070057u32 as i32;
    }
    if adapter == 0 && driver == 5 && software == 0 && matches!(level, 0xa000 | 0xa100) {
        #[cfg(target_arch = "x86_64")]
        {
            use crate::dxgi::d3d11::{Api, create_device};
            let api = if newer { Api::TenOne } else { Api::Ten };
            return unsafe {
                create_device(
                    api,
                    adapter,
                    flags,
                    level,
                    desc,
                    swap,
                    device,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
        }
    }
    let _ = flags;
    0x887a0004u32 as i32
}
