//! No transaction manager or resource enlistment. Fail before issuing a
//! handle, so callers cannot accidentally perform an unprotected update.
use crate::{Handle, SetLastError};
use core::ffi::c_void;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateTransaction(
    _: *const c_void,
    _: *const u8,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: *const u16,
) -> Handle {
    unsafe { SetLastError(50) };
    Handle::MAX
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CommitTransaction(_: Handle) -> i32 {
    unsafe { SetLastError(6) };
    0
}
