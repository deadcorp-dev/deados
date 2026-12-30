//! Profile information for the local desktop session.
use crate::SetLastError;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProfileType(flags: *mut u32) -> i32 {
    if flags.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    // DeadOS mounts a local user hive. There is no mandatory, roaming or
    // temporary profile policy for this session.
    unsafe { flags.write(0) };
    1
}

// No Group Policy service applies machine or user policies on this
// installation. Callers must be able to handle service unavailability
// without losing ownership of their event or waiting for a notification.
const ERROR_SERVICE_DOES_NOT_EXIST: u32 = 1060;
const ERROR_INVALID_HANDLE: u32 = 6;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterGPNotification(event: crate::Handle, _machine: i32) -> i32 {
    unsafe {
        SetLastError(if event == 0 {
            ERROR_INVALID_HANDLE
        } else {
            ERROR_SERVICE_DOES_NOT_EXIST
        })
    };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterGPNotification(_event: crate::Handle) -> i32 {
    unsafe { SetLastError(ERROR_INVALID_HANDLE) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnterCriticalPolicySection(_machine: i32) -> crate::Handle {
    unsafe { SetLastError(ERROR_SERVICE_DOES_NOT_EXIST) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LeaveCriticalPolicySection(_section: crate::Handle) -> i32 {
    unsafe { SetLastError(ERROR_INVALID_HANDLE) };
    0
}

// AppContainer profiles require an isolated token and a dedicated
// namespace. A local desktop SID cannot stand in for an AppContainer SID.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateAppContainerProfile(
    _name: *const u16,
    _display_name: *const u16,
    _description: *const u16,
    _capabilities: *const core::ffi::c_void,
    _count: u32,
    sid: *mut *mut core::ffi::c_void,
) -> i32 {
    unsupported_container(sid)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeriveAppContainerSidFromAppContainerName(
    _name: *const u16,
    sid: *mut *mut core::ffi::c_void,
) -> i32 {
    unsupported_container(sid)
}

fn unsupported_container(sid: *mut *mut core::ffi::c_void) -> i32 {
    if sid.is_null() {
        return 0x80070057u32 as i32;
    }
    unsafe { sid.write(core::ptr::null_mut()) };
    0x80070032u32 as i32
}
