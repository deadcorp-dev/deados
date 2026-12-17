//! Explicit process AppUserModelID. There is no jump list backing store.
use crate::{
    AcquireSRWLockExclusive, ReleaseSRWLockExclusive, SetLastError, ole::CoTaskMemAlloc, process,
};
use core::{ffi::c_void, ptr};
use deados_bindings::SrwLock;

static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut ID: [u16; 129] = [0; 129];

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32 {
    let Some(text) = (unsafe { process::units(id, 128) }) else {
        return 0x80070057u32 as i32;
    };
    if text.is_empty() {
        return 0x80070057u32 as i32;
    }
    let mut value = [0; 129];
    value[..text.len()].copy_from_slice(text);
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        ID = value;
        ReleaseSRWLockExclusive(&raw mut LOCK);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentProcessExplicitAppUserModelID(out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe {
        out.write(ptr::null_mut());
        AcquireSRWLockExclusive(&raw mut LOCK);
        let value = ID;
        ReleaseSRWLockExclusive(&raw mut LOCK);
        if value[0] == 0 {
            return 0x80004005u32 as i32;
        }
        let n = value.iter().position(|&x| x == 0).unwrap() + 1;
        let copy = CoTaskMemAlloc(2 * n).cast::<u16>();
        if copy.is_null() {
            return 0x8007000eu32 as i32;
        }
        ptr::copy_nonoverlapping(value.as_ptr(), copy, n);
        out.write(copy);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHAddToRecentDocs(_kind: u32, _data: *const c_void) {
    unsafe { SetLastError(50) }
}
