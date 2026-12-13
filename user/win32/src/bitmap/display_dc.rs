//! Single framebuffer display capabilities. No direct compositor surface access.
use super::*;
use deados_bindings::display::DevModeW;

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
