//! Fixed-width Win32 file queries over the shared file object.
use super::{
    Handle, IoStatusBlock, NtQueryInformationFile, NtSetInformationFile, failure, file_identity,
};
use core::{ffi::c_void, ptr};
use deados_bindings::{ByHandleFileInformation, FileTime};

fn error(code: u32) -> i32 {
    unsafe { crate::SetLastError(code) };
    0
}
fn query(file: Handle, class: u32, size: u32) -> Result<[u64; 5], i32> {
    let mut data = [0u64; 5];
    let mut io = IoStatusBlock::default();
    let status =
        unsafe { NtQueryInformationFile(file, &mut io, data.as_mut_ptr().cast(), size, class) };
    if status < 0 { Err(status) } else { Ok(data) }
}
fn time(value: u64) -> FileTime {
    FileTime {
        low: value as u32,
        high: (value >> 32) as u32,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CompareFileTime(
    first: *const FileTime,
    second: *const FileTime,
) -> i32 {
    let a = unsafe { first.read_unaligned() };
    let b = unsafe { second.read_unaligned() };
    (a.high, a.low).cmp(&(b.high, b.low)) as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileTime(
    file: Handle,
    created: *mut FileTime,
    accessed: *mut FileTime,
    written: *mut FileTime,
) -> i32 {
    // Capture FileBasicInformation once before touching any caller output.
    let basic = match query(file, 4, 40) {
        Ok(value) => value,
        Err(status) => return failure(status),
    };
    for (out, value) in [created, accessed, written].into_iter().zip(basic) {
        if !out.is_null() {
            unsafe { out.write_unaligned(time(value)) };
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileType(file: Handle) -> u32 {
    match crate::channels::kind(file) {
        1 | 2 => return 3,
        3 | 4 => return 2,
        _ => {}
    }
    if crate::console::owns_handle(file) {
        return 2;
    }
    match query(file, 5, 24) {
        Ok(_) => 1,
        Err(e) => failure(e) as u32,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileInformationByHandle(
    file: Handle,
    info: *mut ByHandleFileInformation,
) -> i32 {
    if info.is_null() {
        return error(87);
    }
    let data = (|| -> Result<ByHandleFileInformation, i32> {
        let basic = query(file, 4, 40)?;
        let standard = query(file, 5, 24)?;
        let id = file_identity(file)?;
        Ok(ByHandleFileInformation {
            attributes: basic[4] as u32,
            created: time(basic[0]),
            accessed: time(basic[1]),
            written: time(basic[2]),
            serial: id[0] as u32,
            size_high: (standard[1] >> 32) as u32,
            size_low: standard[1] as u32,
            links: standard[2] as u32,
            index_high: (id[1] >> 32) as u32,
            index_low: id[1] as u32,
        })
    })();
    match data {
        Ok(value) => {
            unsafe { info.write_unaligned(value) };
            1
        }
        Err(status) => failure(status),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileInformationByHandleEx(
    file: Handle,
    class: u32,
    data: *mut c_void,
    bytes: u32,
) -> i32 {
    let (native, size) = match class {
        0 => (4, 40),
        1 => (5, 24),
        18 => (59, 24),
        _ => return error(87),
    };
    if data.is_null() {
        return error(87);
    }
    if bytes < size {
        return error(24);
    }
    match query(file, native, size) {
        Ok(packet) => {
            unsafe {
                ptr::copy_nonoverlapping(packet.as_ptr().cast::<u8>(), data.cast(), size as usize)
            }
            1
        }
        Err(status) => failure(status),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFileInformationByHandle(
    file: Handle,
    class: u32,
    data: *const c_void,
    bytes: u32,
) -> i32 {
    if class == 3 {
        return unsafe { super::transfer::rename_by_handle(file, data, bytes) };
    }
    let (native, size) = match class {
        0 => (4, 40),
        4 => (13, 1),
        6 => (20, 8),
        _ => return error(87),
    };
    if data.is_null() {
        return error(87);
    }
    if bytes < size {
        return error(24);
    }
    let mut packet = [0u64; 5];
    unsafe {
        ptr::copy_nonoverlapping(data.cast::<u8>(), packet.as_mut_ptr().cast(), size as usize)
    }
    let mut io = IoStatusBlock::default();
    let status =
        unsafe { NtSetInformationFile(file, &mut io, packet.as_ptr().cast(), size, native) };
    if status < 0 { failure(status) } else { 1 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFileTime(
    file: Handle,
    creation: *const FileTime,
    access: *const FileTime,
    write: *const FileTime,
) -> i32 {
    let mut times = [0u64; 5];
    for (dest, source) in times.iter_mut().zip([creation, access, write]) {
        if !source.is_null() {
            let value = unsafe { source.read_unaligned() };
            *dest = u64::from(value.low) | u64::from(value.high) << 32;
            // Per-handle suppression of automatic timestamp updates is unavailable.
            if *dest == u64::MAX {
                return error(50);
            }
        }
    }
    unsafe { SetFileInformationByHandle(file, 0, times.as_ptr().cast(), 40) }
}
