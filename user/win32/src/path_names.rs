//! DOS path spellings backed by the mounted directory's alternate names.

use crate::{GetCurrentDirectoryW, SetLastError, files, find, nls::codepage};
use core::ptr;

const NATIVE_PREFIX: [u16; 4] = [92, 63, 63, 92];
const PATH_LIMIT: usize = 512;
const MAX_INPUT: usize = PATH_LIMIT - NATIVE_PREFIX.len() - 1;
const FILE_NOT_FOUND: u32 = 2;
const PATH_NOT_FOUND: u32 = 3;
const NOT_SUPPORTED: u32 = 50;
const INVALID_PARAMETER: u32 = 87;
const INVALID_NAME: u32 = 123;
const NAME_TOO_LONG: u32 = 206;
const DIRECTORY: u32 = 267;

#[derive(Clone, Copy)]
enum Form {
    Short,
    Long,
}

struct Conversion {
    length: usize,
    first_change: Option<usize>,
}

fn separator(unit: u16) -> bool {
    matches!(unit, 47 | 92)
}

fn short_dimensions(name: &[u16]) -> bool {
    let dot = name.iter().position(|&u| u == 46).unwrap_or(name.len());
    (1..=8).contains(&dot)
        && name
            .get(dot + 1..)
            .is_none_or(|ext| ext.len() <= 3 && !ext.contains(&46))
}

fn short_shape(name: &[u16]) -> bool {
    short_dimensions(name)
        && name.iter().all(|&unit| {
            u8::try_from(unit).is_ok_and(|byte| {
                byte.is_ascii_alphanumeric() || b"!#$%&'()-.@^_`{}~".contains(&byte)
            })
        })
}

fn trimmed_name(path: &[u16]) -> &[u16] {
    let last = path.iter().rposition(|&unit| !matches!(unit, 32 | 46));
    &path[..last.map_or(0, |index| index + 1)]
}

fn native_path(
    input: &[u16],
    current: &[u16],
    literal: bool,
    buffer: &mut [u16; PATH_LIMIT],
) -> Result<usize, u32> {
    buffer[..NATIVE_PREFIX.len()].copy_from_slice(&NATIVE_PREFIX);
    let dos = &mut buffer[NATIVE_PREFIX.len()..];
    let length = if input.is_empty() {
        dos.get_mut(..current.len())
            .ok_or(NAME_TOO_LONG)?
            .copy_from_slice(current);
        current.len()
    } else {
        deados_filename::path::absolute(input, current, dos)?
    };
    let adjusted = if literal {
        length
    } else {
        trimmed_name(&dos[..length]).len()
    };
    if adjusted == 0 || adjusted < length && separator(dos[adjusted - 1]) {
        return Err(FILE_NOT_FOUND);
    }
    Ok(NATIVE_PREFIX.len() + adjusted)
}

fn alternate_spelling(
    native: &[u16],
    original: &[u16],
    form: Form,
    output: &mut [u16],
) -> Result<usize, u32> {
    let split = native.iter().rposition(|&u| u == 92).ok_or(INVALID_NAME)?;
    let parent_end = if split == NATIVE_PREFIX.len() + 2 {
        split + 1
    } else {
        split
    };
    let entry = find::exact_entry(&native[..parent_end], &native[split + 1..])?;
    let alternate = name_units(&entry.alternate);
    if alternate.is_empty() {
        return append(output, original);
    }
    let replacement = match form {
        Form::Short => alternate,
        Form::Long => name_units(&entry.name),
    };
    append(output, replacement)
}

fn name_units(buffer: &[u16]) -> &[u16] {
    &buffer[..buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len())]
}

fn append(output: &mut [u16], value: &[u16]) -> Result<usize, u32> {
    output
        .get_mut(..value.len())
        .ok_or(NAME_TOO_LONG)?
        .copy_from_slice(value);
    Ok(value.len())
}

fn convert(input: &[u16], output: &mut [u16; PATH_LIMIT], form: Form) -> Result<Conversion, u32> {
    if input.is_empty() {
        return Err(PATH_NOT_FOUND);
    }
    let literal = input.starts_with(&[92, 92, 63, 92]) || input.starts_with(&[92, 92, 46, 92]);
    let prefix = if literal { 4 } else { 0 };
    let path = &input[prefix..];
    let drive = path.get(1) == Some(&58);
    let rooted = path
        .get(if drive { 2 } else { 0 })
        .is_some_and(|&unit| separator(unit));
    if literal && (!drive || !rooted) {
        return Err(if drive {
            INVALID_PARAMETER
        } else {
            NOT_SUPPORTED
        });
    }
    if path.len() > 1 && separator(path[0]) && separator(path[1]) {
        return Err(NOT_SUPPORTED);
    }
    if drive && !u8::try_from(path[0]).is_ok_and(|letter| letter.is_ascii_alphabetic()) {
        return Err(INVALID_NAME);
    }
    if literal
        && (path.contains(&47)
            || path
                .split(|&u| u == 92)
                .any(|p| matches!(p, [46] | [46, 46])))
    {
        return Err(NOT_SUPPORTED);
    }

    let mut directory = [0; PATH_LIMIT];
    let length =
        unsafe { GetCurrentDirectoryW(PATH_LIMIT as u32, directory.as_mut_ptr()) } as usize;
    if !(3..PATH_LIMIT).contains(&length) {
        return Err(PATH_NOT_FOUND);
    }
    let drive_relative = drive && !rooted;
    let drive_root = [u16::from((path[0] as u8).to_ascii_uppercase()), 58, 92];
    let current = if drive_relative
        && drive_root[0] != u16::from((directory[0] as u8).to_ascii_uppercase())
    {
        &drive_root
    } else {
        &directory[..length]
    };
    let lookup = if drive_relative { &path[2..] } else { path };

    // Validate the complete path, even if none of its components need conversion.
    let mut native = [0; PATH_LIMIT];
    let full = native_path(lookup, current, literal, &mut native)?;
    let attributes = files::native_path_attributes(&native[..full])?;
    if path.last().is_some_and(|&u| separator(u)) && attributes & 0x10 == 0 {
        return Err(DIRECTORY);
    }

    let mut end = prefix + if drive { 2 } else { 0 };
    let mut written = append(output, &input[..end])?;
    let mut first_change = None;
    while end < input.len() {
        let start = end;
        if separator(input[start]) {
            written += append(&mut output[written..], &input[start..start + 1])?;
            end += 1;
            continue;
        }
        end = input[start..]
            .iter()
            .position(|&u| separator(u))
            .map_or(input.len(), |index| start + index);
        let component = &input[start..end];
        let name = if literal {
            component
        } else {
            trimmed_name(component)
        };
        let lookup_needed = !matches!(component, [46] | [46, 46])
            && match form {
                Form::Short => !short_shape(name),
                Form::Long => short_dimensions(name),
            };
        if lookup_needed {
            let lookup_start = prefix + if drive_relative { 2 } else { 0 };
            let count = native_path(&input[lookup_start..end], current, literal, &mut native)?;
            let added =
                alternate_spelling(&native[..count], component, form, &mut output[written..])?;
            if first_change.is_none() && output[written..written + added] != *component {
                first_change = Some(written);
            }
            written += added;
        } else {
            written += append(&mut output[written..], component)?;
        }
    }
    Ok(Conversion {
        length: written,
        first_change,
    })
}

fn fitting_prefix(path: &[u16], first_change: Option<usize>, capacity: usize) -> usize {
    // Windows can copy the unchanged lead-in and whole components to a
    // separate wide buffer while computing the final required size.
    let limit = capacity - 1;
    let Some(start) = first_change.filter(|&start| start <= limit) else {
        return 0;
    };
    if path.get(limit).copied().is_some_and(separator) {
        limit
    } else {
        path[start..limit]
            .iter()
            .rposition(|&unit| separator(unit))
            .map_or(start, |offset| start + offset + 1)
    }
}

fn finish(result: Result<u32, u32>) -> u32 {
    match result {
        Ok(length) => length,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

unsafe fn wide_path(
    path: *const u16,
    output: *mut u16,
    capacity: u32,
    form: Form,
) -> Result<u32, u32> {
    if path.is_null() {
        return Err(INVALID_PARAMETER);
    }
    let input = unsafe { crate::process::units(path, MAX_INPUT) }.ok_or(NAME_TOO_LONG)?;
    let mut result = [0; PATH_LIMIT];
    let Conversion {
        length,
        first_change,
    } = convert(input, &mut result, form)?;
    if output.is_null() || capacity as usize <= length {
        let a = path as usize;
        let b = output as usize;
        let overlaps = a < b.saturating_add((capacity as usize).saturating_mul(2))
            && b < a.saturating_add((input.len() + 1) * 2);
        if !output.is_null() && capacity != 0 && !overlaps {
            let prefix = fitting_prefix(&result[..length], first_change, capacity as usize);
            if prefix != 0 {
                unsafe { ptr::copy_nonoverlapping(result.as_ptr(), output, prefix) };
            }
        }
        return Ok(length as u32 + 1);
    }
    unsafe {
        ptr::copy_nonoverlapping(result.as_ptr(), output, length);
        output.add(length).write(0);
    }
    Ok(length as u32)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetShortPathNameW(
    path: *const u16,
    output: *mut u16,
    capacity: u32,
) -> u32 {
    finish(unsafe { wide_path(path, output, capacity, Form::Short) })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLongPathNameW(
    path: *const u16,
    output: *mut u16,
    capacity: u32,
) -> u32 {
    finish(unsafe { wide_path(path, output, capacity, Form::Long) })
}

unsafe fn ansi_path(
    path: *const u8,
    output: *mut u8,
    capacity: u32,
    form: Form,
) -> Result<u32, u32> {
    if path.is_null() {
        return Err(INVALID_PARAMETER);
    }
    let mut input = [0; MAX_INPUT];
    let mut length = 0;
    loop {
        let byte = unsafe { path.add(length).read() };
        if byte == 0 {
            break;
        }
        *input.get_mut(length).ok_or(NAME_TOO_LONG)? = codepage::decode_byte(byte);
        length += 1;
    }
    let mut result = [0; PATH_LIMIT];
    let converted = convert(&input[..length], &mut result, form)?;
    let bytes = char::decode_utf16(result[..converted.length].iter().copied())
        .map(|value| value.map_or(b'?', codepage::encode_scalar));
    let length = bytes.clone().count();
    if output.is_null() || capacity as usize <= length {
        return Ok(length as u32 + 1);
    }
    for (index, byte) in bytes.chain(core::iter::once(0)).enumerate() {
        unsafe { output.add(index).write(byte) };
    }
    Ok(length as u32)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetShortPathNameA(
    path: *const u8,
    output: *mut u8,
    capacity: u32,
) -> u32 {
    finish(unsafe { ansi_path(path, output, capacity, Form::Short) })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLongPathNameA(
    path: *const u8,
    output: *mut u8,
    capacity: u32,
) -> u32 {
    finish(unsafe { ansi_path(path, output, capacity, Form::Long) })
}
