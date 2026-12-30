//! No AUX, mixer, MCI or asynchronous multimedia timer device is registered.
use super::{TIMERR_NOCANDO, common::*};
use crate::Handle;
use core::ffi::c_void;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn auxGetNumDevs() -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn auxGetDevCapsA(_: usize, _: *mut c_void, _: u32) -> u32 {
    BAD_DEVICE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn auxGetVolume(_: u32, _: *mut u32) -> u32 {
    BAD_DEVICE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn auxSetVolume(_: u32, _: u32) -> u32 {
    BAD_DEVICE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetNumDevs() -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerOpen(_: *mut Handle, _: u32, _: usize, _: usize, _: u32) -> u32 {
    BAD_DEVICE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerClose(_: Handle) -> u32 {
    INVALID_HANDLE
}
fn mixer_error(flags: u32) -> u32 {
    if flags & 0x80000000 != 0 {
        INVALID_HANDLE
    } else {
        BAD_DEVICE
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetLineInfoA(_: Handle, _: *mut c_void, flags: u32) -> u32 {
    mixer_error(flags)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetLineControlsA(_: Handle, _: *mut c_void, flags: u32) -> u32 {
    mixer_error(flags)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetControlDetailsA(
    _: Handle,
    _: *mut c_void,
    flags: u32,
) -> u32 {
    mixer_error(flags)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerSetControlDetails(_: Handle, _: *mut c_void, flags: u32) -> u32 {
    mixer_error(flags)
}
const MCIERR_UNSUPPORTED_FUNCTION: u32 = 256 + 18;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mciSendCommandA(_: u32, _: u32, _: usize, _: usize) -> u32 {
    MCIERR_UNSUPPORTED_FUNCTION
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mciSendStringA(_: *const u8, _: *mut u8, _: u32, _: Handle) -> u32 {
    MCIERR_UNSUPPORTED_FUNCTION
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn timeSetEvent(_: u32, _: u32, _: usize, _: usize, _: u32) -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn timeKillEvent(_: u32) -> u32 {
    TIMERR_NOCANDO
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetControlDetailsW(
    _: Handle,
    _details: *mut c_void,
    flags: u32,
) -> u32 {
    mixer_error(flags)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetLineControlsW(
    _: Handle,
    _controls: *mut c_void,
    flags: u32,
) -> u32 {
    mixer_error(flags)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetLineInfoW(_: Handle, _line: *mut c_void, flags: u32) -> u32 {
    mixer_error(flags)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetID(_: Handle, _id: *mut u32, flags: u32) -> u32 {
    mixer_error(flags)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PlaySoundW(_sound: *const u16, _module: Handle, _flags: u32) -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn mixerGetDevCapsA(_: usize, _: *mut c_void, _: u32) -> u32 {
    BAD_DEVICE
}
