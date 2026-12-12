//! Code page conversion for the installed locale profile: ANSI Windows-1252,
//! OEM 437 and UTF-8.

use crate::SetLastError;
use deados_nls::codepage::{self, Count, Encoded, Page, Source, Target, WINDOWS_1252};

pub(super) const ACP: u32 = 1252;
pub(super) const OEMCP: u32 = 437;

pub(crate) fn decode_byte(byte: u8) -> u16 {
    WINDOWS_1252.decode(byte)
}

/// ANSI text for the provider's own A entry points, without best fit.
pub(crate) fn encode_scalar(value: char) -> u8 {
    u16::try_from(u32::from(value))
        .ok()
        .and_then(|unit| WINDOWS_1252.encode_exact(unit))
        .unwrap_or(b'?')
}

/// `CP_ACP` and `CP_THREAD_ACP` use the ANSI page of the single installed
/// locale and `CP_OEMCP` its OEM page. `CP_MACCP` and code pages other than
/// 1252, 437 and 65001 are not installed.
pub(super) fn page(id: u32) -> Option<Page> {
    Page::from_id(match id {
        0 | 3 => ACP,
        1 => OEMCP,
        id => id,
    })
}

pub(super) fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}

/// Caller memory read and written element by element through unaligned
/// accesses: Windows accepts unaligned and overlapping buffers and converts
/// them as a forward stream.
pub(super) struct Raw<T> {
    pub(super) address: *mut T,
    pub(super) length: usize,
}

impl<T: Copy> Source<T> for Raw<T> {
    fn len(&self) -> usize {
        self.length
    }
    fn at(&self, index: usize) -> T {
        // SAFETY: the caller supplied `length` readable elements.
        unsafe { self.address.add(index).read_unaligned() }
    }
}

impl<T: Copy> Target<T> for Raw<T> {
    fn capacity(&self) -> usize {
        self.length
    }
    fn put(&mut self, index: usize, value: T) {
        // SAFETY: the caller supplied `length` writable elements.
        unsafe { self.address.add(index).write_unaligned(value) }
    }
}

/// The source text; a negative count includes the terminating NUL.
///
/// # Safety
/// `source` must address `count` elements, or a NUL-terminated string when
/// `count` is negative.
pub(super) unsafe fn source<T: Copy + PartialEq + Default>(source: *const T, count: i32) -> Raw<T> {
    let length = match usize::try_from(count) {
        Ok(length) => length,
        Err(_) => {
            let mut length = 0;
            while unsafe { source.add(length).read_unaligned() } != T::default() {
                length += 1;
            }
            length + 1
        }
    };
    Raw {
        address: source.cast_mut(),
        length,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MultiByteToWideChar(
    page_id: u32,
    flags: u32,
    source_text: *const u8,
    bytes: i32,
    target: *mut u16,
    units: i32,
) -> i32 {
    if source_text.is_null()
        || bytes == 0
        || units < 0
        || units > 0 && (target.is_null() || target.cast_const().cast() == source_text)
    {
        return fail(87);
    }
    let Some(page) = page(page_id) else {
        return fail(87);
    };
    let input = unsafe { source(source_text, bytes) };
    let result = match units {
        0 => codepage::to_wide(page, flags, &input, &mut Count),
        units => {
            let mut output = Raw {
                address: target,
                length: units as usize,
            };
            codepage::to_wide(page, flags, &input, &mut output)
        }
    };
    match result {
        Ok(length) => length as i32,
        Err(error) => fail(error.code()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WideCharToMultiByte(
    page_id: u32,
    flags: u32,
    source_text: *const u16,
    units: i32,
    target: *mut u8,
    bytes: i32,
    default_character: *const u8,
    used_default: *mut i32,
) -> i32 {
    if source_text.is_null()
        || units == 0
        || bytes < 0
        || bytes > 0 && (target.is_null() || target.cast_const().cast() == source_text)
    {
        return fail(87);
    }
    let Some(page) = page(page_id) else {
        return fail(87);
    };
    let input = unsafe { source(source_text, units) };
    let default = match page {
        Page::Single(_) if !default_character.is_null() => {
            Some(unsafe { default_character.read() })
        }
        _ => None,
    };
    let Encoded {
        result,
        used_default: used,
    } = match bytes {
        0 => codepage::to_multibyte(page, flags, &input, &mut Count, default),
        bytes => {
            let mut output = Raw {
                address: target,
                length: bytes as usize,
            };
            codepage::to_multibyte(page, flags, &input, &mut output, default)
        }
    };
    if let Some(used) = used
        && !used_default.is_null()
    {
        unsafe { used_default.write_unaligned(i32::from(used)) };
    }
    match result {
        Ok(length) => length as i32,
        Err(error) => fail(error.code()),
    }
}
