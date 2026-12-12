//! Physical Shell paths on the single local profile.
use crate::*;
const MAX: usize = 260;
const INVALID: i32 = 0x80070057u32 as i32;
const UNSUPPORTED: i32 = 0x80070032u32 as i32;

fn folder_path(id: i32, path: &mut [u16; MAX]) -> Result<usize, i32> {
    if id == 0x24 {
        let dir = directories::windows_directory();
        path[..dir.len()].copy_from_slice(dir);
        return Ok(dir.len());
    }
    if id == 0x25 {
        return Ok(unsafe { GetSystemDirectoryW(path.as_mut_ptr(), MAX as u32) } as usize);
    }
    // The local profile root is published through LOCALAPPDATA.
    let mut length = unsafe {
        GetEnvironmentVariableW(
            wide::<13>("LOCALAPPDATA\0").as_ptr(),
            path.as_mut_ptr(),
            MAX as u32,
        )
    } as usize;
    if length == 0 || length >= MAX {
        return Err(UNSUPPORTED);
    }
    if id == 0x1c {
        return Ok(length);
    }
    let tail = wide::<14>("\\AppData\\Local");
    if !path[..length].ends_with(&tail) {
        return Err(UNSUPPORTED);
    }
    length -= tail.len();
    let relative = match id {
        0x28 => "",
        0x10 => "\\Desktop",
        5 => "\\Documents",
        0x1a => "\\AppData\\Roaming",
        _ => return Err(UNSUPPORTED),
    };
    if length + relative.len() >= MAX {
        return Err(0x800700ceu32 as i32);
    }
    for byte in relative.bytes() {
        path[length] = u16::from(byte);
        length += 1;
    }
    path[length] = 0;
    Ok(length)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetFolderPathW(
    owner: Handle,
    folder: i32,
    token: Handle,
    flags: u32,
    output: *mut u16,
) -> i32 {
    let _ = owner;
    if output.is_null() {
        return INVALID;
    }
    // Observed on Windows 26100 for the virtual Drives folder.
    if folder == 0x11 {
        return 0x80004005u32 as i32;
    }
    unsafe {
        output.write(0);
    }
    if token != 0 || flags > 1 || folder & !0xc0ff != 0 {
        return UNSUPPORTED;
    }
    let mut path = [0; MAX];
    let length = match folder_path(folder & 255, &mut path) {
        Ok(n) if (1..MAX).contains(&n) => n,
        Ok(_) => return INVALID,
        Err(e) => return e,
    };
    if folder & 0x4000 == 0 {
        let attr = unsafe { GetFileAttributesW(path.as_ptr()) };
        if attr == u32::MAX {
            if folder & 0x8000 == 0 {
                return 1;
            }
            if unsafe { CreateDirectoryW(path.as_ptr(), core::ptr::null()) } == 0 {
                return (0x80070000 | (unsafe { GetLastError() } & 65535)) as i32;
            }
        } else if attr & 16 == 0 {
            return 0x8007010bu32 as i32;
        }
    }
    unsafe {
        core::ptr::copy_nonoverlapping(path.as_ptr(), output, length + 1);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetFolderPathA(
    owner: Handle,
    folder: i32,
    token: Handle,
    flags: u32,
    output: *mut u8,
) -> i32 {
    if output.is_null() {
        return INVALID;
    }
    let mut path = [0; MAX];
    let status = unsafe { SHGetFolderPathW(owner, folder, token, flags, path.as_mut_ptr()) };
    if status != 0 {
        return status;
    }
    if unsafe { ansi_path(&path, output) } {
        0
    } else {
        (0x80070000 | (unsafe { GetLastError() } & 65535)) as i32
    }
}

// Both Shell A APIs require a MAX_PATH byte destination.
pub(crate) unsafe fn ansi_path(path: &[u16; MAX], output: *mut u8) -> bool {
    unsafe {
        WideCharToMultiByte(
            0,
            0,
            path.as_ptr(),
            -1,
            output,
            MAX as i32,
            core::ptr::null(),
            core::ptr::null_mut(),
        ) != 0
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetSpecialFolderPathW(
    owner: Handle,
    output: *mut u16,
    folder: i32,
    create: i32,
) -> i32 {
    let id = folder | if create != 0 { 0x8000 } else { 0 };
    i32::from(unsafe { SHGetFolderPathW(owner, id, 0, 0, output) } == 0)
}
