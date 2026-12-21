//! Single framebuffer display capabilities. No direct compositor surface access.
use super::*;
use deados_bindings::display::DevModeW;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateICW(
    driver: *const u16,
    device: *const u16,
    _output: *const u16,
    mode: *const DevModeW,
) -> Handle {
    // Created display DCs already have no drawable surface. They support
    // device queries, font measurement and independent DeleteDC lifetime.
    unsafe { CreateDCW(driver, device, core::ptr::null(), mode) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDCW(
    driver: *const u16,
    device: *const u16,
    output: *const u16,
    mode: *const DevModeW,
) -> Handle {
    let adapter = wide::<13>("\\\\.\\DISPLAY1\0");
    let display = wide::<8>("DISPLAY\0");
    let known = |s: *const u16| {
        !s.is_null() && unsafe { equal(s, display.as_ptr()) || equal(s, adapter.as_ptr()) }
    };
    if (!known(driver) && !(driver.is_null() && known(device)))
        || (!device.is_null() && !known(device))
        || !output.is_null()
        || !mode.is_null()
        || geometry::screen().is_none()
    {
        return error(50);
    }
    match native(abi::SCREEN_DC, 1, 0, 0) {
        u64::MAX => error(8),
        dc => dc as Handle,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetICMProfileW(dc: Handle, size: *mut u32, _name: *mut u16) -> i32 {
    if !valid(dc) {
        return error(6);
    }
    if size.is_null() {
        return error(87);
    }
    error(2015) // ERROR_PROFILE_NOT_ASSOCIATED_WITH_DEVICE
}

// The framebuffer is true-colour and exposes no indexed system palette.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemPaletteEntries(
    dc: Handle,
    _: u32,
    _: u32,
    _: *mut u8,
) -> u32 {
    if !valid(dc) {
        return error(6);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemPaletteUse(dc: Handle) -> u32 {
    if !valid(dc) {
        return error(6);
    }
    1 // SYSPAL_STATIC
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetROP2(dc: Handle, mode: i32) -> i32 {
    if !valid(dc) {
        return error(6);
    }
    if !(1..=16).contains(&mode) {
        return error(87);
    }
    if mode != 13 {
        return error(50);
    }
    13 // R2_COPYPEN is the only supported pen mode.
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PatBlt(
    dc: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    op: u32,
) -> i32 {
    let (Some(right), Some(bottom)) = (x.checked_add(width), y.checked_add(height)) else {
        return error(87);
    };
    if width <= 0 || height <= 0 {
        return error(87);
    }
    unsafe {
        let brush = match op {
            0x00000042 => GetStockObject(4),
            0x00ff0062 => GetStockObject(0),
            0x00f00021 => GetCurrentObject(dc, 2),
            _ => return error(50),
        };
        if brush == 0 {
            return error(6);
        }
        FillRect(
            dc,
            &Rect {
                left: x,
                top: y,
                right,
                bottom,
            },
            brush,
        )
    }
}

// Drawing is synchronous. Keep each thread's requested upper bound separate.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdiSetBatchLimit(limit: u32) -> u32 {
    use core::sync::atomic::{AtomicU32, Ordering};
    static SLOT: AtomicU32 = AtomicU32::new(u32::MAX);
    let mut slot = SLOT.load(Ordering::Acquire);
    unsafe {
        if slot == u32::MAX {
            let fresh = TlsAlloc();
            if fresh == u32::MAX {
                return 0;
            }
            slot = match SLOT.compare_exchange(u32::MAX, fresh, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => fresh,
                Err(existing) => {
                    TlsFree(fresh);
                    existing
                }
            }
        }
        let old = TlsGetValue(slot) as usize as u32;
        if TlsSetValue(slot, limit as usize as *mut c_void) == 0 {
            return 0;
        }
        if old == 0 { 1 } else { old }
    }
}
