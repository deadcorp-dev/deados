//! Legacy wide argv and an owned first-call environment snapshot. This profile
//! serializes one user thread per process; future thread support must move errno
//! to its per-thread CRT state without changing the exported pointer ABI.
use crate::{FindClose, FindDataW, FindFirstFileW, FindNextFileW, GetLastError};
use alloc::vec::Vec;
use core::{ffi::c_int, ptr};
const ENOMEM: i32 = 12;
const EINVAL: i32 = 22;
#[repr(C)]
pub struct Startup {
    pub new_mode: i32,
}
static mut ERRNO: i32 = 0;
static mut NEW_MODE: i32 = 0;
static mut ARGUMENTS: Option<Strings> = None;
static mut ENVIRONMENT: Option<Strings> = None;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _errno() -> *mut c_int {
    &raw mut ERRNO
}
#[cfg_attr(feature = "exports", unsafe(export_name = "?_query_new_mode@@YAHXZ"))]
pub unsafe extern "C" fn _query_new_mode() -> i32 {
    unsafe { NEW_MODE }
}

struct Strings {
    rows: Vec<Vec<u16>>,
    pointers: Vec<*mut u16>,
}
fn copy_string(text: &[u16]) -> Result<Vec<u16>, i32> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(text.len().checked_add(1).ok_or(ENOMEM)?)
        .map_err(|_| ENOMEM)?;
    result.extend_from_slice(text);
    result.push(0);
    Ok(result)
}
fn push(rows: &mut Vec<Vec<u16>>, row: Vec<u16>) -> Result<(), i32> {
    rows.try_reserve(1).map_err(|_| ENOMEM)?;
    rows.push(row);
    Ok(())
}
impl Strings {
    fn new(mut rows: Vec<Vec<u16>>) -> Result<Self, i32> {
        let mut pointers = Vec::new();
        pointers
            .try_reserve_exact(rows.len().checked_add(1).ok_or(ENOMEM)?)
            .map_err(|_| ENOMEM)?;
        for row in &mut rows {
            pointers.push(row.as_mut_ptr());
        }
        pointers.push(ptr::null_mut());
        Ok(Self { rows, pointers })
    }
}
struct Search(crate::Handle);
impl Drop for Search {
    fn drop(&mut self) {
        unsafe {
            FindClose(self.0);
        }
    }
}
fn folded(unit: u16) -> u16 {
    if (65..=90).contains(&unit) {
        unit + 32
    } else {
        unit
    }
}
unsafe fn expand(text: &[u16], rows: &mut Vec<Vec<u16>>) -> Result<(), i32> {
    if !text.iter().any(|u| matches!(*u, 42 | 63)) {
        return push(rows, copy_string(text)?);
    }
    let pattern = copy_string(text)?;
    let mut data: FindDataW = unsafe { core::mem::zeroed() };
    let handle = unsafe { FindFirstFileW(pattern.as_ptr(), &mut data) };
    if handle as usize == usize::MAX {
        let error = unsafe { GetLastError() };
        if matches!(error, 8 | 14) {
            return Err(ENOMEM);
        }
        return push(rows, copy_string(text)?);
    }
    let _search = Search(handle);
    let prefix = text
        .iter()
        .rposition(|u| matches!(*u, 47 | 92 | 58))
        .map_or(0, |at| at + 1);
    let mut matches = Vec::new();
    loop {
        let n = data.file_name.iter().position(|u| *u == 0).ok_or(EINVAL)?;
        let name = &data.file_name[..n];
        if name != [46] && name != [46, 46] {
            let mut row = Vec::new();
            row.try_reserve_exact(
                prefix
                    .checked_add(n)
                    .and_then(|v| v.checked_add(1))
                    .ok_or(ENOMEM)?,
            )
            .map_err(|_| ENOMEM)?;
            row.extend_from_slice(&text[..prefix]);
            row.extend_from_slice(name);
            row.push(0);
            push(&mut matches, row)?;
        }
        if unsafe { FindNextFileW(handle, &mut data) } == 0 {
            let error = unsafe { GetLastError() };
            if error != 18 {
                return Err(if matches!(error, 8 | 14) {
                    ENOMEM
                } else {
                    EINVAL
                });
            }
            break;
        }
    }
    if matches.is_empty() {
        return push(rows, copy_string(text)?);
    }
    // Same selected case-insensitive ASCII namespace as the file provider.
    matches.sort_unstable_by(|a, b| {
        a.iter()
            .copied()
            .map(folded)
            .cmp(b.iter().copied().map(folded))
    });
    for row in matches {
        push(rows, row)?;
    }
    Ok(())
}
unsafe fn arguments(wildcard: bool) -> Result<Strings, i32> {
    let line = unsafe { crate::text::units(super::_wcmdln, 32766) }.ok_or(EINVAL)?;
    let size = line.len().checked_add(2).ok_or(ENOMEM)?;
    let mut text = Vec::new();
    text.try_reserve_exact(size).map_err(|_| ENOMEM)?;
    text.resize(size, 0);
    let mut starts = Vec::new();
    starts.try_reserve_exact(size).map_err(|_| ENOMEM)?;
    starts.resize(size, 0);
    let count =
        deados_parameters::crt::arguments(line, &mut text, &mut starts).map_err(|_| EINVAL)?;
    let mut rows = Vec::new();
    for (i, &start) in starts[..count].iter().enumerate() {
        let end = text[start..].iter().position(|v| *v == 0).ok_or(EINVAL)? + start;
        let argument = &text[start..end];
        if wildcard && i != 0 {
            unsafe {
                expand(argument, &mut rows)?;
            }
        } else {
            push(&mut rows, copy_string(argument)?)?;
        }
    }
    Strings::new(rows)
}
unsafe fn environment() -> Result<Strings, i32> {
    let owned = unsafe { crate::GetEnvironmentStringsW() };
    if owned.is_null() {
        return Err(ENOMEM);
    }
    struct Environment(*mut u16);
    impl Drop for Environment {
        fn drop(&mut self) {
            unsafe {
                crate::FreeEnvironmentStringsW(self.0);
            }
        }
    }
    let _owned = Environment(owned);
    let mut rows = Vec::new();
    let mut at = 0;
    // The selected process environment is bounded to 4096 UTF-16 units.
    loop {
        if at >= 4096 {
            return Err(EINVAL);
        }
        if unsafe { *owned.add(at) } == 0 {
            break;
        }
        let row = unsafe { crate::text::units(owned.add(at), 4095 - at) }.ok_or(EINVAL)?;
        push(&mut rows, copy_string(row)?)?;
        at += row.len() + 1;
    }
    Strings::new(rows)
}

/// # Safety
/// Writable out-pointers and a valid startup descriptor are required. Returned
/// argument arrays last until the next call; the environment snapshot lasts
/// until CRT teardown. Native legacy calls rebuild argv and retain envp.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn __wgetmainargs(
    argc: *mut i32,
    argv: *mut *mut *mut u16,
    env: *mut *mut *mut u16,
    wildcard: i32,
    startup: *const Startup,
) -> i32 {
    let result = (|| -> Result<(), i32> {
        if argc.is_null() || argv.is_null() || env.is_null() || startup.is_null() {
            return Err(EINVAL);
        }
        let mode = unsafe { (*startup).new_mode };
        if !matches!(mode, 0 | 1) {
            return Err(EINVAL);
        }
        let mut next = unsafe { arguments(wildcard != 0)? };
        let count = i32::try_from(next.rows.len()).map_err(|_| ENOMEM)?;
        let mut snapshot = if unsafe { (&raw const ENVIRONMENT).as_ref().unwrap().is_none() } {
            Some(unsafe { environment()? })
        } else {
            None
        };
        unsafe {
            if let Some(snapshot) = snapshot.take() {
                (&raw mut ENVIRONMENT).write(Some(snapshot));
            }
            let environment = (&raw mut ENVIRONMENT).as_mut().unwrap().as_mut().unwrap();
            argc.write(count);
            argv.write(next.pointers.as_mut_ptr());
            env.write(environment.pointers.as_mut_ptr());
            NEW_MODE = mode;
            // Build the next allocation while the old one is retained, then
            // replace it. The returned pointers never name dropped storage.
            let old = ptr::replace(&raw mut ARGUMENTS, Some(next));
            drop(old);
        }
        Ok(())
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            unsafe {
                ERRNO = error;
            }
            -1
        }
    }
}
pub(super) unsafe fn cleanup() {
    unsafe {
        drop(ptr::replace(&raw mut ARGUMENTS, None));
        drop(ptr::replace(&raw mut ENVIRONMENT, None));
        drop(ptr::replace(&raw mut ARGS_A, None));
        drop(ptr::replace(&raw mut CURRENT, None));
        drop(ptr::replace(&raw mut INITIAL, None));
        _acmdln = ptr::null_mut();
        __initenv = ptr::null_mut();
    }
}

// ANSI storage stays separate so callers of __wgetmainargs keep their pointers.
struct Narrow {
    rows: Vec<Vec<u8>>,
    pointers: Vec<*mut u8>,
}
impl Narrow {
    unsafe fn from_wide(strings: Strings) -> Result<Self, i32> {
        let mut rows = Vec::new();
        let mut pointers = Vec::new();
        rows.try_reserve_exact(strings.rows.len())
            .map_err(|_| ENOMEM)?;
        pointers
            .try_reserve_exact(strings.rows.len() + 1)
            .map_err(|_| ENOMEM)?;
        for wide in strings.rows {
            let mut row = unsafe { narrow(&wide) }?;
            pointers.push(row.as_mut_ptr());
            rows.push(row);
        }
        pointers.push(ptr::null_mut());
        Ok(Self { rows, pointers })
    }
}

pub(super) unsafe fn narrow(wide: &[u16]) -> Result<Vec<u8>, i32> {
    let mut row = Vec::new();
    row.try_reserve_exact(wide.len()).map_err(|_| ENOMEM)?;
    let n = unsafe {
        deados_bindings::WideCharToMultiByte(
            0,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            row.as_mut_ptr(),
            wide.len() as i32,
            ptr::null(),
            ptr::null_mut(),
        )
    };
    if n <= 0 {
        return Err(EINVAL);
    }
    unsafe { row.set_len(n as usize) };
    Ok(row)
}
pub(super) unsafe fn wide(s: *const u8) -> Result<Vec<u16>, i32> {
    if s.is_null() {
        return Err(EINVAL);
    }
    let n = unsafe { crate::strlen(s.cast()) };
    if n > 32766 {
        return Err(EINVAL);
    }
    let mut row = Vec::new();
    row.try_reserve_exact(n + 1).map_err(|_| ENOMEM)?;
    let n = unsafe {
        deados_bindings::MultiByteToWideChar(0, 0, s, -1, row.as_mut_ptr(), (n + 1) as i32)
    };
    if n <= 0 {
        return Err(EINVAL);
    }
    unsafe { row.set_len(n as usize) };
    Ok(row)
}
static mut ARGS_A: Option<Narrow> = None;
static mut INITIAL: Option<Narrow> = None;
static mut CURRENT: Option<Narrow> = None;
#[unsafe(no_mangle)]
pub static mut __initenv: *mut *mut u8 = ptr::null_mut();
#[unsafe(no_mangle)]
pub static mut _acmdln: *mut u8 = ptr::null_mut();

pub(super) unsafe fn attach() -> Result<(), i32> {
    unsafe {
        let command = deados_bindings::GetCommandLineA();
        if command.is_null() {
            return Err(ENOMEM);
        }
        let mut snapshot = Narrow::from_wide(environment()?)?;
        _acmdln = command;
        __initenv = snapshot.pointers.as_mut_ptr();
        (&raw mut INITIAL).write(Some(snapshot));
        Ok(())
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __getmainargs(
    argc: *mut i32,
    argv: *mut *mut *mut u8,
    env: *mut *mut *mut u8,
    wildcard: i32,
    startup: *const Startup,
) -> i32 {
    unsafe {
        if argc.is_null()
            || argv.is_null()
            || env.is_null()
            || startup.is_null()
            || !matches!((*startup).new_mode, 0 | 1)
        {
            ERRNO = EINVAL;
            return -1;
        }
        match arguments(wildcard != 0).and_then(|a| Narrow::from_wide(a)) {
            Ok(mut next) => {
                argc.write(next.rows.len() as i32);
                argv.write(next.pointers.as_mut_ptr());
                env.write(__initenv);
                NEW_MODE = (*startup).new_mode;
                drop(ptr::replace(&raw mut ARGS_A, Some(next)));
                0
            }
            Err(e) => {
                ERRNO = e;
                -1
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getenv(name: *const u8) -> *mut u8 {
    unsafe {
        if name.is_null() || *name == 0 {
            return ptr::null_mut();
        }
        let key = core::slice::from_raw_parts(name, crate::strlen(name.cast()));
        let snapshot = (&*(&raw const CURRENT))
            .as_ref()
            .or((&*(&raw const INITIAL)).as_ref());
        if let Some(snapshot) = snapshot {
            for row in &snapshot.rows {
                if row.get(key.len()) == Some(&b'=') && key.eq_ignore_ascii_case(&row[..key.len()])
                {
                    return row.as_ptr().add(key.len() + 1).cast_mut();
                }
            }
        }
        ptr::null_mut()
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _putenv(expr: *const u8) -> i32 {
    unsafe {
        let result = (|| -> Result<(), i32> {
            let mut row = wide(expr)?;
            let at = row
                .iter()
                .position(|&v| v == 61)
                .filter(|&i| i != 0)
                .ok_or(EINVAL)?;
            row[at] = 0;
            let value = if row[at + 1] == 0 {
                ptr::null()
            } else {
                row.as_ptr().add(at + 1)
            };
            let mut next = environment()?;
            next.rows.retain(|entry| {
                entry.len() <= at
                    || entry[at] != 61
                    || !entry[..at]
                        .iter()
                        .copied()
                        .map(folded)
                        .eq(row[..at].iter().copied().map(folded))
            });
            if !value.is_null() {
                let mut addition = copy_string(&row[..row.len() - 1])?;
                addition[at] = 61;
                push(&mut next.rows, addition)?;
            }
            let snapshot = Narrow::from_wide(next)?;
            if deados_bindings::SetEnvironmentVariableW(row.as_ptr(), value) == 0
                && !(value.is_null() && GetLastError() == 203)
            {
                return Err(EINVAL);
            }
            drop(ptr::replace(&raw mut CURRENT, Some(snapshot)));
            Ok(())
        })();
        match result {
            Ok(()) => 0,
            Err(e) => {
                ERRNO = e;
                -1
            }
        }
    }
}
