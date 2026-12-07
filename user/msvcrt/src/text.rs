//! Bounded C-string access inside the CRT's caller address space.
pub(crate) unsafe fn units<'a>(address: *const u16, maximum: usize) -> Option<&'a [u16]> {
    if address.is_null() {
        return None;
    }
    for count in 0..=maximum {
        if unsafe { *address.add(count) } == 0 {
            return Some(unsafe { core::slice::from_raw_parts(address, count) });
        }
    }
    None
}
