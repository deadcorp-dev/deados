//! Shared OPENFILENAMEW service over real dialog/Edit/ListBox/ComboBox/Button
//! controls and ordinary filesystem providers. Caller outputs publish on OK.
use crate::*;
use alloc::vec::Vec;
use core::{ffi::c_void, ptr};
const DIRECTORY: i32 = 0x483;
const DRIVE: i32 = 0x471;
const UP: i32 = 0x401;
const LIST: i32 = 0x460;
const NAME: i32 = 0x480;
const FILTER: i32 = 0x470;
const READONLY: i32 = 0x410;
const STATUS: i32 = 0x440;
const FILE_MUST_EXIST: u32 = 0x1000;
const PATH_MUST_EXIST: u32 = 0x800;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OpenFileName {
    pub size: u32,
    pub window: Handle,
    pub instance: Handle,
    pub filter: *const u16,
    pub custom_filter: *mut u16,
    pub custom_filter_size: u32,
    pub filter_index: u32,
    pub file: *mut u16,
    pub max_file: u32,
    pub file_title: *mut u16,
    pub max_file_title: u32,
    pub directory: *const u16,
    pub title: *const u16,
    pub flags: u32,
    pub file_offset: u16,
    pub extension_offset: u16,
    pub default_extension: *const u16,
    pub parameter: isize,
    pub hook: Handle,
    pub template_name: *const u16,
    pub reserved: *mut c_void,
    pub reserved_flags: u32,
    pub extended_flags: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<OpenFileName>() == 152);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<OpenFileName>() == 88);
struct Filter {
    label: Vec<u16>,
    pattern: Vec<u16>,
}
struct Row {
    name: Vec<u16>,
    attributes: u32,
}
struct Picker {
    directory: Vec<u16>,
    filters: Vec<Filter>,
    index: usize,
    rows: Vec<Row>,
    initial_name: Vec<u16>,
    chosen: Vec<u16>,
    extension: Vec<u16>,
    flags: u32,
    custom_pattern: Option<Vec<u16>>,
    reloading: bool,
    error: u32,
    readonly: bool,
    save: bool,
    drives: Vec<u16>,
}
static mut EXTENDED_ERROR: u32 = 0;
fn copy(value: &[u16]) -> Result<Vec<u16>, u32> {
    let mut result = Vec::new();
    result.try_reserve_exact(value.len()).map_err(|_| 8u32)?;
    result.extend_from_slice(value);
    Ok(result)
}
fn terminated(value: &[u16]) -> Result<Vec<u16>, u32> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(value.len() + 1)
        .map_err(|_| 8u32)?;
    result.extend_from_slice(value);
    result.push(0);
    Ok(result)
}
unsafe fn captured(value: *const u16, maximum: usize) -> Result<Vec<u16>, u32> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    copy(unsafe { process::units(value, maximum) }.ok_or(87u32)?)
}
unsafe fn filters(mut value: *const u16) -> Result<Vec<Filter>, u32> {
    let mut result = Vec::new();
    let mut total = 0;
    if !value.is_null() {
        loop {
            let label = unsafe { captured(value, 32767 - total) }?;
            if label.is_empty() {
                break;
            }
            total += label.len() + 1;
            if total >= 32767 {
                return Err(87);
            }
            value = unsafe { value.add(label.len() + 1) };
            let pattern = unsafe { captured(value, 32767 - total) }?;
            if pattern.is_empty() {
                return Err(87);
            }
            total += pattern.len() + 1;
            if total >= 32767 {
                return Err(87);
            }
            value = unsafe { value.add(pattern.len() + 1) };
            result.try_reserve(1).map_err(|_| 8u32)?;
            result.push(Filter { label, pattern });
        }
    }
    if result.is_empty() {
        result.try_reserve(1).map_err(|_| 8u32)?;
        result.push(Filter {
            label: copy(&wide::<9>("All files"))?,
            pattern: copy(&wide::<3>("*.*"))?,
        });
    }
    Ok(result)
}
fn absolute(value: &[u16], directory: &[u16]) -> Result<Vec<u16>, u32> {
    let mut result = [0; 512];
    let length = deados_filename::path::absolute(value, directory, &mut result)?;
    copy(&result[..length])
}
fn attributes(value: &[u16]) -> Result<u32, u32> {
    let name = file_util::terminated(value)?;
    let result = unsafe { GetFileAttributesW(name.as_ptr()) };
    if result == u32::MAX {
        Err(unsafe { GetLastError() })
    } else {
        Ok(result)
    }
}
fn matches(pattern: &[u16], name: &[u16]) -> bool {
    pattern.split(|u| *u == 59).any(|p| {
        let start = p.iter().position(|u| *u != 32).unwrap_or(p.len());
        let end = p.iter().rposition(|u| *u != 32).map_or(start, |i| i + 1);
        deados_filename::win32_matches(&p[start..end], name)
    })
}
struct Search(Handle);
impl Drop for Search {
    fn drop(&mut self) {
        unsafe {
            FindClose(self.0);
        }
    }
}
fn rows(directory: &[u16], pattern: &[u16]) -> Result<Vec<Row>, u32> {
    let mut expression = copy(directory)?;
    expression.try_reserve(3).map_err(|_| 8u32)?;
    if expression.last() != Some(&92) {
        expression.push(92);
    }
    expression.extend_from_slice(&[42, 0]);
    let mut data = FindDataW::default();
    let handle = unsafe { FindFirstFileW(expression.as_ptr(), &mut data) };
    let mut result: Vec<Row> = Vec::new();
    if handle == usize::MAX {
        let error = unsafe { GetLastError() };
        return if error == 2 { Ok(result) } else { Err(error) };
    }
    let _search = Search(handle);
    loop {
        let length = data.name.iter().position(|u| *u == 0).ok_or(206u32)?;
        let name = &data.name[..length];
        if name != [46] && name != [46, 46] && (data.attributes & 16 != 0 || matches(pattern, name))
        {
            result.try_reserve(1).map_err(|_| 8u32)?;
            result.push(Row {
                name: copy(name)?,
                attributes: data.attributes,
            });
        }
        if unsafe { FindNextFileW(handle, &mut data) } == 0 {
            let error = unsafe { GetLastError() };
            if error != 18 {
                return Err(error);
            }
            break;
        }
    }
    fn fold(unit: u16) -> u16 {
        if (65..=90).contains(&unit) {
            unit + 32
        } else {
            unit
        }
    }
    result.sort_unstable_by(|a, b| {
        (b.attributes & 16).cmp(&(a.attributes & 16)).then_with(|| {
            a.name
                .iter()
                .map(|u| fold(*u))
                .cmp(b.name.iter().map(|u| fold(*u)))
        })
    });
    Ok(result)
}
pub(super) fn subdirectories(path: &[u16]) -> Result<Vec<Vec<u16>>, u32> {
    let mut names = Vec::new();
    for row in rows(path, &[])? {
        if row.attributes & 16 != 0 {
            names.try_reserve(1).map_err(|_| 8u32)?;
            names.push(terminated(&row.name)?);
        }
    }
    Ok(names)
}

unsafe fn state(window: Handle) -> *mut Picker {
    if unsafe { window_record(window) }.is_none() {
        return ptr::null_mut();
    }
    unsafe { GetWindowLongPtrW(window, 16) as *mut Picker }
}
unsafe fn text(window: Handle) -> Result<Vec<u16>, u32> {
    let length = unsafe { GetWindowTextLengthW(window) }.max(0) as usize;
    let mut result = Vec::new();
    result.try_reserve_exact(length + 1).map_err(|_| 8u32)?;
    result.resize(length + 1, 0);
    let copied = unsafe { GetWindowTextW(window, result.as_mut_ptr(), result.len() as i32) };
    if copied < 0 || copied as usize != length {
        return Err(8);
    }
    result.pop();
    Ok(result)
}
unsafe fn set_text(window: Handle, value: &[u16]) -> Result<(), u32> {
    let value = terminated(value)?;
    if unsafe { SetWindowTextW(window, value.as_ptr()) } == 0 {
        Err(unsafe { GetLastError() })
    } else {
        Ok(())
    }
}
unsafe fn refresh(window: Handle) -> Result<(), u32> {
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            return Err(1400);
        }
        let pattern = (*raw)
            .custom_pattern
            .as_deref()
            .unwrap_or(&(&(*raw).filters)[(*raw).index].pattern);
        let rows = rows(&(*raw).directory, pattern)?;
        let directory = terminated(&(*raw).directory)?;
        (*raw).rows = rows;
        (*raw).reloading = true;
        struct Reload(Handle, *mut Picker);
        impl Drop for Reload {
            fn drop(&mut self) {
                unsafe {
                    if state(self.0) == self.1 {
                        (*self.1).reloading = false;
                    }
                }
            }
        }
        let _reload = Reload(window, raw);
        if SetWindowTextW(GetDlgItem(window, DIRECTORY), directory.as_ptr()) == 0 {
            return Err(GetLastError());
        }
        if let Some(index) = (*raw)
            .drives
            .iter()
            .position(|&d| Some(&d) == (*raw).directory.first())
        {
            SendMessageW(GetDlgItem(window, DRIVE), 0x14e, index, 0);
        }
        let list = GetDlgItem(window, LIST);
        SendMessageW(list, 0x184, 0, 0);
        for index in 0..(*raw).rows.len() {
            let row = &(&(*raw).rows)[index];
            let mut display = Vec::new();
            display
                .try_reserve_exact(row.name.len() + 3)
                .map_err(|_| 8u32)?;
            if row.attributes & 16 != 0 {
                display.push(91);
            }
            display.extend_from_slice(&row.name);
            if row.attributes & 16 != 0 {
                display.push(93);
            }
            display.push(0);
            if SendMessageW(list, 0x180, 0, display.as_ptr() as isize) < 0 {
                return Err(8);
            }
        }
        let mut status = [0; 32];
        let (digits, start) = decimal((*raw).rows.len() as u32);
        let length = digits.len() - start;
        status[..length].copy_from_slice(&digits[start..]);
        for (out, byte) in status[length..].iter_mut().zip(b" items") {
            *out = u16::from(*byte);
        }
        if SetWindowTextW(GetDlgItem(window, STATUS), status.as_ptr()) == 0 {
            return Err(GetLastError());
        }
        Ok(())
    }
}
fn decimal(mut value: u32) -> ([u16; 10], usize) {
    let mut digits = [0; 10];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = 48 + (value % 10) as u16;
        value /= 10;
        if value == 0 {
            return (digits, start);
        }
    }
}
unsafe fn report(window: Handle, error: u32) {
    let prefix = b"Could not open the selected folder or file. (Windows error ";
    let mut message = [0; 80];
    for (out, byte) in message.iter_mut().zip(prefix) {
        *out = u16::from(*byte);
    }
    let (digits, start) = decimal(error);
    let end = prefix.len() + digits.len() - start;
    message[prefix.len()..end].copy_from_slice(&digits[start..]);
    message[end] = 41;
    unsafe {
        let raw = state(window);
        let caption = if !raw.is_null() && (*raw).save {
            &wide::<8>("Save As\0")[..]
        } else {
            &wide::<5>("Open\0")[..]
        };
        MessageBoxW(window, message.as_ptr(), caption.as_ptr(), 0x10);
    }
}
unsafe fn navigate(window: Handle, path: Vec<u16>) -> Result<(), u32> {
    if attributes(&path)? & 16 == 0 {
        return Err(267);
    }
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            return Err(1400);
        }
        let old = core::mem::replace(&mut (*raw).directory, path);
        if let Err(error) = refresh(window) {
            (*raw).directory = old;
            return Err(error);
        }
        set_text(GetDlgItem(window, NAME), &[])?;
    }
    Ok(())
}
unsafe fn up(window: Handle) -> Result<(), u32> {
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            return Err(1400);
        }
        if (*raw).directory.len() <= 3 {
            return Ok(());
        }
        let end = (*raw)
            .directory
            .iter()
            .rposition(|u| *u == 92)
            .unwrap_or(2)
            .max(2);
        let path = copy(&(&(*raw).directory)[..if end == 2 { 3 } else { end }])?;
        navigate(window, path)
    }
}
unsafe fn selected(window: Handle) -> Result<Option<Vec<u16>>, u32> {
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            return Err(1400);
        }
        let index = SendMessageW(GetDlgItem(window, LIST), 0x188, 0, 0);
        let Some(row) = (&(*raw).rows).get(index as usize) else {
            return Ok(None);
        };
        absolute(&row.name, &(*raw).directory).map(Some)
    }
}
unsafe fn accept(window: Handle, from_list: bool) -> Result<(), u32> {
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            return Err(1400);
        }
        let name = text(GetDlgItem(window, NAME))?;
        let name = if name.len() >= 2 && name[0] == 34 && name.last() == Some(&34) {
            &name[1..name.len() - 1]
        } else {
            &name
        };
        let mut path = if from_list || name.is_empty() {
            let Some(path) = selected(window)? else {
                return Ok(());
            };
            path
        } else {
            if name.iter().any(|u| matches!(*u, 42 | 63)) {
                let split = name
                    .iter()
                    .rposition(|u| matches!(*u, 92 | 47))
                    .map_or(0, |i| i + 1);
                let pattern = copy(&name[split..])?;
                let old_directory = copy(&(*raw).directory)?;
                if split != 0 {
                    let parent = absolute(&name[..split], &(*raw).directory)?;
                    if attributes(&parent)? & 16 == 0 {
                        return Err(267);
                    }
                    (*raw).directory = parent;
                }
                let old_pattern = (*raw).custom_pattern.replace(pattern);
                if let Err(error) = refresh(window) {
                    (*raw).directory = old_directory;
                    (*raw).custom_pattern = old_pattern;
                    return Err(error);
                }
                return Ok(());
            }
            absolute(name, &(*raw).directory)?
        };
        let mut attr = attributes(&path);
        if attr.is_ok_and(|value| value & 16 != 0) {
            return navigate(window, path);
        }
        let leaf = path.iter().rposition(|u| *u == 92).map_or(0, |i| i + 1);
        if !path[leaf..].contains(&46) && !(*raw).extension.is_empty() {
            path.try_reserve((*raw).extension.len() + 1)
                .map_err(|_| 8u32)?;
            path.push(46);
            path.extend_from_slice(&(*raw).extension);
            attr = attributes(&path);
        }
        if (*raw).flags & (PATH_MUST_EXIST | FILE_MUST_EXIST) != 0 {
            let parent = &path[..if leaf <= 3 { 3 } else { leaf - 1 }];
            if attributes(parent)? & 16 == 0 {
                return Err(267);
            }
        }
        if (*raw).flags & FILE_MUST_EXIST != 0 {
            attr?;
        }
        if (*raw).save {
            if attr.is_ok()
                && (*raw).flags & 2 != 0
                && MessageBoxW(
                    window,
                    wide::<36>("Replace the existing selected file?\0").as_ptr(),
                    wide::<8>("Save As\0").as_ptr(),
                    0x34 | 0x100,
                ) != 6
            {
                return Ok(());
            }
            if let Err(error) = attr {
                if error != 2 && error != 3 {
                    return Err(error);
                }
            }
        } else if attr.is_ok() {
            let terminated = file_util::terminated(&path)?;
            let file = files::open(terminated.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
            if file == usize::MAX {
                return Err(GetLastError());
            }
            CloseHandle(file);
        }
        (*raw).readonly = if GetDlgItem(window, READONLY) != 0 {
            SendMessageW(GetDlgItem(window, READONLY), 0xf0, 0, 0) != 0
        } else {
            (*raw).flags & 1 != 0
        };
        (*raw).chosen = path;
        EndDialog(window, 1);
        Ok(())
    }
}
unsafe extern "system" fn input(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let previous = GetWindowLongPtrW(window, -21);
        let record = window_record(window);
        let owner = record.map_or(0, |r| r.parent);
        if !state(owner).is_null() {
            let id = record.unwrap().control_id as i32;
            if message == 0x87
                && lp != 0
                && id == DIRECTORY
                && (*(lp as *const Message)).wparam == 13
            {
                return 4;
            }
            if message == 0x100 && (id == DIRECTORY && wp == 13 || id == LIST && wp == 8) {
                let result = if id == LIST {
                    up(owner)
                } else {
                    text(window).and_then(|value| {
                        let raw = state(owner);
                        let path = absolute(&value, &(*raw).directory)?;
                        navigate(owner, path)
                    })
                };
                if let Err(error) = result {
                    report(owner, error);
                }
                return 0;
            }
        }
        if previous == 0 {
            DefWindowProcW(window, message, wp, lp)
        } else {
            CallWindowProcW(
                Some(core::mem::transmute::<isize, WindowProc>(previous)),
                window,
                message,
                wp,
                lp,
            )
        }
    }
}
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == 0x110 {
            SetWindowLongPtrW(window, 16, lp);
            let raw = lp as *mut Picker;
            let drives = GetDlgItem(window, DRIVE);
            for &letter in &(*raw).drives {
                let label = [letter, 58, 92, 0];
                if SendMessageW(drives, 0x143, 0, label.as_ptr() as isize) < 0 {
                    (*raw).error = 8;
                    EndDialog(window, 0);
                    return 1;
                }
            }
            let filter = GetDlgItem(window, FILTER);
            for item in &(*raw).filters {
                let label = terminated(&item.label);
                match label {
                    Ok(label) => {
                        if SendMessageW(filter, 0x143, 0, label.as_ptr() as isize) < 0 {
                            (*raw).error = 8;
                            EndDialog(window, 0);
                            return 1;
                        }
                    }
                    Err(error) => {
                        (*raw).error = error;
                        EndDialog(window, 0);
                        return 1;
                    }
                }
            }
            SendMessageW(filter, 0x14e, (*raw).index, 0);
            for id in [DIRECTORY, LIST] {
                let child = GetDlgItem(window, id);
                let old = SetWindowLongPtrW(child, -4, input as *const () as isize);
                SetWindowLongPtrW(child, -21, old);
            }
            if let Err(error) = refresh(window)
                .and_then(|()| set_text(GetDlgItem(window, NAME), &(*raw).initial_name))
            {
                (*raw).error = error;
                EndDialog(window, 0);
                return 1;
            }
            let readonly = GetDlgItem(window, READONLY);
            if readonly != 0 {
                SendMessageW(readonly, 0xf1, usize::from((*raw).flags & 1 != 0), 0);
            }
            let edit = GetDlgItem(window, NAME);
            SendMessageW(edit, 0xc5, 511, 0);
            SetFocus(edit);
            SendMessageW(edit, 0xb1, 0, -1);
            return 0;
        }
        let raw = state(window);
        if raw.is_null() {
            return 0;
        }
        if message == WM_CLOSE || message == 0x111 && wp as u16 == 2 {
            EndDialog(window, 0);
            return 1;
        }
        if message == 0x111 && !(*raw).reloading {
            let id = wp as u16 as i32;
            let code = wp >> 16;
            let result = if id == 1 {
                accept(window, GetFocus() == GetDlgItem(window, LIST))
            } else if id == DRIVE && code == 1 {
                let index = SendMessageW(GetDlgItem(window, DRIVE), 0x147, 0, 0);
                if let Some(&letter) = (&(*raw).drives).get(index as usize) {
                    let previous_name = if (*raw).save {
                        text(GetDlgItem(window, NAME)).ok()
                    } else {
                        None
                    };
                    let result = copy(&[letter, 58, 92]).and_then(|p| navigate(window, p));
                    if result.is_ok() {
                        if let Some(name) = previous_name {
                            let _ = set_text(GetDlgItem(window, NAME), &name);
                        }
                    }
                    if result.is_err() {
                        if let Some(old) = (*raw)
                            .drives
                            .iter()
                            .position(|&d| Some(&d) == (*raw).directory.first())
                        {
                            SendMessageW(GetDlgItem(window, DRIVE), 0x14e, old, 0);
                        }
                    }
                    result
                } else {
                    Ok(())
                }
            } else if id == UP {
                up(window)
            } else if id == LIST && code == 2 {
                accept(window, true)
            } else if id == LIST && code == 1 {
                let index = SendMessageW(GetDlgItem(window, LIST), 0x188, 0, 0);
                if let Some(row) = (&(*raw).rows).get(index as usize) {
                    set_text(GetDlgItem(window, NAME), &row.name)
                } else {
                    Ok(())
                }
            } else if id == FILTER && code == 1 {
                let index = SendMessageW(GetDlgItem(window, FILTER), 0x147, 0, 0);
                if index >= 0 && (index as usize) < (*raw).filters.len() {
                    let old_index = core::mem::replace(&mut (*raw).index, index as usize);
                    let old_pattern = (*raw).custom_pattern.take();
                    let result = refresh(window);
                    if result.is_err() {
                        (*raw).index = old_index;
                        (*raw).custom_pattern = old_pattern;
                        SendMessageW(GetDlgItem(window, FILTER), 0x14e, old_index, 0);
                    }
                    result
                } else {
                    Ok(())
                }
            } else {
                return 0;
            };
            if let Err(error) = result {
                if error == 8 {
                    (*raw).error = error;
                    EndDialog(window, 0);
                    return 1;
                }
                report(window, error);
                let edit = GetDlgItem(window, NAME);
                SetFocus(edit);
                SendMessageW(edit, 0xb1, 0, -1);
            }
            return 1;
        }
        0
    }
}
unsafe fn choose(request: *mut OpenFileName, save: bool) -> Result<bool, (u32, u32)> {
    if request.is_null() {
        return Err((2, 87));
    }
    let config = unsafe { request.read() };
    if config.size as usize != core::mem::size_of::<OpenFileName>() {
        return Err((1, 87));
    }
    let admitted = 0x80000
        | 0x800
        | 0x1000
        | 8
        | 4
        | 1
        | 0x400
        | 0x200000
        | 0x40000
        | if save { 2 } else { 0 };
    if config.flags & !admitted != 0
        || !config.custom_filter.is_null()
        || config.hook != 0
        || !config.template_name.is_null()
        || config.extended_flags != 0
    {
        return Err((2, 50));
    }
    if config.file.is_null() || config.max_file == 0 {
        return Err((2, 87));
    }
    if config.window != 0 && unsafe { window_record(config.window) }.is_none() {
        return Err((2, 1400));
    }
    let prepare = (|| -> Result<_, u32> {
        let mut cwd = [0; 512];
        let count = unsafe { GetCurrentDirectoryW(512, cwd.as_mut_ptr()) };
        if count == 0 || count >= 512 {
            return Err(206);
        }
        let mut directory = copy(&cwd[..count as usize])?;
        let initial_dir = unsafe { captured(config.directory, 511) }?;
        if !initial_dir.is_empty() {
            if let Ok(candidate) = absolute(&initial_dir, &directory) {
                if attributes(&candidate).is_ok_and(|a| a & 16 != 0) {
                    directory = candidate;
                }
            }
        }
        let mut initial_name =
            unsafe { captured(config.file, (config.max_file as usize - 1).min(32767)) }?;
        if initial_name.iter().any(|u| matches!(*u, 92 | 47)) {
            let full = absolute(&initial_name, &directory)?;
            if attributes(&full).is_ok_and(|a| a & 16 != 0) {
                directory = full;
                initial_name.clear();
            } else if let Some(index) = full.iter().rposition(|u| *u == 92) {
                let parent = copy(&full[..if index == 2 { 3 } else { index }])?;
                if attributes(&parent).is_ok_and(|a| a & 16 != 0) {
                    directory = parent;
                    initial_name = copy(&full[index + 1..])?;
                }
            }
        }
        let filters = unsafe { filters(config.filter) }?;
        let index = (config.filter_index as usize).saturating_sub(1);
        let index = if index < filters.len() { index } else { 0 };
        let extension = unsafe { captured(config.default_extension, 511) }?;
        let title = if config.title.is_null() {
            if save {
                copy(&wide::<7>("Save As"))?
            } else {
                copy(&wide::<4>("Open"))?
            }
        } else {
            unsafe { captured(config.title, 63) }?
        };
        let mut builder = builder::Builder::new(
            [0, 0, 320, 248],
            &title,
            if !save && config.flags & 4 == 0 {
                13
            } else {
                12
            },
        )?;
        for (class, id, rect, style, label) in [
            (0x82, 0xffff, [8, 8, 44, 12], 0, "&Look in:"),
            (0x85, DRIVE, [54, 6, 42, 84], 0x10000 | 3, ""),
            (
                0x81,
                DIRECTORY,
                [100, 6, 158, 14],
                0x10000 | 0x800000 | 0x80,
                "",
            ),
            (0x80, UP, [264, 6, 48, 15], 0x10000, "&Up"),
            (
                0x83,
                LIST,
                [8, 28, 304, 140],
                0x10000 | 0x800000 | 0x200000 | 0x100 | 1,
                "",
            ),
            (0x82, 0xffff, [8, 176, 44, 12], 0, "File &name:"),
            (
                0x81,
                NAME,
                [54, 172, 184, 14],
                0x10000 | 0x800000 | 0x80,
                "",
            ),
            (
                0x80,
                1,
                [248, 172, 64, 15],
                0x10000 | 1,
                if save { "&Save" } else { "&Open" },
            ),
            (0x82, 0xffff, [8, 200, 45, 12], 0, "Files of &type:"),
            (0x85, FILTER, [54, 194, 184, 72], 0x10000 | 0x200000 | 3, ""),
            (0x80, 2, [248, 196, 64, 15], 0x10000, "Cancel"),
            (0x82, STATUS, [8, 234, 304, 10], 0x80, ""),
        ] {
            let label = label.encode_utf16().collect::<Vec<_>>();
            builder.item(class, id as u16, style, rect, &label)?;
        }
        if !save && config.flags & 4 == 0 {
            builder.item(
                0x80,
                READONLY as u16,
                0x10000 | 3,
                [54, 216, 184, 12],
                &wide::<18>("Open as &read-only"),
            )?;
        }
        let drive_mask = unsafe { GetLogicalDrives() };
        Ok((
            builder,
            Picker {
                directory,
                filters,
                index,
                rows: Vec::new(),
                initial_name,
                chosen: Vec::new(),
                extension,
                flags: config.flags,
                custom_pattern: None,
                reloading: false,
                error: 0,
                readonly: config.flags & 1 != 0,
                save,
                drives: (0..26)
                    .filter(|&i| drive_mask & (1 << i) != 0)
                    .map(|i| 65 + i as u16)
                    .collect(),
            },
        ))
    })();
    let (builder, mut state) = prepare.map_err(|error| (2, error))?;
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(ptr::null()),
            builder.pointer(),
            config.window,
            Some(procedure),
            &mut state as *mut _ as isize,
        )
    };
    if result < 0 {
        return Err((0xffff, unsafe { GetLastError() }));
    }
    if state.error != 0 {
        return Err((2, state.error));
    }
    if result != 1 {
        return Ok(false);
    }
    let needed = state.chosen.len() + 1;
    if needed > config.max_file as usize {
        unsafe {
            config.file.write(needed.min(u16::MAX as usize) as u16);
        }
        return Err((0x3003, 122));
    }
    let file_offset = state
        .chosen
        .iter()
        .rposition(|u| *u == 92)
        .map_or(0, |i| i + 1);
    let extension_offset = state.chosen[file_offset..]
        .iter()
        .rposition(|u| *u == 46)
        .map_or(0, |i| file_offset + i + 1);
    if !config.file_title.is_null()
        && config.max_file_title != 0
        && needed - file_offset > config.max_file_title as usize
    {
        return Err((0x3003, 122));
    }
    unsafe {
        ptr::copy(state.chosen.as_ptr(), config.file, state.chosen.len());
        config.file.add(state.chosen.len()).write(0);
        if !config.file_title.is_null() && config.max_file_title != 0 {
            ptr::copy(
                state.chosen.as_ptr().add(file_offset),
                config.file_title,
                state.chosen.len() - file_offset,
            );
            config
                .file_title
                .add(state.chosen.len() - file_offset)
                .write(0);
        }
        (*request).filter_index = state.index as u32 + 1;
        (*request).file_offset = file_offset as u16;
        (*request).extension_offset = extension_offset as u16;
        (*request).flags = (config.flags & !0x401) | u32::from(state.readonly);
        if !state.extension.is_empty()
            && extension_offset != 0
            && !state.chosen[extension_offset..]
                .iter()
                .map(|u| if (65..=90).contains(u) { *u + 32 } else { *u })
                .eq(state
                    .extension
                    .iter()
                    .map(|u| if (65..=90).contains(u) { *u + 32 } else { *u }))
        {
            (*request).flags |= 0x400;
        }
    }
    Ok(true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetOpenFileNameW(request: *mut OpenFileName) -> i32 {
    unsafe { pick(request, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSaveFileNameW(request: *mut OpenFileName) -> i32 {
    unsafe { pick(request, true) }
}
unsafe fn pick(request: *mut OpenFileName, save: bool) -> i32 {
    unsafe {
        EXTENDED_ERROR = 0;
    }
    match unsafe { choose(request, save) } {
        Ok(result) => {
            unsafe {
                EXTENDED_ERROR = 0;
            }
            i32::from(result)
        }
        Err((extended, error)) => {
            unsafe {
                EXTENDED_ERROR = extended;
                SetLastError(error);
            }
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CommDlgExtendedError() -> u32 {
    unsafe { EXTENDED_ERROR }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChooseColorW(request: *mut c_void) -> i32 {
    // No color picker template is installed. Distinguish this from Cancel.
    unsafe {
        EXTENDED_ERROR = if request.is_null() { 2 } else { 6 };
        SetLastError(50);
    }
    0
}

// OPENFILENAMEA and W have the same pointer layout. Keep all string
// buffers local until the shared picker has accepted the selection.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSaveFileNameA(request: *mut OpenFileName) -> i32 {
    unsafe { pick_ansi(request, true) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetOpenFileNameA(request: *mut OpenFileName) -> i32 {
    unsafe { pick_ansi(request, false) }
}

unsafe fn pick_ansi(request: *mut OpenFileName, save: bool) -> i32 {
    let fail = |extended, error| {
        unsafe {
            EXTENDED_ERROR = extended;
            SetLastError(error);
        }
        0
    };
    if request.is_null() {
        return fail(2, 87);
    }
    if unsafe { (*request).size } as usize != size_of::<OpenFileName>() {
        return fail(1, 87);
    }
    let input = unsafe { request.read() };
    if input.file.is_null() || input.max_file == 0 {
        return fail(2, 87);
    }
    let prepare = || -> Result<_, u32> {
        let directory = unsafe { ansi::wide(input.directory.cast()) }?;
        let title = unsafe { ansi::wide(input.title.cast()) }?;
        let ext = unsafe { ansi::wide(input.default_extension.cast()) }?;
        let mut filter = Vec::new();
        if !input.filter.is_null() {
            let mut last = false;
            for i in 0..32767 {
                let b = unsafe { input.filter.cast::<u8>().add(i).read() };
                filter.try_reserve(1).map_err(|_| 8u32)?;
                filter.push(nls::codepage::decode_byte(b));
                if b == 0 && (i == 0 || last) {
                    break;
                }
                last = b == 0;
            }
            if filter.len() >= 32767 {
                return Err(87);
            }
        }
        let buffer = |n: u32| -> Result<Vec<u16>, u32> {
            let mut bytes = Vec::new();
            let limit = n.min(32768) as usize;
            bytes.try_reserve_exact(limit).map_err(|_| 8u32)?;
            bytes.resize(limit, 0);
            Ok(bytes)
        };
        let mut file = buffer(input.max_file)?;
        let mut terminated = false;
        for (i, u) in file.iter_mut().enumerate() {
            let b = unsafe { input.file.cast::<u8>().add(i).read() };
            if b == 0 {
                terminated = true;
                break;
            }
            *u = nls::codepage::decode_byte(b)
        }
        if !terminated {
            return Err(87);
        }
        Ok((
            directory,
            title,
            ext,
            filter,
            file,
            buffer(input.max_file_title)?,
        ))
    };
    let (directory, title, ext, filter, mut file, mut name) = match prepare() {
        Ok(v) => v,
        Err(e) => return fail(2, e),
    };
    let mut config = OpenFileName {
        directory: ansi::optional(&directory),
        title: ansi::optional(&title),
        default_extension: ansi::optional(&ext),
        filter: ansi::optional(&filter),
        file: file.as_mut_ptr(),
        max_file: file.len() as u32,
        file_title: if input.file_title.is_null() {
            ptr::null_mut()
        } else {
            name.as_mut_ptr()
        },
        max_file_title: name.len() as u32,
        ..input
    };
    if unsafe { pick(&mut config, save) } == 0 {
        if unsafe { CommDlgExtendedError() } == 0x3003 && input.max_file >= 2 {
            unsafe { input.file.write_unaligned(file[0]) }
        }
        return 0;
    }
    unsafe {
        let n = file.iter().position(|&u| u == 0).unwrap_or(file.len());
        ansi::copy(&file[..n], input.file.cast(), input.max_file);
        if !input.file_title.is_null() && !name.is_empty() {
            let n = name.iter().position(|&u| u == 0).unwrap_or(name.len());
            ansi::copy(&name[..n], input.file_title.cast(), input.max_file_title);
        }
        (*request).flags = config.flags;
        (*request).filter_index = config.filter_index;
        (*request).file_offset = config.file_offset;
        (*request).extension_offset = config.extension_offset;
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChooseFontW(request: *mut c_void) -> i32 {
    // The dialog template is unavailable. Leave the caller's LOGFONT intact.
    unsafe {
        EXTENDED_ERROR = if request.is_null() { 2 } else { 6 };
        SetLastError(50);
    }
    0
}

// The current common dialog provider has no printer backend.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PrintDlgA(request: *mut c_void) -> i32 {
    unsafe {
        EXTENDED_ERROR = if request.is_null() { 2 } else { 0x1008 };
        SetLastError(50)
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PageSetupDlgA(request: *mut c_void) -> i32 {
    unsafe { PrintDlgA(request) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChooseColorA(request: *mut c_void) -> i32 {
    unsafe { ChooseColorW(request) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChooseFontA(request: *mut c_void) -> i32 {
    unsafe { ChooseFontW(request) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredUIPromptForWindowsCredentialsW(
    _info: *const c_void,
    _error: u32,
    _package: *mut u32,
    _input: *const c_void,
    _input_size: u32,
    _output: *mut *mut c_void,
    _size: *mut u32,
    _save: *mut i32,
    _flags: u32,
) -> u32 {
    50
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PrintDlgExW(request: *mut c_void) -> u32 {
    if request.is_null() {
        0x80070057
    } else {
        0x80004001
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredUIPromptForCredentialsW(
    _info: *const c_void,
    _target: *const u16,
    _context: *mut c_void,
    _error: u32,
    _user: *mut u16,
    _user_cap: u32,
    _password: *mut u16,
    _password_cap: u32,
    _save: *mut i32,
    _flags: u32,
) -> u32 {
    50
}
