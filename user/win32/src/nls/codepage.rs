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

// Both installed legacy code pages map one byte per character. Stage a
// bounded run of UTF-16 units so ANSI callers may convert in place.
unsafe fn transcode(source: *const u8, target: *mut u8, count: u32, from: u32, to: u32) -> i32 {
    if count == 0 {
        return 1;
    }
    if source.is_null() || target.is_null() || count as usize > isize::MAX as usize {
        return fail(87);
    }
    let mut buf = [0u16; 128];
    let mut at = 0usize;
    while at < count as usize {
        let n = (count as usize - at).min(buf.len()) as i32;
        unsafe {
            if MultiByteToWideChar(from, 0, source.add(at), n, buf.as_mut_ptr(), n) != n
                || WideCharToMultiByte(
                    to,
                    0,
                    buf.as_ptr(),
                    n,
                    target.add(at),
                    n,
                    core::ptr::null(),
                    core::ptr::null_mut(),
                ) != n
            {
                return 0;
            }
        }
        at += n as usize;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OemToCharBuffA(
    source: *const u8,
    target: *mut u8,
    count: u32,
) -> i32 {
    unsafe { transcode(source, target, count, OEMCP, ACP) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OemToCharA(source: *const u8, target: *mut u8) -> i32 {
    unsafe { OemToCharBuffA(source, target, crate::lstrlenA(source) as u32 + 1) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharToOemA(source: *const u8, target: *mut u8) -> i32 {
    unsafe {
        transcode(
            source,
            target,
            crate::lstrlenA(source) as u32 + 1,
            ACP,
            OEMCP,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharToOemBuffW(
    source: *const u16,
    target: *mut u8,
    count: u32,
) -> i32 {
    if source.cast::<u8>() == target.cast_const() {
        return fail(487);
    }
    if count == 0 {
        return 1;
    }
    let Ok(n) = i32::try_from(count) else {
        return fail(87);
    };
    i32::from(
        unsafe {
            WideCharToMultiByte(
                OEMCP,
                0,
                source,
                n,
                target,
                n,
                core::ptr::null(),
                core::ptr::null_mut(),
            )
        } > 0,
    )
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharToOemBuffA(src: *const u8, dst: *mut u8, n: u32) -> i32 {
    if n != 0 && (src.is_null() || dst.is_null()) {
        return fail(87);
    }
    for i in 0..n as usize {
        let c = decode_byte(unsafe { src.add(i).read() });
        if unsafe { CharToOemBuffW(&c, dst.add(i), 1) } == 0 {
            return 0;
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumSystemCodePagesW(
    callback: Option<unsafe extern "system" fn(*mut u16) -> i32>,
    flags: u32,
) -> i32 {
    let Some(call) = callback else {
        return fail(87);
    };
    if !matches!(flags, 1 | 2) {
        return fail(1004);
    }
    for page in [b"437".as_slice(), b"1252", b"65001"] {
        let mut value = [0u16; 6];
        for (dst, b) in value.iter_mut().zip(page) {
            *dst = u16::from(*b)
        }
        if unsafe { call(value.as_mut_ptr()) } == 0 {
            break;
        }
    }
    1
}
