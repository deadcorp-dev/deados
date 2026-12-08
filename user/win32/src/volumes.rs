//! Win32 drive discovery backed by logical drive assignments from the kernel.
//! Recognized but unmounted media must return ERROR_UNRECOGNIZED_VOLUME.
use crate::*;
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
