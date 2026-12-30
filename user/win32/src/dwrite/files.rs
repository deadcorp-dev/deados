//! DirectWrite file references for immutable session outlines. Keys are
//! catalog indices, never addresses or handles supplied by a caller.
use super::*;

pub(super) const FILE: Guid = guid(0x739d886a_cef5_47dc_8769_1a8b41bebbb0);
pub(super) const LOADER: Guid = guid(0x727cad4e_d6af_4c9e_8a08_d695b11caa49);
pub(super) const LOCAL_LOADER: Guid = guid(0xb2d9f3ec_c9fe_4a11_a2ec_d86208f7c0a2);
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

// The session loader uses the same indices as FONT_SOURCE and the
// immutable boot files in kernel/src/init/files.rs.
unsafe fn local_path(data: *const c_void, size: u32) -> Result<([u16; 260], usize), i32> {
    const FILES: [&str; 7] = [
        "selawk.ttf",
        "selawkb.ttf",
        "selawkl.ttf",
        "selawksl.ttf",
        "selawksb.ttf",
        "tahoma.ttf",
        "tahomabd.ttf",
    ];
    if data.is_null() || size != size_of::<u32>() as u32 {
        return Err(INVALID);
    }
    let index = unsafe { data.cast::<u32>().read_unaligned() };
    let file = FILES.get(index as usize).ok_or(INVALID)?;
    let root = crate::directories::windows_directory();
    let mut path = [0u16; 260];
    let mut len = 0;
    for unit in root
        .iter()
        .copied()
        .chain("\\Fonts\\".encode_utf16())
        .chain(file.encode_utf16())
    {
        if len == path.len() - 1 {
            return Err(SHORT);
        }
        path[len] = unit;
        len += 1;
    }
    Ok((path, len))
}

unsafe extern "system" fn path_length(_: This, key: Ptr, size: u32, length: *mut u32) -> i32 {
    if length.is_null() {
        return POINTER;
    }
    match unsafe { local_path(key, size) } {
        Ok((_, len)) => {
            unsafe { length.write(len as u32) };
            0
        }
        Err(hr) => hr,
    }
}

unsafe extern "system" fn file_path(
    _: This,
    key: Ptr,
    size: u32,
    out: *mut u16,
    capacity: u32,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    if capacity != 0 {
        unsafe { out.write(0) };
    }
    let (path, len) = match unsafe { local_path(key, size) } {
        Ok(v) => v,
        Err(hr) => return hr,
    };
    if capacity as usize <= len {
        return SHORT;
    }
    unsafe { ptr::copy_nonoverlapping(path.as_ptr(), out, len + 1) };
    0
}

unsafe extern "system" fn write_time(_: This, key: Ptr, size: u32, out: *mut [u32; 2]) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let (path, _) = match unsafe { local_path(key, size) } {
        Ok(v) => v,
        Err(hr) => return hr,
    };
    let mut info = core::mem::MaybeUninit::uninit();
    unsafe {
        if crate::files::GetFileAttributesExW(path.as_ptr(), 0, info.as_mut_ptr()) == 0 {
            return FAIL;
        }
        out.write(info.assume_init().write);
    }
    0
}
table!(LOADER_TABLE, 7, stream, path_length, file_path, write_time);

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
