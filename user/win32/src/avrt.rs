//! No multimedia scheduler service is running in this session.
//! Leave the ordinary thread priority unchanged.
use crate::{Handle, SetLastError};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AvSetMmThreadCharacteristicsW(
    task: *const u16,
    index: *mut u32,
) -> Handle {
    unsafe {
        SetLastError(if task.is_null() || index.is_null() {
            87
        } else {
            1062
        })
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AvSetMmThreadPriority(_: Handle, _: i32) -> i32 {
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AvRevertMmThreadCharacteristics(_: Handle) -> i32 {
    unsafe { SetLastError(6) };
    0
}
