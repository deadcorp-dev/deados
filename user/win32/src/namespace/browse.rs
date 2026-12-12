//! Folder-only dialog using the common directory enumerator and USER controls.
use super::*;
use alloc::vec::Vec;
const LIST: i32 = 101;
const ADDRESS: i32 = 102;
const UP: i32 = 103;
const USER: i32 = (2 * size_of::<isize>()) as i32;
struct Browser {
    info: *mut BrowseInfo,
    root: Option<abi::ShellPath>,
    path: abi::ShellPath,
    rows: Vec<Vec<u16>>,
    error: u32,
}

fn allowed(root: &abi::ShellPath, path: &abi::ShellPath) -> bool {
    let n = length(root);
    if length(path) < n || n > 3 && !matches!(path[n], 0 | 92) {
        return false;
    }
    let mut prefix = *path;
    prefix[n] = 0;
    unsafe { lstrcmpiW(prefix.as_ptr(), root.as_ptr()) == 0 }
}

unsafe fn show(window: Handle, state: *mut Browser, path: abi::ShellPath) -> Result<(), u32> {
    if unsafe { (*state).root.is_some_and(|root| !allowed(&root, &path)) } {
        return Err(5);
    }
    if attributes(&path)? & 16 == 0 {
        return Err(267);
    }
    let rows = comdlg::subdirectories(&path[..length(&path)])?;
    unsafe {
        let list = GetDlgItem(window, LIST);
        SendMessageW(list, 0x184, 0, 0);
        for row in &rows {
            if SendMessageW(list, 0x180, 0, row.as_ptr() as isize) < 0 {
                return Err(8);
            }
        }
        (*state).rows = rows;
        (*state).path = path;
        SetDlgItemTextW(window, ADDRESS, path.as_ptr());
    }
    Ok(())
}

unsafe fn selected(window: Handle, state: *mut Browser) -> Result<abi::ShellPath, u32> {
    unsafe {
        let mut value = [0u16; 261];
        let n = GetDlgItemTextW(window, ADDRESS, value.as_mut_ptr(), 261);
        if n == 0 || n >= 260 {
            return Err(87);
        }
        let path = canonical(value.as_ptr())?;
        if (*state).root.is_some_and(|root| !allowed(&root, &path)) {
            return Err(5);
        }
        if attributes(&path)? & 16 == 0 {
            return Err(267);
        }
        Ok(path)
    }
}
unsafe fn choose_row(window: Handle, state: *mut Browser, open: bool) -> Result<(), u32> {
    unsafe {
        let list = GetDlgItem(window, LIST);
        let index = SendMessageW(list, 0x188, 0, 0);
        if index < 0 {
            return Ok(());
        }
        let mut path = (*state).path;
        let mut n = length(&path);
        if path[n - 1] != 92 {
            path[n] = 92;
            n += 1;
        }
        let row = (&(*state).rows).get(index as usize).ok_or(87u32)?;
        if n + row.len() > 260 {
            return Err(206);
        }
        path[n..n + row.len()].copy_from_slice(row);
        if open {
            return show(window, state, path);
        }
        SetDlgItemTextW(window, ADDRESS, path.as_ptr());
        let info = (*state).info;
        if let Some(callback) = (*info).callback {
            let id = allocate(&path)?;
            callback(window as _, 2, id as isize, (*info).parameter);
            ILFree(id);
        }
        Ok(())
    }
}

unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x110 {
            SetWindowLongPtrW(window, USER, lp);
            let state = lp as *mut Browser;
            if let Err(e) = show(window, state, (*state).path) {
                (*state).error = e;
                EndDialog(window, 0);
                return 1;
            }
            let info = (*state).info;
            if let Some(callback) = (*info).callback {
                callback(window as _, 1, 0, (*info).parameter);
            }
            SetFocus(GetDlgItem(window, 1));
            return 0;
        }
        let state = GetWindowLongPtrW(window, USER) as *mut Browser;
        if state.is_null() {
            return 0;
        }
        let id = wp as u16 as i32;
        let code = wp >> 16;
        let result = match msg {
            0x10 => {
                EndDialog(window, 0);
                return 1;
            }
            0x465 => {
                EnableWindow(GetDlgItem(window, 1), i32::from(lp != 0));
                return 1;
            }
            0x467 => {
                let next = if wp != 0 {
                    canonical(lp as *const u16)
                } else {
                    decode(lp as *const IdList)
                };
                let ok = next.and_then(|path| show(window, state, path)).is_ok();
                SetWindowLongPtrW(window, 0, ok as isize);
                return 1;
            }
            0x111 if id == 2 => {
                EndDialog(window, 0);
                return 1;
            }
            0x111 if id == 1 => selected(window, state).map(|path| {
                (*state).path = path;
                EndDialog(window, 1);
            }),
            0x111 if id == LIST && matches!(code, 1 | 2) => choose_row(window, state, code == 2),
            0x111 if id == UP => {
                let mut parent = (*state).path;
                if let Some(i) = parent[..length(&parent)].iter().rposition(|u| *u == 92) {
                    parent[i.max(3)..].fill(0)
                }
                show(window, state, parent)
            }
            _ => return 0,
        };
        if result.is_err() {
            MessageBeep(0x30);
        }
        1
    }
}

unsafe fn browse(info: *mut BrowseInfo) -> Result<*mut IdList, u32> {
    if info.is_null() {
        return Err(87);
    }
    let options = unsafe { &*info };
    if options.flags & !0x219 != 0 {
        return Err(50);
    }
    let root = if options.root.is_null() {
        None
    } else {
        Some(unsafe { decode(options.root) }?)
    };
    let mut path = [0; 260];
    if let Some(base) = root {
        path = base
    } else {
        let n = unsafe { GetCurrentDirectoryW(260, path.as_mut_ptr()) };
        if n == 0 || n >= 260 {
            return Err(3);
        }
        path = unsafe { canonical(path.as_ptr()) }?;
    }
    let mut state = Browser {
        info,
        root,
        path,
        rows: Vec::new(),
        error: 0,
    };
    let mut builder = builder::Builder::new([0, 0, 272, 193], &wide::<17>("Browse For Folder"), 6)?;
    let mut title = Vec::new();
    if !options.title.is_null() {
        for i in 0..256 {
            let unit = unsafe { *options.title.add(i) };
            if unit == 0 {
                break;
            }
            title.try_reserve(1).map_err(|_| 8u32)?;
            title.push(unit)
        }
    }
    builder.item(0x82, 0xffff, 0, [8, 7, 256, 22], &title)?;
    builder.item(
        0x81,
        ADDRESS as u16,
        0x10000 | 0x800000 | 0x80,
        [8, 32, 211, 14],
        &[],
    )?;
    builder.item(
        0x80,
        UP as u16,
        0x10000,
        [224, 31, 40, 15],
        &wide::<3>("&Up"),
    )?;
    builder.item(
        0x83,
        LIST as u16,
        0x10000 | 0x800000 | 0x200000 | 0x101,
        [8, 50, 256, 110],
        &[],
    )?;
    builder.item(0x80, 1, 0x10001, [147, 169, 56, 15], &wide::<2>("OK"))?;
    builder.item(0x80, 2, 0x10000, [208, 169, 56, 15], &wide::<6>("Cancel"))?;
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(ptr::null()),
            builder.pointer(),
            options.owner as Handle,
            Some(procedure),
            (&raw mut state) as isize,
        )
    };
    if state.error != 0 {
        return Err(state.error);
    }
    if result < 0 {
        return Err(unsafe { GetLastError() });
    }
    if result == 0 {
        return Ok(ptr::null_mut());
    }
    let id = allocate(&state.path)?;
    unsafe {
        let display = (*info).display;
        if !display.is_null() {
            let n = length(&state.path);
            let start = if n == 3 {
                0
            } else {
                state.path[..n]
                    .iter()
                    .rposition(|u| *u == 92)
                    .map_or(0, |i| i + 1)
            };
            ptr::copy_nonoverlapping(state.path.as_ptr().add(start), display, n - start + 1)
        }
        (*info).image = -1;
    }
    Ok(id)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHBrowseForFolderW(info: *mut BrowseInfo) -> *mut IdList {
    match unsafe { browse(info) } {
        Ok(id) => id,
        Err(e) => fail(e) as *mut IdList,
    }
}
