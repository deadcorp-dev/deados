//! Character types for the installed locales.

use super::{
    Locale,
    codepage::{Raw, decode_byte, fail, source},
};
use alloc::vec::Vec;
use deados_nls::{
    codepage::{Source, Target},
    ctype::{self, Kind},
};

/// How the source is read when it shares memory with the output.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlap {
    /// The Unicode entry points read each unit after writing the previous
    /// result.
    Stream,
    /// The ANSI entry points convert the whole string before classifying it.
    Snapshot,
}

/// Classifies `count` elements, or a NUL-terminated string including its
/// NUL when `count` is negative.
///
/// # Safety
/// `text` must address the source string and `types` one writable WORD per
/// source element.
unsafe fn classify<T: Copy + PartialEq + Default>(
    locale: Option<u32>,
    info_type: u32,
    text: *const T,
    count: i32,
    types: *mut u16,
    overlap: Overlap,
    unit: impl Fn(T) -> u16,
) -> i32 {
    if text.is_null() || count == 0 || types.is_null() || types.cast_const().cast() == text {
        return fail(87);
    }
    if locale.is_some_and(|locale| Locale::resolve(locale).is_err()) {
        return fail(87);
    }
    let Some(kind) = Kind::from_info_type(info_type) else {
        return fail(1004);
    };
    let mut input = unsafe { source(text, count) };
    let mut output = Raw {
        address: types,
        length: input.len(),
    };
    let text_end = text as usize + input.len() * size_of::<T>();
    let types_end = types as usize + input.len() * size_of::<u16>();
    let mut copy = Vec::new();
    if overlap == Overlap::Snapshot && (text as usize) < types_end && (types as usize) < text_end {
        if copy.try_reserve_exact(input.len()).is_err() {
            return fail(8);
        }
        copy.extend((0..input.len()).map(|index| input.at(index)));
        input.address = copy.as_mut_ptr();
    }
    for index in 0..input.len() {
        output.put(index, ctype::string_type(kind, unit(input.at(index))));
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeW(
    info_type: u32,
    text: *const u16,
    count: i32,
    types: *mut u16,
) -> i32 {
    unsafe {
        classify(
            None,
            info_type,
            text,
            count,
            types,
            Overlap::Stream,
            |unit| unit,
        )
    }
}

/// The locale is validated but does not change the result.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeExW(
    locale: u32,
    info_type: u32,
    text: *const u16,
    count: i32,
    types: *mut u16,
) -> i32 {
    unsafe {
        classify(
            Some(locale),
            info_type,
            text,
            count,
            types,
            Overlap::Stream,
            |unit| unit,
        )
    }
}

/// The string converts through the locale's ANSI code page and each UTF-16
/// unit of the result receives one WORD. Every installed locale uses the
/// single-byte page 1252, so each byte receives one WORD.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeA(
    locale: u32,
    info_type: u32,
    text: *const u8,
    count: i32,
    types: *mut u16,
) -> i32 {
    unsafe {
        classify(
            Some(locale),
            info_type,
            text,
            count,
            types,
            Overlap::Snapshot,
            decode_byte,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeExA(
    locale: u32,
    info_type: u32,
    text: *const u8,
    count: i32,
    types: *mut u16,
) -> i32 {
    unsafe {
        classify(
            Some(locale),
            info_type,
            text,
            count,
            types,
            Overlap::Snapshot,
            decode_byte,
        )
    }
}
