//! No PnP broadcast subscriptions or power-setting delivery service.
//! Decline registration rather than returning an unserviceable cookie.
use crate::{Handle, SetLastError};
use core::ffi::c_void;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterDeviceNotificationW(
    _recipient: Handle,
    filter: *const c_void,
    flags: u32,
) -> Handle {
    let code = if filter.is_null() || flags & !5 != 0 {
        87
    } else {
        50
    };
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterDeviceNotification(_registration: Handle) -> i32 {
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterPowerSettingNotification(
    _recipient: Handle,
    setting: *const c_void,
    flags: u32,
) -> Handle {
    let code = if setting.is_null() || flags > 1 {
        87
    } else {
        50
    };
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterPowerSettingNotification(_registration: Handle) -> i32 {
    unsafe { SetLastError(87) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterDeviceNotificationA(
    recipient: Handle,
    filter: *const c_void,
    flags: u32,
) -> Handle {
    // The current provider validates the header only.
    unsafe { RegisterDeviceNotificationW(recipient, filter, flags) }
}
