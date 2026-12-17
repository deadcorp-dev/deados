//! DirectWrite file references for immutable session outlines. Keys are
//! catalog indices, never addresses or handles supplied by a caller.
use super::*;

pub(super) const FILE: Guid = guid(0x739d886a_cef5_47dc_8769_1a8b41bebbb0);
const LOADER: Guid = guid(0x727cad4e_d6af_4c9e_8a08_d695b11caa49);
const STREAM: Guid = guid(0x6d4865fe_0ab8_4d91_8f62_5dd6be34a3e0);
static SYSTEM: AtomicPtr<Header> = AtomicPtr::new(ptr::null_mut());

pub(super) unsafe fn reference(out: Out, index: u32) -> i32 {
    unsafe { create(out, &FILE_TABLE, FILE, index) }
}

unsafe extern "system" fn key(this: This, data: *mut *const c_void, size: *mut u32) -> i32 {
    if data.is_null() || size.is_null() {
        return POINTER;
    }
    unsafe {
        data.write(ptr::from_ref(value::<u32>(this)).cast());
        size.write(size_of::<u32>() as u32);
    }
    0
}

unsafe extern "system" fn loader(_: This, out: Out) -> i32 {
    unsafe { shared::<()>(&SYSTEM, out, &LOADER_TABLE, LOADER) }
}

// Each entry has already been parsed as a single TrueType face.
pub(super) unsafe extern "system" fn analyze(
    _: This,
    supported: *mut i32,
    file: *mut u32,
    face: *mut u32,
    count: *mut u32,
) -> i32 {
    if supported.is_null() || file.is_null() || count.is_null() {
        return POINTER;
    }
    unsafe {
        supported.write(1);
        file.write(2); // DWRITE_FONT_FILE_TYPE_TRUETYPE
        if !face.is_null() {
            face.write(1); // DWRITE_FONT_FACE_TYPE_TRUETYPE
        }
        count.write(1);
    }
    0
}
table!(FILE_TABLE, 6, key, loader, analyze);

unsafe extern "system" fn stream(_: This, data: *const c_void, size: u32, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    if data.is_null() || size != size_of::<u32>() as u32 {
        return INVALID;
    }
    let index = unsafe { data.cast::<u32>().read_unaligned() };
    let bytes = match fonts::outline_bytes(index) {
        Ok(bytes) => bytes,
        Err(hr) => return hr,
    };
    unsafe { create(out, &STREAM_TABLE, STREAM, bytes) }
}
table!(LOADER_TABLE, 4, stream);

unsafe extern "system" fn fragment(
    this: This,
    start: *mut *const c_void,
    offset: u64,
    length: u64,
    context: *mut Ptr,
) -> i32 {
    if start.is_null() || context.is_null() {
        return POINTER;
    }
    unsafe {
        start.write(ptr::null());
        context.write(ptr::null_mut());
    }
    let bytes = unsafe { value::<Vec<u8>>(this) };
    if offset > bytes.len() as u64 || length > bytes.len() as u64 - offset {
        return FAIL;
    }
    unsafe { start.write(bytes.as_ptr().add(offset as usize).cast()) }
    0
}

// Fragments borrow immutable stream storage. No per-fragment mapping.
unsafe extern "system" fn release_fragment(_: This, _: Ptr) {}

unsafe extern "system" fn size(this: This, out: *mut u64) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(value::<Vec<u8>>(this).len() as u64) }
    0
}

unsafe extern "system" fn modified(_: This, _: *mut u64) -> i32 {
    // The session catalog carries no file timestamps.
    UNSUPPORTED
}
table!(STREAM_TABLE, 7, fragment, release_fragment, size, modified);
