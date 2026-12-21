//! Win32 drive discovery backed by logical drive assignments from the kernel.
//! Recognized but unmounted media must return ERROR_UNRECOGNIZED_VOLUME.
use crate::*;
mod discovery;
mod information;
pub(crate) use information::{GetFinalPathNameByHandleW, object};
fn query(letter: u16) -> Option<abi::VolumeQuery> {
    let mut info = abi::VolumeQuery::default();
    (unsafe {
        ntdll::invoke(
            abi::VOLUME_QUERY_SERVICE,
            u64::from(letter),
            (&raw mut info) as u64,
            0,
            0,
            0,
            0,
        )
    } == 1)
        .then_some(info)
}
unsafe fn root(path: *const u16) -> Option<u16> {
    let mut cwd = [0; 512];
    let unit = if path.is_null() {
        let n = unsafe { GetCurrentDirectoryW(512, cwd.as_mut_ptr()) };
        if n < 3 || n >= 512 {
            return None;
        }
        cwd[0]
    } else {
        let units = unsafe { process::units(path, 3) }?;
        if units.len() != 3 || units[1..] != [58, 92] {
            return None;
        }
        units[0]
    };
    (unit <= 127 && (unit as u8).is_ascii_alphabetic())
        .then(|| u16::from((unit as u8).to_ascii_uppercase()))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLogicalDrives() -> u32 {
    let result = unsafe { ntdll::invoke(abi::VOLUME_QUERY_SERVICE, 0, 0, 0, 0, 0, 0) };
    if result <= 0 {
        unsafe { SetLastError(31) };
        0
    } else {
        result as u32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLogicalDriveStringsW(count: u32, buffer: *mut u16) -> u32 {
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return 0;
    }
    let length = mask.count_ones() * 4;
    if count <= length {
        return length + 1;
    }
    if buffer.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut pos = 0;
    for i in 0..26 {
        if mask & (1 << i) != 0 {
            let name = [65 + i as u16, 58, 92, 0];
            unsafe { core::ptr::copy_nonoverlapping(name.as_ptr(), buffer.add(pos), 4) };
            pos += 4;
        }
    }
    unsafe { buffer.add(pos).write(0) };
    length
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDriveTypeW(path: *const u16) -> u32 {
    if unsafe { root(path) }.and_then(query).is_some() {
        3
    } else {
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetVolumeInformationW(
    root_path: *const u16,
    label: *mut u16,
    label_size: u32,
    serial: *mut u32,
    maximum: *mut u32,
    flags: *mut u32,
    fs_name: *mut u16,
    fs_size: u32,
) -> i32 {
    let Some(info) = unsafe { root(root_path) }.and_then(query) else {
        unsafe { SetLastError(3) };
        return 0;
    };
    if info.mounted == 0 {
        unsafe { SetLastError(1005) };
        return 0;
    }
    let fs = match info.format {
        1 | 2 => "FAT",
        3 => "FAT32",
        4 => "NTFS",
        5 => "exFAT",
        6 => "DeadOSFS",
        _ => {
            unsafe { SetLastError(1005) };
            return 0;
        }
    };
    let len = info
        .label
        .iter()
        .position(|&n| n == 0)
        .unwrap_or(info.label.len());
    if (!label.is_null() && label_size as usize <= len)
        || (!fs_name.is_null() && fs_size as usize <= fs.len())
    {
        unsafe { SetLastError(234) };
        return 0;
    }
    unsafe {
        if !label.is_null() {
            core::ptr::copy_nonoverlapping(info.label.as_ptr(), label, len);
            label.add(len).write(0);
        }
        if !serial.is_null() {
            serial.write(info.serial);
        }
        if !maximum.is_null() {
            maximum.write(info.maximum_component);
        }
        if !flags.is_null() {
            flags.write(2 | if info.writable == 0 { 0x80000 } else { 0 });
        }
        if !fs_name.is_null() {
            for (i, b) in fs.bytes().enumerate() {
                fs_name.add(i).write(u16::from(b));
            }
            fs_name.add(fs.len()).write(0);
        }
    }
    1
}

fn space_error(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
fn space(letter: Option<u16>) -> Result<[u64; 3], u32> {
    let letter = letter.ok_or(3u32)?;
    let mut units = [0u64, 0, 1];
    let out = (&raw mut units) as u64;
    let status = unsafe {
        if letter == 67 {
            arch::service(abi::BOOT_SPACE_SERVICE, &[out])
        } else {
            arch::service(abi::VOLUME_SPACE_SERVICE, &[u64::from(letter), out])
        }
    } as u32;
    if status == 0 { Ok(units) } else { Err(status) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDiskFreeSpaceW(
    root: *const u16,
    sectors: *mut u32,
    bytes: *mut u32,
    free: *mut u32,
    total: *mut u32,
) -> i32 {
    let [all, unused, spc] = match space(unsafe { self::root(root) }) {
        Ok(units) => units,
        Err(code) => return space_error(code),
    };
    if all > u32::MAX as u64 {
        return space_error(534);
    }
    unsafe {
        for (dst, value) in [
            (sectors, spc as u32),
            (bytes, 512),
            (free, unused as u32),
            (total, all as u32),
        ] {
            if !dst.is_null() {
                dst.write_unaligned(value)
            }
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDiskFreeSpaceExW(
    directory: *const u16,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> i32 {
    let mut path = [0u16; 512];
    let drive = if directory.is_null() {
        unsafe { root(directory) }
    } else {
        let n =
            unsafe { GetFullPathNameW(directory, 512, path.as_mut_ptr(), core::ptr::null_mut()) };
        if n < 3 || n >= 512 {
            return space_error(3);
        }
        // GetFullPathNameW retains the extended DOS prefix. Keep it
        // for the directory lookup, then pass only X:\ to root().
        let start = if path.starts_with(&[92, 92, 63, 92]) {
            4
        } else {
            0
        };
        if (n as usize) < start + 3 || path[start + 1..start + 3] != [58, 92] {
            return space_error(3);
        }
        if n as usize > start + 3 {
            let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
            if attributes == u32::MAX {
                return 0;
            }
            if attributes & 16 == 0 {
                return space_error(267);
            }
        }
        path[start + 3] = 0;
        unsafe { root(path[start..].as_ptr()) }
    };
    let [all, unused, spc] = match space(drive) {
        Ok(units) => units,
        Err(code) => return space_error(code),
    };
    unsafe {
        for (dst, value) in [(available, unused), (total, all), (free, unused)] {
            if !dst.is_null() {
                dst.write_unaligned(value * spc * 512)
            }
        }
    }
    1
}

// Bounded DOS paths on the mounted volumes. None of the current file
// providers implement shared file identities or reparse points.
unsafe fn link_volume(name: *const u16) -> Result<u16, u32> {
    let mut native = [0; 512];
    let n = unsafe { files::path(name, &mut native) }.map_err(files::status_error)?;
    if n < 7 || native[..4] != [92, 63, 63, 92] || native[5..7] != [58, 92] {
        return Err(123);
    }
    let letter = native[4];
    let volume = query(letter).ok_or(3u32)?;
    if volume.mounted == 0 {
        return Err(1005);
    }
    Ok(letter)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateHardLinkW(
    link: *const u16,
    target: *const u16,
    security: *mut core::ffi::c_void,
) -> i32 {
    let _ = security; // Reserved and ignored.
    if link.is_null() || target.is_null() {
        return space_error(87);
    }
    let source = match unsafe { link_volume(target) } {
        Ok(v) => v,
        Err(e) => return space_error(e),
    };
    let attrs = unsafe { GetFileAttributesW(target) };
    if attrs == u32::MAX {
        return 0;
    }
    if attrs & 16 != 0 {
        return space_error(5);
    }
    match unsafe { link_volume(link) } {
        Err(e) => space_error(e),
        Ok(v) if v != source => space_error(17),
        Ok(_) if unsafe { GetFileAttributesW(link) } != u32::MAX => space_error(183),
        Ok(_) => match unsafe { GetLastError() } {
            2 => space_error(50),
            error => space_error(error),
        },
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateSymbolicLinkW(
    link: *const u16,
    target: *const u16,
    flags: u32,
) -> u8 {
    if link.is_null() || target.is_null() || flags & !3 != 0 {
        return space_error(87) as u8;
    }
    // The desktop token has no SeCreateSymbolicLinkPrivilege.
    if flags & 2 == 0 {
        return space_error(1314) as u8;
    }
    if unsafe { target.read() } == 0 {
        return space_error(123) as u8;
    }
    space_error(unsafe { link_volume(link) }.err().unwrap_or(50)) as u8
}

// Volume names come from the mounted filesystem. No label transaction exists.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetVolumeLabelW(root: *const u16, _label: *const u16) -> i32 {
    if !root.is_null() && unsafe { crate::GetDriveTypeW(root) } == 1 {
        unsafe { crate::SetLastError(3) }
    } else {
        unsafe { crate::SetLastError(50) }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetVolumeLabelA(root: *const u8, label: *const u8) -> i32 {
    let (Ok(root), Ok(label)) = (unsafe { crate::ansi::wide(root) }, unsafe {
        crate::ansi::wide(label)
    }) else {
        unsafe { crate::SetLastError(87) };
        return 0;
    };
    unsafe { SetVolumeLabelW(crate::ansi::optional(&root), crate::ansi::optional(&label)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateHardLinkA(
    link: *const u8,
    target: *const u8,
    security: *mut core::ffi::c_void,
) -> i32 {
    let mut a = [0u16; 260];
    let mut b = [0u16; 260];
    for (src, dst) in [(link, &mut a), (target, &mut b)] {
        if src.is_null() {
            return space_error(87);
        }
        if unsafe { crate::MultiByteToWideChar(0, 0, src, -1, dst.as_mut_ptr(), 260) } == 0 {
            return 0;
        }
    }
    unsafe { CreateHardLinkW(a.as_ptr(), b.as_ptr(), security) }
}
// These volumes have no link-name enumerator. No find handle is issued.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindFirstFileNameW(
    name: *const u16,
    flags: u32,
    n: *mut u32,
    buf: *mut u16,
) -> usize {
    if name.is_null() || n.is_null() || buf.is_null() || flags != 0 {
        space_error(87);
    } else if unsafe { GetFileAttributesW(name) } != u32::MAX {
        space_error(50);
    }
    usize::MAX
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindNextFileNameW(_find: usize, _n: *mut u32, _buf: *mut u16) -> i32 {
    space_error(6)
}
