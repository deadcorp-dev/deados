//! IDWriteFontFaceReference names one face of a font file without opening it.
//! The file's own loader and stream answer every query about its contents.
use super::*;

const REFERENCE: Guid = guid(0x5e7fa7ca_dde3_424c_89f0_9fcd6fed58cd);

struct Reference {
    file: custom::Ref,
    index: u32,
    simulations: u32,
}

/// IDWriteFactory3::CreateFontFaceReference for a file object.
pub(in crate::dwrite) unsafe extern "system" fn create_reference(
    _: This,
    file: This,
    index: u32,
    simulations: u32,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if file.is_null() || simulations & !3 != 0 {
        return INVALID;
    }
    unsafe {
        let file = custom::Ref::retain(file);
        create(
            out,
            &TABLE,
            REFERENCE,
            Reference {
                file,
                index,
                simulations,
            },
        )
    }
}
/// IDWriteFontFace3::GetFontFaceReference.
pub(super) unsafe extern "system" fn of_face(this: This, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let mut file = ptr::null_mut();
    let status = unsafe { files(this, &mut 1, &mut file) };
    match custom::Ref::returned(status, file) {
        // Faces are always the first of their file and never simulated.
        Ok(file) => unsafe { create_reference(this, file.ptr(), 0, 0, out) },
        Err(hr) => {
            unsafe { out.write(ptr::null_mut()) }
            hr
        }
    }
}

unsafe extern "system" fn face(this: This, out: Out) -> i32 {
    unsafe { simulated(this, value::<Reference>(this).simulations, out) }
}
unsafe extern "system" fn simulated(this: This, simulations: u32, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if simulations & !3 != 0 {
        return INVALID;
    }
    if simulations != 0 {
        return UNSUPPORTED;
    }
    let reference = unsafe { value::<Reference>(this) };
    if reference.index != 0 {
        return custom::FILE_FORMAT;
    }
    unsafe { open(reference.file.ptr(), out) }
}
unsafe extern "system" fn equals(this: This, other: This) -> i32 {
    // Another implementation keeps its identity private.
    if other.is_null() || unsafe { *other.cast::<*const Method>() } != TABLE.as_ptr() {
        return 0;
    }
    let (a, b) = unsafe { (value::<Reference>(this), value::<Reference>(other)) };
    let same = a.index == b.index
        && a.simulations == b.simulations
        && unsafe { custom::same_file(&a.file, &b.file) };
    same.into()
}
unsafe extern "system" fn index(this: This) -> u32 {
    unsafe { value::<Reference>(this) }.index
}
unsafe extern "system" fn simulations(this: This) -> u32 {
    unsafe { value::<Reference>(this) }.simulations
}
unsafe extern "system" fn file(this: This, out: Out) -> i32 {
    unsafe { value::<Reference>(this).file.copy_to(out) }
}
unsafe extern "system" fn size(this: This) -> u64 {
    unsafe { custom::file_size(value::<Reference>(this).file.ptr()) }.unwrap_or(0)
}
unsafe extern "system" fn time(this: This, out: *mut u64) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { custom::file_time(value::<Reference>(this).file.ptr(), out) }
}
// The whole file is already local. A download request has nothing to do.
unsafe extern "system" fn locality(_: This) -> u32 {
    2
}
unsafe extern "system" fn enqueue_font(_: This) -> i32 {
    0
}
unsafe extern "system" fn enqueue_units(_: This, items: *const u16, n: u32) -> i32 {
    if n != 0 && items.is_null() {
        INVALID
    } else {
        0
    }
}
unsafe extern "system" fn enqueue_fragment(_: This, _offset: u64, _length: u64) -> i32 {
    0
}
table!(
    TABLE,
    17,
    face,
    simulated,
    equals,
    index,
    simulations,
    file,
    size,
    size,
    time,
    locality,
    enqueue_font,
    enqueue_units, // characters
    enqueue_units, // glyphs
    enqueue_fragment,
);
