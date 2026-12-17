//! DirectInput devices are unavailable. Do not return an interface without
//! implementing the associated DirectInput COM contract.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DirectInput8Create(
    _instance: usize,
    _version: u32,
    iid: *const u8,
    out: *mut usize,
    _outer: usize,
) -> i32 {
    if out.is_null() {
        return 0x80070057u32 as i32;
    }
    unsafe { out.write(0) }
    if iid.is_null() {
        return 0x80070057u32 as i32;
    }
    0x80004001u32 as i32 // DIERR_UNSUPPORTED
}
