//! Win32 lexical DOS path expansion and buffer semantics.

use crate::{GetCurrentDirectoryW, SetLastError};
use core::ptr;
use deados_filename::path::display::{self, append, drive, separator};

pub(crate) const PATH_LIMIT: usize = 512;
const PATH_NOT_FOUND: u32 = 3;
const INVALID_PARAMETER: u32 = 87;
const INVALID_NAME: u32 = 123;
const NAME_TOO_LONG: u32 = 206;

pub(crate) struct Qualified {
    pub length: usize,
    pub prefilled: usize,
    bare_device: bool,
}

fn ascii_eq(name: &[u16], expected: &[u8]) -> bool {
    name.len() == expected.len()
        && name.iter().zip(expected).all(|(&unit, byte)| {
            u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(byte))
        })
}

fn dos_device(input: &[u16]) -> Option<&[u16]> {
    let start = input.iter().rposition(|&u| separator(u)).map_or_else(
        || if input.get(1) == Some(&58) { 2 } else { 0 },
        |index| index + 1,
    );
    let leaf = &input[start..];
    let end = leaf.iter().rposition(|&u| !matches!(u, 32 | 46 | 58))? + 1;
    let name = &leaf[..end];
    if [b"CON", b"PRN", b"AUX", b"NUL"]
        .iter()
        .any(|known| ascii_eq(name, *known))
        || (name.len() == 4
            && matches!(name[3], 49..=57 | 0xb9 | 0xb2 | 0xb3)
            && (ascii_eq(&name[..3], b"COM") || ascii_eq(&name[..3], b"LPT")))
    {
        Some(name)
    } else {
        None
    }
}

pub(crate) fn qualify(input: &[u16], buffer: &mut [u16; PATH_LIMIT]) -> Result<Qualified, u32> {
    if input.iter().all(|&unit| unit == 32) {
        return Err(INVALID_NAME);
    }
    if let Some(prefilled) = display::network_prefix(input) {
        return Ok(Qualified {
            length: append(buffer, 0, input)?,
            prefilled,
            bare_device: false,
        });
    }
    if let Some(device) = dos_device(input) {
        let prefix = append(buffer, 0, &[92, 92, 46, 92])?;
        return Ok(Qualified {
            length: append(buffer, prefix, device)?,
            prefilled: 0,
            bare_device: true,
        });
    }
    let letter = if input.get(1) == Some(&58) {
        Some(drive(input[0]).ok_or(INVALID_NAME)?)
    } else {
        None
    };
    if letter.is_some() && input.get(2).is_some_and(|&unit| separator(unit)) {
        return Ok(Qualified {
            length: append(buffer, 0, input)?,
            prefilled: 0,
            bare_device: false,
        });
    }

    let mut length =
        unsafe { GetCurrentDirectoryW(PATH_LIMIT as u32, buffer.as_mut_ptr()) } as usize;
    if !(3..PATH_LIMIT).contains(&length) {
        return Err(PATH_NOT_FOUND);
    }
    if separator(input[0]) {
        return Ok(Qualified {
            length: append(buffer, 2, input)?,
            prefilled: 2,
            bare_device: false,
        });
    }

    let tail = if let Some(letter) = letter {
        if !drive(buffer[0]).is_some_and(|base| letter.eq_ignore_ascii_case(&base)) {
            buffer[..3].copy_from_slice(&[u16::from(letter.to_ascii_uppercase()), 58, 92]);
            length = 3;
        }
        &input[2..]
    } else {
        input
    };
    if tail.is_empty() || tail == [46] {
        return Ok(Qualified {
            length,
            prefilled: length,
            bare_device: false,
        });
    }
    if buffer[length - 1] != 92 {
        length = append(buffer, length, &[92])?;
    }
    Ok(Qualified {
        length: append(buffer, length, tail)?,
        prefilled: length,
        bare_device: false,
    })
}

pub(crate) unsafe fn copy_prefilled(
    path: &[u16],
    prefilled: usize,
    output: *mut u16,
    capacity: usize,
) {
    let count = capacity.min(prefilled);
    if count > 1 {
        unsafe { ptr::copy_nonoverlapping(path.as_ptr().add(1), output.add(1), count - 1) };
    }
}

unsafe fn full_path(
    name: *const u16,
    capacity: usize,
    output: *mut u16,
    file_part: *mut *mut u16,
) -> Result<u32, u32> {
    if !file_part.is_null() {
        unsafe { file_part.write_unaligned(ptr::null_mut()) };
    }
    if name.is_null() {
        return Err(INVALID_NAME);
    }
    if capacity != 0 && (output.is_null() || capacity > isize::MAX as usize / 2) {
        return Err(INVALID_PARAMETER);
    }
    let input = unsafe { crate::process::units(name, PATH_LIMIT - 1) }.ok_or(NAME_TOO_LONG)?;
    let mut raw = [0; PATH_LIMIT];
    let path = qualify(input, &mut raw)?;
    if capacity <= path.length {
        if capacity != 0 {
            unsafe {
                ptr::write_bytes(output, 0, capacity);
                copy_prefilled(&raw, path.prefilled, output, capacity);
            }
        }
        return Ok(path.length as u32 + 1);
    }

    let mut result = [0; PATH_LIMIT];
    let normalized = display::normalize(&raw[..path.length], &mut result)?;
    unsafe {
        ptr::copy_nonoverlapping(result.as_ptr(), output, normalized.length);
        ptr::write_bytes(
            output.add(normalized.length),
            0,
            capacity - normalized.length,
        );
        if !file_part.is_null() && !path.bare_device {
            if let Some(part) = normalized.file_part {
                file_part.write_unaligned(output.add(part));
            }
        }
    }
    Ok(normalized.length as u32)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFullPathNameW(
    name: *const u16,
    capacity: u32,
    output: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    match unsafe { full_path(name, capacity as usize, output, file_part) } {
        Ok(length) => length,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

/// The explicit search list replaces the application, current, system,
/// Windows and PATH directories. A path component bypasses the list.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SearchPathW(
    list: *const u16,
    file: *const u16,
    extension: *const u16,
    capacity: u32,
    output: *mut u16,
    part: *mut *mut u16,
) -> u32 {
    let fail = |code| {
        unsafe { SetLastError(code) };
        0
    };
    let Some(file) = (unsafe { crate::process::units(file, PATH_LIMIT - 1) }) else {
        return fail(if file.is_null() { INVALID_PARAMETER } else { NAME_TOO_LONG });
    };
    if file.is_empty() || (capacity != 0 && output.is_null()) {
        return fail(INVALID_PARAMETER);
    }
    let leaf = file.rsplit(|&c| separator(c) || c == 58).next().unwrap_or_default();
    let suffix = if extension.is_null() || leaf.contains(&46) {
        &[][..]
    } else if let Some(ext) = unsafe { crate::process::units(extension, PATH_LIMIT - 1) } {
        ext
    } else {
        return fail(NAME_TOO_LONG);
    };
    let mut candidate = [0; PATH_LIMIT];
    let mut search = |dir: &[u16]| {
        let slash = dir.last().is_some_and(|&c| !separator(c) && c != 58);
        let length = dir.len() + usize::from(slash) + file.len() + suffix.len();
        if length >= PATH_LIMIT {
            return None;
        }
        candidate[..dir.len()].copy_from_slice(dir);
        let mut start = dir.len();
        if slash {
            candidate[start] = 92;
            start += 1;
        }
        candidate[start..start + file.len()].copy_from_slice(file);
        candidate[start + file.len()..length].copy_from_slice(suffix);
        candidate[length] = 0;
        unsafe {
            let attributes = crate::GetFileAttributesW(candidate.as_ptr());
            if attributes == u32::MAX || attributes & 16 != 0 {
                return None;
            }
            Some(GetFullPathNameW(candidate.as_ptr(), capacity, output, part))
        }
    };
    if leaf.len() != file.len() {
        return search(&[]).unwrap_or_else(|| fail(2));
    }
    let mut env = [0; 4096];
    let dirs = if !list.is_null() {
        let Some(dirs) = (unsafe { crate::process::units(list, 32766) }) else {
            return fail(NAME_TOO_LONG);
        };
        dirs
    } else {
        let mut path = [0; PATH_LIMIT];
        let n = unsafe { crate::GetModuleFileNameW(0, path.as_mut_ptr(), PATH_LIMIT as u32) } as usize;
        if n < PATH_LIMIT && let Some(i) = path[..n].iter().rposition(|&c| separator(c))
            && let Some(result) = search(&path[..=i]) {
            return result;
        }
        if let Some(result) = search(&[]) {
            return result;
        }
        let n = unsafe { crate::GetSystemDirectoryW(path.as_mut_ptr(), PATH_LIMIT as u32) } as usize;
        if n > 0 && n < PATH_LIMIT && let Some(result) = search(&path[..n]) {
            return result;
        }
        if let Some(result) = search(crate::directories::windows_directory()) {
            return result;
        }
        let name = deados_abi::ascii_wide::<5>("PATH\0");
        let n = unsafe {
            crate::GetEnvironmentVariableW(name.as_ptr(), env.as_mut_ptr(), env.len() as u32)
        } as usize;
        if n >= env.len() {
            return fail(NAME_TOO_LONG);
        }
        &env[..n]
    };
    dirs.split(|&c| c == 59).filter(|dir| !dir.is_empty()).find_map(search)
        .unwrap_or_else(|| fail(2))
}
