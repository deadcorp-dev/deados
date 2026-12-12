//! Temporary path discovery and exclusive temporary file creation.

use crate::{
    CloseHandle, GetEnvironmentVariableW, GetLastError, GetTickCount, SetLastError, files,
    full_path::{PATH_LIMIT, Qualified, copy_prefilled, qualify},
};
use core::ptr;
use deados_abi::ascii_wide;
use deados_filename::path::display;

const MAX_PATH: usize = 260;
const MAX_DIRECTORY: usize = MAX_PATH - 13;
const FILE_EXISTS: u32 = 80;
const INVALID_PARAMETER: u32 = 87;
const BUFFER_OVERFLOW: u32 = 111;
const INVALID_NAME: u32 = 123;
const ALREADY_EXISTS: u32 = 183;
const ENVVAR_NOT_FOUND: u32 = 203;
const NOT_A_DIRECTORY: u32 = 267;
const PATH_NOT_FOUND: u32 = 3;
const NOT_SUPPORTED: u32 = 50;

const TMP: [u16; 4] = ascii_wide("TMP\0");
const TEMP: [u16; 5] = ascii_wide("TEMP\0");
const USERPROFILE: [u16; 12] = ascii_wide("USERPROFILE\0");
const WINDOWS: [u16; 10] = ascii_wide("C:\\Windows");
const EXTENDED: [u16; 4] = ascii_wide("\\\\?\\");

fn temp_environment(buffer: &mut [u16]) -> Result<&[u16], u32> {
    for variable in [&TMP[..], &TEMP, &USERPROFILE] {
        unsafe { SetLastError(0) };
        let length = unsafe {
            GetEnvironmentVariableW(variable.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32)
        } as usize;
        if length == 0 {
            match unsafe { GetLastError() } {
                ENVVAR_NOT_FOUND => continue,
                0 => return Ok(&[]),
                error => return Err(error),
            }
        }
        if length >= buffer.len() {
            return Err(BUFFER_OVERFLOW);
        }
        return Ok(&buffer[..length]);
    }
    Ok(&WINDOWS)
}

fn append(buffer: &mut [u16], first: usize, units: &[u16]) -> Result<usize, u32> {
    let end = first + units.len();
    buffer
        .get_mut(first..end)
        .ok_or(BUFFER_OVERFLOW)?
        .copy_from_slice(units);
    Ok(end)
}

unsafe fn temp_path(capacity: usize, output: *mut u16) -> Result<u32, u32> {
    let mut environment = [0; PATH_LIMIT];
    let input = temp_environment(&mut environment)?;
    if input.is_empty() {
        return Ok(1);
    }
    if capacity != 0 && (output.is_null() || capacity > isize::MAX as usize / 2) {
        return Err(INVALID_PARAMETER);
    }
    if display::network_prefix(input).is_some() {
        let local = input.strip_prefix(&EXTENDED);
        if !local.is_some_and(|path| {
            path.len() >= 3 && display::drive(path[0]).is_some() && path[1..3] == [58, 92]
        }) {
            return Err(NOT_SUPPORTED);
        }
    }
    let mut raw = [0u16; PATH_LIMIT];
    let Qualified {
        mut length,
        mut prefilled,
        ..
    } = qualify(input, &mut raw)
        .map_err(|error| if error == 206 { BUFFER_OVERFLOW } else { error })?;
    if length == prefilled && raw[length - 1] != 92 {
        length = append(&mut raw, length, &[92])?;
        prefilled = length;
    }
    if capacity != 0 {
        unsafe { ptr::write_bytes(output, 0, capacity) };
    }
    if capacity <= length {
        let required = length + 1 + usize::from(raw[length - 1] != 92);
        if required > MAX_PATH + 1 {
            return Err(BUFFER_OVERFLOW);
        }
        unsafe { copy_prefilled(&raw, prefilled, output, capacity) };
        return Ok(required as u32);
    }

    let mut result = [0u16; PATH_LIMIT];
    let count = display::normalize(&raw[..length], &mut result)?.length;
    let trailing = result[count - 1] != 92;
    let actual = count + usize::from(trailing);
    if actual > MAX_PATH {
        return Err(BUFFER_OVERFLOW);
    }
    unsafe { ptr::copy_nonoverlapping(result.as_ptr(), output, count) };
    if capacity <= actual {
        return Ok(actual as u32 + 1);
    }
    if trailing {
        unsafe { output.add(count).write(92) };
    }
    Ok(actual as u32)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTempPathW(capacity: u32, output: *mut u16) -> u32 {
    let saved = unsafe { GetLastError() };
    match unsafe { temp_path(capacity as usize, output) } {
        Ok(length) => {
            unsafe { SetLastError(saved) };
            length
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

fn suffix(mut unique: u16, result: &mut [u16]) -> usize {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut reversed = [0u16; 4];
    let mut count = 0;
    loop {
        reversed[count] = u16::from(DIGITS[usize::from(unique & 15)]);
        count += 1;
        unique >>= 4;
        if unique == 0 {
            break;
        }
    }
    for (out, digit) in result.iter_mut().zip(reversed[..count].iter().rev()) {
        *out = *digit;
    }
    result[count..count + 5].copy_from_slice(&ascii_wide::<5>(".tmp\0"));
    count + 5
}

unsafe fn temp_name(
    directory: *const u16,
    prefix: *const u16,
    unique: u16,
    output: *mut u16,
) -> Result<u16, u32> {
    if directory.is_null() || output.is_null() {
        return Err(INVALID_PARAMETER);
    }
    let path = unsafe { crate::process::units(directory, MAX_DIRECTORY) }.ok_or(BUFFER_OVERFLOW)?;
    if path.is_empty() {
        return Err(PATH_NOT_FOUND);
    }
    let mut result = [0u16; MAX_PATH];
    let path_end = append(&mut result, 0, path)?;
    let mut stem = [0; 3];
    let mut stem_len = 0;
    if !prefix.is_null() {
        for (index, out) in stem.iter_mut().enumerate() {
            let unit = unsafe { prefix.add(index).read() };
            if unit == 0 {
                break;
            }
            *out = unit;
            stem_len += 1;
        }
    }
    unsafe { ptr::copy_nonoverlapping(result.as_ptr(), output, path_end + 1) };

    let mut native = [0u16; 512];
    let length =
        unsafe { files::path(result.as_ptr(), &mut native) }.map_err(|_| NOT_A_DIRECTORY)?;
    let attributes =
        files::native_path_attributes(&native[..length]).map_err(|_| NOT_A_DIRECTORY)?;
    if attributes & 0x10 == 0 {
        return Err(NOT_A_DIRECTORY);
    }
    let mut name_at = path_end;
    if result[path_end - 1] != 92 {
        result[name_at] = 92;
        name_at += 1;
    }
    let suffix_at = append(&mut result, name_at, &stem[..stem_len])?;
    if unique != 0 {
        let size = suffix(unique, &mut result[suffix_at..]);
        unsafe { ptr::copy_nonoverlapping(result.as_ptr(), output, suffix_at + size) };
        return Ok(unique);
    }

    // Capture the directory once. CREATE_NEW arbitrates collisions with
    // other processes or threads, including callers using the same clock tick.
    let mut start = length;
    if native[start - 1] != 92 {
        start = append(&mut native, start, &[92])?;
    }
    let mut unique = (unsafe { GetTickCount() } as u16).max(1);
    let invalid_stem = stem[..stem_len]
        .iter()
        .any(|&u| matches!(u, 34 | 42 | 47 | 58 | 60 | 62 | 63 | 92 | 124));
    for _ in 0..u16::MAX {
        let count = suffix_at + suffix(unique, &mut result[suffix_at..]);
        unsafe { ptr::copy_nonoverlapping(result.as_ptr(), output, count) };
        let name = &result[name_at..count];
        if invalid_stem {
            return Err(INVALID_NAME);
        }
        append(&mut native, start, name)?;
        let handle =
            unsafe { files::open(native.as_ptr(), 0x40000000, 0, ptr::null(), 1, 0x80, 0) };
        if handle != usize::MAX {
            if unsafe { CloseHandle(handle) } == 0 {
                return Err(unsafe { GetLastError() });
            }
            unsafe { SetLastError(0) };
            return Ok(unique);
        }
        let error = unsafe { GetLastError() };
        if !matches!(error, FILE_EXISTS | ALREADY_EXISTS) {
            return Err(error);
        }
        unique = unique.wrapping_add(1).max(1);
    }
    Err(FILE_EXISTS)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTempFileNameW(
    directory: *const u16,
    prefix: *const u16,
    unique: u32,
    output: *mut u16,
) -> u32 {
    match unsafe { temp_name(directory, prefix, unique as u16, output) } {
        Ok(value) => u32::from(value),
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

// All interactive processes in this profile use ordinary non-SYSTEM tokens.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTempPath2W(capacity: u32, output: *mut u16) -> u32 {
    unsafe { GetTempPathW(capacity, output) }
}
