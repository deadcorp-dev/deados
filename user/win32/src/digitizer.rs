//! The desktop routes legacy mouse input and has no pointer devices or
//! WM_TOUCH handles. Device discovery therefore returns an empty list.
use crate::{Handle, SetLastError};
use core::ffi::c_void;

fn invalid() -> i32 {
    unsafe { SetLastError(87) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPointerDevices(count: *mut u32, _devices: *mut c_void) -> i32 {
    if count.is_null() {
        return invalid();
    }
    unsafe { count.write(0) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterPointerDeviceNotifications(
    window: Handle,
    _range: i32,
) -> i32 {
    let code = if unsafe { crate::geometry::IsWindow(window) } == 0 {
        1400
    } else {
        50
    };
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPointerDevice(_device: Handle, _info: *mut c_void) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPointerType(_id: u32, _kind: *mut u32) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPointerPenInfo(_id: u32, _pen: *mut c_void) -> i32 {
    invalid()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseTouchInputHandle(_touch: Handle) -> i32 {
    0
}
