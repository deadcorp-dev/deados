//! Read PE icon groups through resource-only mappings. Only the small DIB
//! format supported by USER32 can be returned as an owned icon.
use crate::{
    FreeLibrary, GetLastError, Handle, LoadImageW, LoadLibraryExW, SetLastError, resources,
};

struct Groups {
    skip: u32,
    index: i32,
    out: *mut Handle,
    capacity: u32,
    seen: u32,
    copied: u32,
    error: u32,
}
unsafe extern "system" fn group(
    module: Handle,
    _: *const u16,
    name: *mut u16,
    param: isize,
) -> i32 {
    unsafe {
        let g = &mut *(param as *mut Groups);
        let index = g.seen;
        g.seen += 1;
        if g.out.is_null()
            || g.copied == g.capacity
            || index < g.skip
            || (g.index < 0 && name.addr() != g.index.unsigned_abs() as usize)
        {
            return 1;
        }
        let icon = LoadImageW(module, name, 1, 16, 16, 0);
        if icon == 0 {
            g.error = GetLastError();
            return 0;
        }
        g.out.add(g.copied as usize).write(icon);
        g.copied += 1;
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtractIconExA(
    path: *const u8,
    index: i32,
    large: *mut Handle,
    small: *mut Handle,
    n: u32,
) -> u32 {
    match unsafe { crate::ansi::wide(path) } {
        Ok(wide) => unsafe { ExtractIconExW(crate::ansi::optional(&wide), index, large, small, n) },
        Err(error) => {
            unsafe { SetLastError(error) };
            u32::MAX
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtractIconExW(
    path: *const u16,
    index: i32,
    large: *mut Handle,
    small: *mut Handle,
    n: u32,
) -> u32 {
    unsafe {
        let count = index == -1 && large.is_null() && small.is_null();
        if path.is_null() {
            SetLastError(87);
            return u32::MAX;
        }
        let module = LoadLibraryExW(path, 0, 0x40);
        if module == 0 {
            // The resource loader reports ERROR_MOD_NOT_FOUND. On NT 10
            // build 26100 a missing icon file reports ERROR_FILE_NOT_FOUND
            // and returns zero for a count query only.
            if GetLastError() == 126 {
                SetLastError(2);
            }
            if count && GetLastError() == 2 {
                return 0;
            }
            return u32::MAX;
        }
        let mut groups = Groups {
            skip: index.max(0) as u32,
            index,
            out: small,
            capacity: n,
            seen: 0,
            copied: 0,
            error: 0,
        };
        if !count && (!large.is_null() || small.is_null()) {
            groups.error = 50
        } else if resources::EnumResourceNamesW(
            module,
            14usize as _,
            Some(group),
            (&raw mut groups) as isize,
        ) == 0
            && groups.error == 0
        {
            let error = GetLastError();
            if !matches!(error, 1812 | 1813) {
                groups.error = error
            }
        }
        FreeLibrary(module);
        if groups.error != 0 {
            SetLastError(groups.error);
            if groups.copied == 0 {
                return u32::MAX;
            }
        }
        if count { groups.seen } else { groups.copied }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtractIconW(
    _instance: Handle,
    path: *const u16,
    index: u32,
) -> Handle {
    let mut icon = 0;
    let count = index == u32::MAX;
    let n = unsafe {
        ExtractIconExW(
            path,
            index as i32,
            core::ptr::null_mut(),
            if count {
                core::ptr::null_mut()
            } else {
                &mut icon
            },
            1,
        )
    };
    if n == u32::MAX {
        0
    } else if count {
        n as Handle
    } else {
        icon
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtractAssociatedIconW(
    instance: Handle,
    path: *mut u16,
    index: *mut u16,
) -> Handle {
    if index.is_null() || path.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { ExtractIconW(instance, path, u32::from(index.read_unaligned())) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtractIconA(
    instance: Handle,
    path: *const u8,
    index: u32,
) -> Handle {
    let Ok(p) = (unsafe { crate::ansi::wide(path) }) else {
        unsafe { SetLastError(206) };
        return 0;
    };
    unsafe { ExtractIconW(instance, crate::ansi::optional(&p), index) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtractAssociatedIconA(
    instance: Handle,
    path: *mut u8,
    index: *mut u16,
) -> Handle {
    if index.is_null() || path.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { ExtractIconA(instance, path, u32::from(index.read_unaligned())) }
}
