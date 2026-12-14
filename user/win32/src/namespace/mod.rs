//! Classic Shell services for the local filesystem namespace.
use crate::*;
use core::{ffi::c_void, ptr};
use deados_bindings::shell32::{
    AppBarData, BrowseInfo, FileOperation, IdList, NotifyIconData, ShellFolder, ShellFolderVtable,
};
mod browse;
mod desktop;
mod host;
mod malloc;
pub use malloc::SHGetMalloc;
pub use browse::*;
pub use desktop::*;
pub use host::*;

const INVALID: i32 = 0x80070057u32 as i32;
const NOT_IMPL: i32 = 0x80004001u32 as i32;
fn hr(code: u32) -> i32 {
    (0x80070000 | (code & 65535)) as i32
}
fn fail(code: u32) -> usize {
    unsafe { SetLastError(code) };
    0
}

fn length(path: &abi::ShellPath) -> usize {
    path.iter().position(|u| *u == 0).unwrap_or(path.len())
}
fn absolute(path: &[u16]) -> bool {
    path.len() >= 3 && matches!(path[0],65..=90|97..=122) && path[1..3] == [58, 92]
}
fn attributes(path: &abi::ShellPath) -> Result<u32, u32> {
    let a = unsafe { GetFileAttributesW(path.as_ptr()) };
    if a == u32::MAX {
        Err(unsafe { GetLastError() })
    } else {
        Ok(a)
    }
}
unsafe fn canonical(name: *const u16) -> Result<abi::ShellPath, u32> {
    if name.is_null() {
        return Err(87);
    }
    let mut path = [0; 260];
    let n = unsafe { GetFullPathNameW(name, 260, path.as_mut_ptr(), ptr::null_mut()) } as usize;
    if n == 0 {
        return Err(unsafe { GetLastError() });
    }
    if n >= 260 {
        return Err(206);
    }
    if !absolute(&path[..n]) {
        return Err(50);
    }
    if n > 3 && path[n - 1] == 92 {
        path[n - 1] = 0
    }
    Ok(path)
}

// One namespace-private SHITEMID contains a tag and a terminated DOS
// path. The following zero cb terminates the list. No heap pointers are
// embedded in a record that the application can copy.
const TAG: u16 = 0x5344;
fn allocate(path: &abi::ShellPath) -> Result<*mut IdList, u32> {
    let n = length(path);
    if !(3..260).contains(&n) {
        return Err(87);
    }
    let words = n + 3;
    unsafe {
        let raw = HeapAlloc(GetProcessHeap(), 0, 2 * (words + 1)).cast::<u16>();
        if raw.is_null() {
            return Err(8);
        }
        raw.write((words * 2) as u16);
        raw.add(1).write(TAG);
        ptr::copy_nonoverlapping(path.as_ptr(), raw.add(2), n + 1);
        raw.add(words).write(0);
        Ok(raw.cast())
    }
}
unsafe fn decode(item: *const IdList) -> Result<abi::ShellPath, u32> {
    if item.is_null() {
        return Err(87);
    }
    let raw = item.cast::<u16>();
    unsafe {
        let bytes = raw.read_unaligned() as usize;
        if !(12..=524).contains(&bytes) || bytes % 2 != 0 || raw.add(1).read_unaligned() != TAG {
            return Err(87);
        }
        let n = bytes / 2 - 3;
        if raw.add(n + 2).read_unaligned() != 0 || raw.add(n + 3).read_unaligned() != 0 {
            return Err(87);
        }
        let mut path = [0u16; 260];
        ptr::copy_nonoverlapping(
            raw.add(2).cast::<u8>(),
            path.as_mut_ptr().cast::<u8>(),
            n * 2,
        );
        if length(&path) != n || !absolute(&path[..n]) {
            return Err(87);
        }
        Ok(path)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ILFree(item: *mut IdList) {
    if !item.is_null() {
        unsafe { HeapFree(GetProcessHeap(), 0, item.cast()) };
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetPathFromIDListA(item: *const IdList, path: *mut u8) -> i32 {
    if path.is_null() {
        return fail(87) as i32;
    }
    match unsafe { decode(item) } {
        Ok(value) => i32::from(unsafe { crate::folders::ansi_path(&value, path) }),
        Err(e) => fail(e) as i32,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetPathFromIDListW(item: *const IdList, path: *mut u16) -> i32 {
    if path.is_null() {
        return fail(87) as i32;
    }
    match unsafe { decode(item) } {
        Ok(value) => {
            unsafe { ptr::copy(value.as_ptr(), path, length(&value) + 1) };
            1
        }
        Err(e) => fail(e) as i32,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHOpenFolderAndSelectItems(
    folder: *const IdList,
    count: u32,
    children: *const *const IdList,
    flags: u32,
) -> i32 {
    if count != 0 || flags != 0 {
        return NOT_IMPL;
    }
    let _ = children;
    let path = match unsafe { decode(folder) } {
        Ok(v) => v,
        Err(e) => return hr(e),
    };
    if length(&path) <= 3 {
        return INVALID;
    }
    if let Err(e) = attributes(&path) {
        return hr(e);
    }
    if native(abi::SHELL_HOST, abi::SHELL_SELECT, path.as_ptr() as u64, 0) == 1 {
        0
    } else {
        hr(170)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHChangeNotify(
    event: i32,
    flags: u32,
    first: *const c_void,
    second: *const c_void,
) {
    // The current subscriber refreshes the whole open directory. Coalesce
    // invalidations without caching the caller's short-lived path pointers.
    let _ = (first, second);
    if event != 0 && matches!(flags & 255, 0 | 1 | 5) {
        native(abi::SHELL_HOST, abi::SHELL_REFRESH, 0, 0);
    }
}

unsafe fn single(p: *const u16) -> Result<abi::ShellPath, u32> {
    if p.is_null() {
        return Err(87);
    }
    let mut path = [0; 260];
    for i in 0..260 {
        let c = unsafe { p.add(i).read() };
        if c == 0 {
            if !absolute(&path[..i]) || unsafe { p.add(i + 1).read() } != 0 {
                return Err(50);
            }
            return unsafe { canonical(path.as_ptr()) };
        }
        if matches!(c, 42 | 63) {
            return Err(50);
        }
        path[i] = c;
    }
    Err(206)
}
unsafe fn operate(op: &FileOperation) -> Result<(), u32> {
    let flags = op.flags;
    // No undo or confirmation UI. Never silently replace an existing file.
    if flags & !0x614 != 0 || flags & 0x14 != 0x14 || !matches!(op.function, 1..=4) {
        return Err(50);
    }
    let src = unsafe { single(op.from) }?;
    let directory = attributes(&src)? & 16 != 0;
    let result = if op.function == 3 {
        if directory {
            unsafe { RemoveDirectoryW(src.as_ptr()) }
        } else {
            unsafe { DeleteFileW(src.as_ptr()) }
        }
    } else {
        let mut dst = unsafe { single(op.to) }?;
        if op.function != 4 && attributes(&dst).is_ok_and(|a| a & 16 != 0) {
            let mut end = length(&dst);
            let leaf = src[..length(&src)]
                .rsplit(|u| *u == 92)
                .next()
                .ok_or(87u32)?;
            if dst[end - 1] != 92 {
                dst[end] = 92;
                end += 1
            }
            if end + leaf.len() >= 260 {
                return Err(206);
            }
            dst[end..end + leaf.len()].copy_from_slice(leaf);
            dst[end + leaf.len()] = 0;
        }
        if op.function == 2 {
            if directory {
                return Err(50);
            }
            unsafe { CopyFileW(src.as_ptr(), dst.as_ptr(), 1) }
        } else {
            unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), 0) }
        }
    };
    if result == 0 {
        return Err(unsafe { GetLastError() }.max(1));
    }
    native(abi::SHELL_HOST, abi::SHELL_REFRESH, 0, 0);
    Ok(())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHFileOperationW(operation: *mut FileOperation) -> i32 {
    if operation.is_null() {
        return 87;
    }
    let op = unsafe { &mut *operation };
    op.aborted = 0;
    match unsafe { operate(op) } {
        Ok(()) => 0,
        Err(e) => e.max(1) as i32,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ILCreateFromPathW(name: *const u16) -> *mut IdList {
    unsafe { canonical(name) }
        .and_then(|path| {
            attributes(&path)?;
            allocate(&path)
        })
        .unwrap_or_else(|e| fail(e) as _)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHCreateItemFromParsingName(
    name: *const u16,
    _: Handle,
    iid: *const u8,
    out: *mut Handle,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(0) }
    if name.is_null() || iid.is_null() {
        return INVALID;
    }
    NOT_IMPL
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DragAcceptFiles(window: Handle, accept: i32) {
    const ACCEPT_FILES: usize = 0x10;
    unsafe {
        let style = GetWindowLongW(window, -20) as u32;
        let flag = ACCEPT_FILES as u32;
        SetWindowLongW(
            window,
            -20,
            if accept != 0 {
                style | flag
            } else {
                style & !flag
            } as i32,
        );
    }
}
