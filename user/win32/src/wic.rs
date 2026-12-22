//! Identity pixel-format conversion retains the caller's IWICBitmapSource.
//! Other formats require an imaging converter that is not available yet.
use core::{mem::offset_of, ptr};

type Guid = [u32; 4];
#[repr(C)]
pub struct Source {
    vtable: *const Methods,
}
#[repr(C)]
struct Methods {
    query: usize,
    add_ref: unsafe extern "system" fn(*mut Source) -> u32,
    release: usize,
    size: usize,
    format: unsafe extern "system" fn(*mut Source, *mut Guid) -> i32,
}
const _: () = {
    assert!(size_of::<Source>() == size_of::<usize>());
    assert!(offset_of!(Methods, format) == 4 * size_of::<usize>());
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WICConvertBitmapSource(
    format: *const Guid,
    source: *mut Source,
    out: *mut *mut Source,
) -> i32 {
    if out.is_null() || format.is_null() || source.is_null() {
        return 0x80070057u32 as i32;
    }
    unsafe {
        out.write(ptr::null_mut());
        let methods = &*(*source).vtable;
        let mut current = [0; 4];
        let hr = (methods.format)(source, &mut current);
        if hr < 0 {
            return hr;
        }
        if current != format.read_unaligned() {
            return 0x88982f80u32 as i32;
        }
        (methods.add_ref)(source);
        out.write(source);
    }
    0
}
