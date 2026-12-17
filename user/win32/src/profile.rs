//! KERNEL32 standalone, file-backed private profiles.
mod ini;

use crate::{
    CloseHandle, GetCurrentDirectoryW, GetFileSizeEx, GetLastError, Handle, ReadFile, SetLastError,
    WaitForSingleObject,
    synchronization::{CreateMutexW, ReleaseMutex},
};
use alloc::{borrow::Cow, vec::Vec};
use core::{ptr, slice};
use ini::{FILE_LIMIT, Ini, buffer, decode_ansi, encode_ansi_into, trim};

const NOT_FOUND: u32 = 2;
const INVALID_DATA: u32 = 13;
const BAD_LENGTH: u32 = 24;
const INVALID_PARAMETER: u32 = 87;
const MORE_DATA: u32 = 234;
const ARGUMENT_LIMIT: usize = 32767;
const WINDOWS: [u16; 10] = deados_abi::ascii_wide("C:\\Windows");
const WIN_INI: [u16; 7] = deados_abi::ascii_wide("win.ini");
const WRITER: [u16; 28] = deados_abi::ascii_wide("Local\\DeadOS.Profile.Writer\0");

trait Unit: Copy + Default + PartialEq + 'static {
    fn decode(text: &[Self]) -> Result<Cow<'_, [u16]>, u32>;
    fn encode(text: &[u16]) -> Result<Cow<'_, [Self]>, u32>;
}

impl Unit for u16 {
    fn decode(text: &[Self]) -> Result<Cow<'_, [u16]>, u32> {
        Ok(Cow::Borrowed(text))
    }

    fn encode(text: &[u16]) -> Result<Cow<'_, [Self]>, u32> {
        Ok(Cow::Borrowed(text))
    }
}

impl Unit for u8 {
    fn decode(text: &[Self]) -> Result<Cow<'_, [u16]>, u32> {
        Ok(Cow::Owned(decode_ansi(text)?))
    }

    fn encode(text: &[u16]) -> Result<Cow<'_, [Self]>, u32> {
        let mut bytes = buffer(text.len())?;
        encode_ansi_into(text, &mut bytes);
        Ok(Cow::Owned(bytes))
    }
}

unsafe fn argument<'a, T: Unit>(
    text: *const T,
    multi: bool,
) -> Result<Option<Cow<'a, [u16]>>, u32> {
    if text.is_null() {
        return Ok(None);
    }
    let mut previous_nul = false;
    for at in 0..=ARGUMENT_LIMIT {
        let nul = unsafe { text.add(at).read() } == T::default();
        if nul && (!multi || previous_nul) {
            return T::decode(unsafe { slice::from_raw_parts(text, at) }).map(Some);
        }
        previous_nul = nul;
    }
    Err(206)
}

struct Path {
    text: [u16; 512],
    len: usize,
}

fn profile_path(input: Option<&[u16]>) -> Result<Path, u32> {
    let input = input.unwrap_or(&WIN_INI);
    if input.len() > 507 {
        return Err(206);
    }
    let mut path = Path {
        text: [0; 512],
        len: 0,
    };
    let mut current = [0; 512];
    let directory = if input.iter().any(|unit| matches!(*unit, 47 | 58 | 92)) {
        let count = unsafe { GetCurrentDirectoryW(current.len() as u32, current.as_mut_ptr()) };
        if count == 0 || count as usize >= current.len() {
            return Err(3);
        }
        &current[..count as usize]
    } else {
        &WINDOWS[..]
    };
    path.len = deados_filename::path::absolute(input, directory, &mut path.text[..508])?;
    Ok(path)
}

struct File(Handle);

impl Drop for File {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn load(path: &Path) -> Result<Ini, u32> {
    let handle =
        unsafe { crate::files::open(path.text.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0) };
    if handle == usize::MAX {
        return Err(unsafe { GetLastError() });
    }
    let file = File(handle);
    let mut size = 0;
    if unsafe { GetFileSizeEx(file.0, &mut size) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    let size = usize::try_from(size)
        .ok()
        .filter(|&value| value <= FILE_LIMIT)
        .ok_or(223u32)?;
    let mut bytes = buffer(size)?;
    bytes.resize(size, 0);
    let mut at = 0;
    while at < size {
        let mut length = 0;
        if unsafe {
            ReadFile(
                file.0,
                bytes[at..].as_mut_ptr().cast(),
                (size - at) as u32,
                &mut length,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(unsafe { GetLastError() });
        }
        if length == 0 {
            break;
        }
        at += length as usize;
    }
    Ini::decode(&bytes[..at])
}

struct Writer(Handle);

impl Writer {
    fn lock() -> Result<Self, u32> {
        let handle = unsafe { CreateMutexW(ptr::null(), 0, WRITER.as_ptr()) };
        if handle == 0 {
            return Err(unsafe { GetLastError() });
        }
        let status = unsafe { WaitForSingleObject(handle, u32::MAX) };
        if matches!(status, 0 | 0x80) {
            Ok(Self(handle))
        } else {
            let error = unsafe { GetLastError() };
            unsafe { CloseHandle(handle) };
            Err(error)
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

fn edit(
    file: Option<&[u16]>,
    operation: impl FnOnce(&mut Ini) -> Result<bool, u32>,
) -> Result<(), u32> {
    let path = profile_path(file)?;
    let _writer = Writer::lock()?;
    let (mut document, new) = match load(&path) {
        Ok(document) => (document, false),
        Err(NOT_FOUND) => (Ini::default(), true),
        Err(error) => return Err(error),
    };
    if operation(&mut document)? || new {
        let bytes = document.encode()?;
        crate::file_util::replace(&path.text[..path.len], &bytes)?;
    }
    Ok(())
}

enum Read<'a> {
    Value(&'a [u16]),
    Names(Vec<u16>),
}

fn lookup<'a>(
    document: &'a Ini,
    section: Option<&[u16]>,
    key: Option<&[u16]>,
) -> Result<Read<'a>, u32> {
    match (section, key) {
        (Some(section), Some(key)) => document
            .value(trim(section), trim(key))
            .map(Read::Value)
            .ok_or(NOT_FOUND),
        (section, _) => document
            .names(section.map(trim))?
            .map(Read::Names)
            .ok_or(NOT_FOUND),
    }
}

fn emit<T: Unit>(
    output: *mut T,
    capacity: u32,
    text: &[u16],
    list: bool,
    error: u32,
) -> Result<u32, u32> {
    if capacity != 0 && output.is_null() {
        return Err(INVALID_PARAMETER);
    }
    let encoded = T::encode(text)?;
    let list = list && !encoded.is_empty();
    let capacity = capacity as usize;
    let limit = capacity.saturating_sub(if list { 2 } else { 1 });
    let count = encoded.len().min(limit);
    let truncated = count < encoded.len();
    if capacity != 0 {
        unsafe {
            ptr::copy(encoded.as_ptr(), output, count);
            output.add(count).write(T::default());
            if list && truncated && capacity - count > 1 {
                output.add(count + 1).write(T::default());
            }
        }
    }
    unsafe {
        SetLastError(if error == 0 && truncated {
            MORE_DATA
        } else {
            error
        })
    };
    Ok(count as u32)
}

unsafe fn get_string<T: Unit>(
    section: *const T,
    key: *const T,
    default: *const T,
    output: *mut T,
    capacity: u32,
    file: *const T,
) -> Result<u32, u32> {
    let section = unsafe { argument(section, false) }?;
    let key = unsafe { argument(key, false) }?;
    let file = unsafe { argument(file, false) }?;
    let document = profile_path(file.as_deref()).and_then(|path| load(&path));
    let found = document
        .as_ref()
        .map_err(|error| *error)
        .and_then(|document| lookup(document, section.as_deref(), key.as_deref()));
    match found {
        Ok(Read::Value(value)) => emit(output, capacity, value, false, 0),
        Ok(Read::Names(names)) => emit(output, capacity, &names, true, 0),
        Err(error) => {
            let default = unsafe { argument(default, false) }?;
            let mut default = default.as_deref().unwrap_or(&[]);
            while default.last() == Some(&32) {
                default = &default[..default.len() - 1];
            }
            emit(output, capacity, default, false, error)
        }
    }
}

fn integer(text: &[u16]) -> u32 {
    let text = trim(text);
    let (negative, text) = match text {
        [45, tail @ ..] => (true, tail),
        [43, tail @ ..] => (false, tail),
        _ => (false, text),
    };
    let (base, digits) = match text {
        [48, 120, tail @ ..] => (16, tail),
        [48, 111, tail @ ..] => (8, tail),
        [48, 98, tail @ ..] => (2, tail),
        _ => (10, text),
    };
    let mut result = 0u32;
    for &digit in digits {
        let Some(digit) = hex(digit).filter(|&digit| u32::from(digit) < base) else {
            break;
        };
        result = result.wrapping_mul(base).wrapping_add(u32::from(digit));
    }
    if negative {
        result.wrapping_neg()
    } else {
        result
    }
}

unsafe fn get_int<T: Unit>(
    section: *const T,
    key: *const T,
    default: i32,
    file: *const T,
) -> Result<u32, u32> {
    let section = unsafe { argument(section, false) }?;
    let key = unsafe { argument(key, false) }?;
    let file = unsafe { argument(file, false) }?;
    let document = load(&profile_path(file.as_deref())?)?;
    let value = lookup(&document, section.as_deref(), key.as_deref())?;
    unsafe { SetLastError(0) };
    match value {
        Read::Value([]) => Ok(default as u32),
        Read::Value(value) => Ok(integer(value)),
        Read::Names(names) => Ok(integer(&names)),
    }
}

fn validate_line(text: &[u16]) -> Result<(), u32> {
    if text.iter().any(|&unit| matches!(unit, 0 | 10 | 13)) {
        Err(INVALID_PARAMETER)
    } else {
        Ok(())
    }
}

fn section_name(name: Option<&[u16]>) -> Result<&[u16], u32> {
    let name = trim(name.ok_or(NOT_FOUND)?);
    validate_line(name)?;
    if name.contains(&(b']' as u16)) {
        return Err(INVALID_PARAMETER);
    }
    Ok(name)
}

fn write_value(
    file: Option<&[u16]>,
    section: &[u16],
    key: Option<&[u16]>,
    value: Option<&[u16]>,
) -> Result<(), u32> {
    if let Some(key) = key {
        let key = trim(key);
        validate_line(key)?;
        if key.contains(&(b'=' as u16)) {
            return Err(INVALID_PARAMETER);
        }
        if let Some(value) = value {
            validate_line(value)?;
        }
        edit(file, |document| document.set_key(section, key, value))
    } else {
        edit(file, |document| document.set_section(section, None))
    }
}

unsafe fn put_string<T: Unit>(
    section: *const T,
    key: *const T,
    value: *const T,
    file: *const T,
) -> Result<(), u32> {
    let section = unsafe { argument(section, false) }?;
    let section = section_name(section.as_deref())?;
    let key = unsafe { argument(key, false) }?;
    let value = unsafe { argument(value, false) }?;
    let file = unsafe { argument(file, false) }?;
    write_value(file.as_deref(), section, key.as_deref(), value.as_deref())
}

unsafe fn put_section<T: Unit>(
    section: *const T,
    entries: *const T,
    file: *const T,
) -> Result<(), u32> {
    let section = unsafe { argument(section, false) }?;
    let section = section_name(section.as_deref())?;
    let entries = unsafe { argument(entries, true) }?;
    let file = unsafe { argument(file, false) }?;
    let body = if let Some(entries) = entries.as_deref() {
        let mut body = buffer(entries.len() * 2)?;
        for line in entries
            .split(|unit| *unit == 0)
            .filter(|line| !line.is_empty())
        {
            validate_line(line)?;
            body.extend_from_slice(line);
            body.extend_from_slice(&[13, 10]);
        }
        Some(body)
    } else {
        None
    };
    edit(file.as_deref(), |document| {
        document.set_section(section, body.as_deref())
    })
}

fn hex(unit: u16) -> Option<u8> {
    match unit {
        48..=57 => Some((unit - 48) as u8),
        65..=70 => Some((unit - 55) as u8),
        97..=102 => Some((unit - 87) as u8),
        _ => None,
    }
}

fn struct_length(size: u32) -> Result<usize, u32> {
    (size as usize)
        .checked_add(1)
        .and_then(|value| value.checked_mul(2))
        .filter(|&value| value <= ARGUMENT_LIMIT)
        .ok_or(BAD_LENGTH)
}

unsafe fn get_struct<T: Unit>(
    section: *const T,
    key: *const T,
    out: *mut u8,
    size: u32,
    file: *const T,
) -> Result<(), u32> {
    if size != 0 && out.is_null() {
        return Err(INVALID_PARAMETER);
    }
    let expected = struct_length(size)?;
    let section = unsafe { argument(section, false) }?.ok_or(NOT_FOUND)?;
    let key = unsafe { argument(key, false) }?.ok_or(NOT_FOUND)?;
    let file = unsafe { argument(file, false) }?;
    let document = load(&profile_path(file.as_deref())?)?;
    let value = document
        .value(trim(&section), trim(&key))
        .ok_or(NOT_FOUND)?;
    if value.len() != expected {
        return Err(BAD_LENGTH);
    }
    let mut decoded = buffer(size as usize + 1)?;
    for pair in value.chunks_exact(2) {
        let high = hex(pair[0]).ok_or(INVALID_DATA)?;
        let low = hex(pair[1]).ok_or(INVALID_DATA)?;
        decoded.push(high << 4 | low);
    }
    let (&stored, body) = decoded.split_last().unwrap();
    if !body.is_empty() {
        unsafe { ptr::copy_nonoverlapping(body.as_ptr(), out, body.len()) };
    }
    let checksum = body.iter().copied().fold(0u8, u8::wrapping_add);
    if checksum != stored {
        return Err(INVALID_DATA);
    }
    unsafe { SetLastError(0) };
    Ok(())
}

unsafe fn put_struct<T: Unit>(
    section: *const T,
    key: *const T,
    input: *const u8,
    size: u32,
    file: *const T,
) -> Result<(), u32> {
    let section = unsafe { argument(section, false) }?;
    let section = section_name(section.as_deref())?;
    let key = unsafe { argument(key, false) }?;
    let file = unsafe { argument(file, false) }?;
    if input.is_null() || key.is_none() {
        return write_value(file.as_deref(), section, key.as_deref(), None);
    }
    let mut value = buffer(struct_length(size)?)?;
    let bytes = unsafe { slice::from_raw_parts(input, size as usize) };
    let checksum = bytes.iter().copied().fold(0u8, u8::wrapping_add);
    let digits = b"0123456789ABCDEF";
    for byte in bytes.iter().copied().chain([checksum]) {
        value.push(u16::from(digits[usize::from(byte >> 4)]));
        value.push(u16::from(digits[usize::from(byte & 15)]));
    }
    write_value(file.as_deref(), section, key.as_deref(), Some(&value))
}

fn complete<T>(result: Result<T, u32>, fallback: T) -> T {
    match result {
        Ok(value) => value,
        Err(error) => {
            unsafe { SetLastError(error) };
            fallback
        }
    }
}

fn written(operation: impl FnOnce() -> Result<(), u32>) -> i32 {
    let last = unsafe { GetLastError() };
    match operation() {
        Ok(()) => {
            unsafe { SetLastError(last) };
            1
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

macro_rules! exports {
    ($unit:ty, $string:ident, $int:ident, $write:ident, $section:ident, $struct:ident, $write_struct:ident) => {
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $string(
            section: *const $unit,
            key: *const $unit,
            default: *const $unit,
            output: *mut $unit,
            size: u32,
            file: *const $unit,
        ) -> u32 {
            complete(
                unsafe { get_string(section, key, default, output, size, file) },
                0,
            )
        }

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $int(
            section: *const $unit,
            key: *const $unit,
            default: i32,
            file: *const $unit,
        ) -> u32 {
            complete(
                unsafe { get_int(section, key, default, file) },
                default as u32,
            )
        }

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $write(
            section: *const $unit,
            key: *const $unit,
            value: *const $unit,
            file: *const $unit,
        ) -> i32 {
            written(|| unsafe { put_string(section, key, value, file) })
        }

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $section(
            section: *const $unit,
            entries: *const $unit,
            file: *const $unit,
        ) -> i32 {
            written(|| unsafe { put_section(section, entries, file) })
        }

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $struct(
            section: *const $unit,
            key: *const $unit,
            data: *mut core::ffi::c_void,
            size: u32,
            file: *const $unit,
        ) -> i32 {
            complete(
                unsafe { get_struct(section, key, data.cast(), size, file) }.map(|()| 1),
                0,
            )
        }

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $write_struct(
            section: *const $unit,
            key: *const $unit,
            data: *const core::ffi::c_void,
            size: u32,
            file: *const $unit,
        ) -> i32 {
            written(|| unsafe { put_struct(section, key, data.cast(), size, file) })
        }
    };
}

exports!(
    u8,
    GetPrivateProfileStringA,
    GetPrivateProfileIntA,
    WritePrivateProfileStringA,
    WritePrivateProfileSectionA,
    GetPrivateProfileStructA,
    WritePrivateProfileStructA
);
exports!(
    u16,
    GetPrivateProfileStringW,
    GetPrivateProfileIntW,
    WritePrivateProfileStringW,
    WritePrivateProfileSectionW,
    GetPrivateProfileStructW,
    WritePrivateProfileStructW
);

unsafe fn get_section<T: Unit>(
    section: *const T,
    output: *mut T,
    capacity: u32,
    file: *const T,
) -> Result<u32, u32> {
    let section = unsafe { argument(section, false) }?;
    let section = section_name(section.as_deref())?;
    let file = unsafe { argument(file, false) }?;
    let found = profile_path(file.as_deref())
        .and_then(|path| load(&path))
        .and_then(|doc| doc.section_values(section));
    match found {
        Ok(Some(values)) => emit(output, capacity, &values, true, 0),
        Ok(None) => emit(output, capacity, &[], false, NOT_FOUND),
        Err(error) => emit(output, capacity, &[], false, error),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPrivateProfileSectionW(
    section: *const u16,
    output: *mut u16,
    capacity: u32,
    file: *const u16,
) -> u32 {
    complete(unsafe { get_section(section, output, capacity, file) }, 0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPrivateProfileSectionA(
    section: *const u8,
    output: *mut u8,
    capacity: u32,
    file: *const u8,
) -> u32 {
    complete(unsafe { get_section(section, output, capacity, file) }, 0)
}
