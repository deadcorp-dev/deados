//! The desktop has no installed ICM profiles or per-user color service.
use crate::SetLastError;
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetColorDirectoryW(
    machine: *const u16,
    _path: *mut u16,
    size: *mut u32,
) -> i32 {
    if size.is_null() {
        return fail(87);
    }
    if !machine.is_null() {
        return fail(50);
    }
    fail(3)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WcsGetDefaultColorProfile(
    scope: u32,
    _device: *const u16,
    _kind: u32,
    _subtype: u32,
    _id: u32,
    size: u32,
    path: *mut u16,
) -> i32 {
    if scope > 1 || size == 0 || path.is_null() {
        return fail(87);
    }
    fail(2016)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WcsGetDefaultColorProfileSize(
    scope: u32,
    _device: *const u16,
    _kind: u32,
    _subtype: u32,
    _id: u32,
    size: *mut u32,
) -> i32 {
    if scope > 1 || size.is_null() {
        return fail(87);
    }
    fail(2016)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WcsGetUsePerUserProfiles(
    device: *const u16,
    _class: u32,
    enabled: *mut i32,
) -> i32 {
    if enabled.is_null() || device.is_null() {
        return fail(87);
    }
    fail(50)
}
