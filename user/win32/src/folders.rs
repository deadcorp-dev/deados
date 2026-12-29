//! Physical Shell paths on the single local profile.
use crate::*;

// The session has one fixed profile and no per-token hive loading.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn LoadUserProfileW(_: Handle, _: *mut core::ffi::c_void) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn UnloadUserProfile(_: Handle, _: Handle) -> i32 {
    unsafe { SetLastError(6) };
    0
}
const MAX: usize = 260;
const DOWNLOADS: i32 = 0x100; // Private selector, no legacy CSIDL.
const INVALID: i32 = 0x80070057u32 as i32;
const UNSUPPORTED: i32 = 0x80070032u32 as i32;

fn folder_path(id: i32, path: &mut [u16; MAX]) -> Result<usize, i32> {
    if id == 0x23 {
        // The shared profile is rooted on the system drive, independently
        // of the current user's LOCALAPPDATA.
        let root = directories::windows_directory();
        if root.len() < 3 || root[1..3] != [58, 92] {
            return Err(UNSUPPORTED);
        }
        let suffix = wide::<12>("\\ProgramData");
        path[..2].copy_from_slice(&root[..2]);
        path[2..14].copy_from_slice(&suffix);
        path[14] = 0;
        return Ok(14);
    }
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
        DOWNLOADS => "\\Downloads",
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
    unsafe { resolve(folder & 255, folder & 0xc000, output) }
}

unsafe fn resolve(id: i32, folder: i32, output: *mut u16) -> i32 {
    let mut path = [0; MAX];
    let length = match folder_path(id, &mut path) {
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

// Windows SDK KnownFolders.h. Keep the profile mapping shared with the
// legacy entry points, but use the task allocator for the returned path.
const KNOWN: [([u8; 16], i32); 9] = [
    (guid(0x62ab5d82_fdc1_4dc3_a9dd_070d1d495d97), 0x23),
    (guid(0xb4bfcc3a_db2c_424c_b029_7fe99a87c641), 0x10),
    (guid(0xfdd39ad0_238f_46af_adb4_6c85480369c7), 5),
    (guid(0x3eb685db_65f9_4cf6_a03a_e3ef65729f3d), 0x1a),
    (guid(0xf1b32785_6fba_4fcf_9d55_7b8e7f157091), 0x1c),
    (guid(0x1ac14e77_02e7_4e5d_b744_2eb1ae5198b7), 0x25),
    (guid(0xf38bf404_1d43_42f2_9305_67de0b28fc23), 0x24),
    (guid(0x5e6c858f_0e22_4760_9afe_ea3317b67173), 0x28),
    (guid(0x374de290_123f_4565_9164_39c4925e467b), DOWNLOADS),
];

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetKnownFolderPath(
    folder: *const [u8; 16],
    flags: u32,
    token: Handle,
    output: *mut *mut u16,
) -> i32 {
    if output.is_null() {
        return INVALID;
    }
    unsafe { output.write(core::ptr::null_mut()) };
    let Some(key) = (unsafe { folder.as_ref() }) else {
        return INVALID;
    };
    // KF_FLAG_NO_ALIAS affects PIDLs only. KF_FLAG_SIMPLE_IDLIST is
    // valid for filesystem paths and needs no PIDL construction here.
    const PATH_FLAGS: u32 = 0xc400 | 0x1000 | 0x0100;
    if token != 0 || flags & !PATH_FLAGS != 0 {
        return UNSUPPORTED;
    }
    let Some(&(_, id)) = KNOWN.iter().find(|(guid, _)| guid == key) else {
        return 0x80070002u32 as i32;
    };
    let mut path = [0; MAX];
    match unsafe { resolve(id, flags as i32, path.as_mut_ptr()) } {
        0 => {}
        1 => return 0x80070002u32 as i32,
        error => return error,
    }
    let units = unsafe { length(path.as_ptr()) } + 1;
    let copy = unsafe { CoTaskMemAlloc(units * 2) }.cast::<u16>();
    if copy.is_null() {
        return 0x8007000eu32 as i32;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(path.as_ptr(), copy, units);
        output.write(copy);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserProfileDirectoryW(
    token: Handle,
    output: *mut u16,
    size: *mut u32,
) -> i32 {
    if size.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    // Only the local profile exists. Query TokenUser to enforce TOKEN_QUERY
    // on the supplied token, including restricted derivatives.
    let mut user = [0usize; 24];
    let mut bytes = 0;
    if unsafe {
        crate::token::GetTokenInformation(
            token, 1, user.as_mut_ptr().cast(), core::mem::size_of_val(&user) as u32, &mut bytes,
        )
    } == 0 {
        return 0;
    }
    let mut path = [0; MAX];
    let length = match folder_path(0x28, &mut path) {
        Ok(n) => n,
        Err(e) => {
            unsafe { SetLastError(e as u32 & 0xffff) };
            return 0;
        }
    };
    unsafe {
        let capacity = size.read();
        size.write(length as u32 + 1);
        if output.is_null() || capacity <= length as u32 {
            SetLastError(122);
            return 0;
        }
        core::ptr::copy_nonoverlapping(path.as_ptr(), output, length + 1);
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetSpecialFolderLocation(
    _window: crate::Handle,
    _folder: i32,
    out: *mut *mut core::ffi::c_void,
) -> i32 {
    if out.is_null() {
        return 0x80070057u32 as i32;
    }
    unsafe { out.write(core::ptr::null_mut()) }
    // Path-based folder lookup does not provide an ITEMIDLIST allocator.
    0x80004001u32 as i32
}

// The local profile has no registry environment expansion. Fresh
// environments come from the system and profile directories. Never
// copy the caller's private variables into a non-inherited block.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateEnvironmentBlock(
    out: *mut *mut core::ffi::c_void,
    token: Handle,
    inherit: i32,
) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { out.write(core::ptr::null_mut()) }
    let mut profile = [0u16; MAX];
    let mut n = MAX as u32;
    if token != 0 && unsafe { GetUserProfileDirectoryW(token, profile.as_mut_ptr(), &mut n) } == 0 {
        return 0;
    }
    if inherit != 0 {
        let p = unsafe { process::GetEnvironmentStringsW() };
        if p.is_null() {
            return 0;
        }
        unsafe { out.write(p.cast()) };
        return 1;
    }
    let root = directories::windows_directory();
    let mut block = alloc::vec::Vec::new();
    if block.try_reserve_exact(root.len() * 3 + MAX + 80).is_err() {
        unsafe { SetLastError(8) };
        return 0;
    }
    let mut append = |key: &str, value: &[u16], suffix: &str| {
        block.extend(key.encode_utf16());
        block.extend_from_slice(value);
        block.extend(suffix.encode_utf16());
        block.push(0);
    };
    append("Path=", root, r"\System32");
    append("SystemRoot=", root, "");
    if token != 0 {
        append("USERPROFILE=", &profile[..n as usize - 1], "")
    }
    append("windir=", root, "");
    block.push(0);
    unsafe {
        let p = HeapAlloc(GetProcessHeap(), 0, block.len() * 2);
        if p.is_null() {
            SetLastError(8);
            return 0;
        }
        core::ptr::copy_nonoverlapping(block.as_ptr(), p.cast(), block.len());
        out.write(p);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyEnvironmentBlock(block: *mut core::ffi::c_void) -> i32 {
    unsafe { process::FreeEnvironmentStringsW(block.cast()) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetKnownFolderIDList(
    folder: *const [u8; 16],
    flags: u32,
    token: Handle,
    out: *mut *mut core::ffi::c_void,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(core::ptr::null_mut());
        let mut path = core::ptr::null_mut();
        let status = SHGetKnownFolderPath(folder, flags, token, &mut path);
        if status != 0 {
            return status;
        }
        let status = crate::namespace::SHParseDisplayName(
            path,
            core::ptr::null_mut(),
            out.cast(),
            0,
            core::ptr::null_mut(),
        );
        CoTaskMemFree(path.cast());
        status
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetSpecialFolderPathA(
    owner: Handle,
    output: *mut u8,
    folder: i32,
    create: i32,
) -> i32 {
    let id = folder | if create != 0 { 0x8000 } else { 0 };
    i32::from(unsafe { SHGetFolderPathA(owner, id, 0, 0, output) } == 0)
}
