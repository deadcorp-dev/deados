//! VERSION.DLL uses resource-only loads. No executable imports or entry
//! points are run when reading a file's RT_VERSION record.
use crate::{FreeLibrary, GetLastError, LoadLibraryExW, SetLastError, resources};
use core::{ffi::c_void, ptr, slice};

unsafe fn version(path: *const u16, out: *mut u8, cap: u32) -> u32 {
    if path.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let module = unsafe { LoadLibraryExW(path, 0, 0x40) };
    if module == 0 {
        return 0;
    }
    let result = unsafe {
        let entry = resources::FindResourceW(module, 1usize as _, 16usize as _);
        if entry == 0 {
            Err(GetLastError())
        } else {
            let size = resources::SizeofResource(module, entry);
            let data = resources::LoadResource(module, entry) as *const u8;
            if data.is_null()
                || size < 6
                || deados_pe::version::query(slice::from_raw_parts(data, size as usize), &[])
                    .is_none()
            {
                Err(1812)
            } else {
                if !out.is_null() {
                    ptr::copy_nonoverlapping(data, out, size.min(cap) as usize);
                }
                Ok(size)
            }
        }
    };
    unsafe { FreeLibrary(module) };
    result.unwrap_or_else(|error| {
        unsafe { SetLastError(error) };
        0
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileVersionInfoSizeW(path: *const u16, handle: *mut u32) -> u32 {
    if !handle.is_null() {
        unsafe { handle.write(0) };
    }
    unsafe { version(path, ptr::null_mut(), 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileVersionInfoW(
    path: *const u16,
    _handle: u32,
    cap: u32,
    out: *mut c_void,
) -> i32 {
    if cap == 0 || out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    i32::from(unsafe { version(path, out.cast(), cap) } != 0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VerQueryValueW(
    block: *const c_void,
    path: *const u16,
    value: *mut *mut c_void,
    len: *mut u32,
) -> i32 {
    if block.is_null() || path.is_null() || value.is_null() || len.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { len.write(0) };
    let Some(path) = (unsafe { crate::process::units(path, 32766) }) else {
        return 0;
    };
    // The ABI requires a complete version block from GetFileVersionInfo.
    // The root length bounds every nested read and the returned borrow.
    let bytes = unsafe { block.cast::<u16>().read_unaligned() } as usize;
    let data = unsafe { slice::from_raw_parts(block.cast::<u8>(), bytes) };
    let Some((at, count)) = deados_pe::version::query(data, path) else {
        return 0;
    };
    unsafe {
        value.write(block.byte_add(at).cast_mut());
        len.write(count as u32);
    }
    1
}
