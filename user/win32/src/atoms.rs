//! Global atom APIs over the shared session atom table.
use crate::{SetLastError, files::status_error, ntdll::invoke};

fn integer(value: u32) -> u16 {
    if (1..0xc000).contains(&value) {
        value as u16
    } else {
        unsafe { SetLastError(87) };
        0
    }
}

fn service(operation: u64, value: u64, length: u64) -> u16 {
    let status = unsafe { invoke(deados_abi::ATOM_SERVICE, operation, value, length, 0, 0, 0) };
    if status < 0 {
        unsafe { SetLastError(status_error(status)) };
        0
    } else {
        status as u16
    }
}

unsafe fn lookup(operation: u64, name: *const u16) -> u16 {
    if name.is_null() {
        return 0;
    }
    if name.addr() <= u16::MAX as usize {
        return integer(name.addr() as u32);
    }
    let Some(text) = (unsafe { crate::process::units(name, 255) }) else {
        unsafe { SetLastError(if operation == 3 { 234 } else { 87 }) };
        return 0;
    };
    if text.is_empty() && operation == 3 {
        return 0;
    }
    if text.is_empty() {
        unsafe { SetLastError(123) };
        return 0;
    }
    if let Some(digits) = text.strip_prefix(&[b'#' as u16])
        && !digits.is_empty()
        && digits.iter().all(|unit| (48..=57).contains(unit))
    {
        let value = digits.iter().fold(0u32, |value, &unit| {
            value
                .saturating_mul(10)
                .saturating_add(u32::from(unit - 48))
        });
        return integer(value);
    }
    service(operation, name as u64, text.len() as u64)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GlobalAddAtomW(name: *const u16) -> u16 {
    unsafe { lookup(0, name) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GlobalFindAtomW(name: *const u16) -> u16 {
    unsafe { lookup(1, name) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GlobalDeleteAtom(atom: u16) -> u16 {
    if atom >= 0xc000 {
        service(2, u64::from(atom), 0);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterWindowMessageW(name: *const u16) -> u32 {
    u32::from(unsafe { lookup(3, name) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterClipboardFormatW(name: *const u16) -> u32 {
    u32::from(unsafe { lookup(3, name) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterWindowMessageA(name: *const u8) -> u32 {
    match unsafe { crate::files::WideName::from_ansi(name) } {
        Ok(wide) => unsafe { RegisterWindowMessageW(wide.as_ptr()) },
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterClipboardFormatA(name: *const u8) -> u32 {
    unsafe { RegisterWindowMessageA(name) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GlobalAddAtomA(name: *const u8) -> u16 {
    if name.addr() <= 65535 {
        return unsafe { GlobalAddAtomW(name.cast()) };
    }
    match unsafe { crate::ansi::wide(name) } {
        Ok(wide) => unsafe { GlobalAddAtomW(wide.as_ptr()) },
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

pub(crate) fn read_name(op: u64, atom: u32, buffer: &mut [u16; 255]) -> usize {
    service(op, atom as u64, buffer.as_mut_ptr() as u64) as usize
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipboardFormatNameA(format: u32, out: *mut u8, cap: i32) -> i32 {
    if out.is_null() || cap <= 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut buf = [0; 255];
    let n = read_name(deados_abi::READ_USER_NAME, format, &mut buf);
    if n == 0 {
        return 0;
    }
    let mut used = 0;
    for ch in char::decode_utf16(buf[..n].iter().copied()).take(cap as usize - 1) {
        unsafe {
            out.add(used)
                .write(ch.map_or(b'?', crate::nls::codepage::encode_scalar))
        };
        used += 1;
    }
    unsafe { out.add(used).write(0) };
    used as i32
}
