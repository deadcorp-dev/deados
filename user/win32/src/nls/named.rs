//! Name-based selection and casing for the installed locale profile.
use super::{
    CompareStringW, GetLocaleInfoW, Locale,
    codepage::{OEMCP, fail},
};
use core::ffi::c_void;
use deados_bindings::CpInfo;

pub(super) unsafe fn named(name: *const u16) -> Option<u32> {
    if name.is_null() {
        return Some(0x409);
    }
    let text = unsafe { crate::process::units(name, 85) }?;
    if text.is_empty() {
        return Some(0x7f);
    }
    let matches = |tag: &[u8]| {
        text.len() == tag.len()
            && text
                .iter()
                .zip(tag)
                .all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(b))
    };
    (matches(b"en-US") || matches(b"en") || matches(b"!x-sys-default-locale")).then_some(0x409)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsValidLocaleName(name: *const u16) -> i32 {
    // Default selectors are meaningful in locale queries but are not names.
    i32::from(!name.is_null() && unsafe { name.read_unaligned() } != b'!' as u16
        && unsafe { named(name) }.is_some())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CompareStringEx(
    name: *const u16,
    flags: u32,
    left: *const u16,
    left_count: i32,
    right: *const u16,
    right_count: i32,
    version: *const c_void,
    reserved: *mut c_void,
    parameter: isize,
) -> i32 {
    if !version.is_null() || !reserved.is_null() || parameter != 0 {
        return fail(87);
    }
    let Some(locale) = (unsafe { named(name) }) else {
        return fail(87);
    };
    unsafe { CompareStringW(locale, flags, left, left_count, right, right_count) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLocaleInfoEx(
    name: *const u16,
    kind: u32,
    buffer: *mut u16,
    capacity: i32,
) -> i32 {
    let Some(locale) = (unsafe { named(name) }) else {
        return fail(87);
    };
    unsafe { GetLocaleInfoW(locale, kind, buffer, capacity) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LCMapStringEx(
    name: *const u16,
    flags: u32,
    source: *const u16,
    count: i32,
    target: *mut u16,
    capacity: i32,
    version: *const c_void,
    reserved: *mut c_void,
    parameter: isize,
) -> i32 {
    if !version.is_null() || !reserved.is_null() || parameter != 0 {
        return fail(87);
    }
    let Some(locale) = (unsafe { named(name) }) else {
        return fail(87);
    };
    unsafe { LCMapStringW(locale, flags, source, count, target, capacity) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LCMapStringW(
    locale: u32,
    flags: u32,
    source: *const u16,
    count: i32,
    target: *mut u16,
    capacity: i32,
) -> i32 {
    if Locale::resolve(locale).is_err()
        || source.is_null()
        || count == 0
        || capacity < 0
        || capacity != 0 && target.is_null()
    {
        return fail(87);
    }
    let upper = match flags & !0x01000000 {
        0x100 => false,
        0x200 => true,
        _ => return fail(1004),
    };
    let length = if count < 0 {
        let Some(s) = (unsafe { crate::process::units(source, i32::MAX as usize / 2 - 1) }) else {
            return fail(87);
        };
        s.len() as i32 + 1
    } else {
        count
    };
    if capacity == 0 {
        return length;
    }
    if capacity < length {
        return fail(122);
    }
    for i in 0..length as usize {
        unsafe {
            target
                .add(i)
                .write_unaligned(case(source.add(i).read_unaligned(), upper))
        }
    }
    length
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserDefaultLCID() -> u32 {
    0x409
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsValidLocale(locale: u32, flags: u32) -> i32 {
    i32::from(matches!(locale, 0x409 | 0x7f | 0xc00 | 0x1000) && flags <= 2)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumSystemLocalesW(
    callback: Option<unsafe extern "system" fn(*mut u16) -> i32>,
    flags: u32,
) -> i32 {
    let Some(callback) = callback else {
        return fail(87);
    };
    match flags {
        0..=2 => {
            let mut text = deados_abi::ascii_wide::<9>("00000409\0");
            unsafe {
                callback(text.as_mut_ptr());
            }
        }
        4 => {} // No alternate sorts in this profile.
        _ => return fail(1004),
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCPInfo(page: u32, info: *mut CpInfo) -> i32 {
    if info.is_null() {
        return fail(87);
    }
    let Some(cp) = super::codepage::page(page) else {
        return fail(87);
    };
    unsafe {
        info.write(CpInfo {
            max_char_size: if cp.id() == 65001 { 4 } else { 1 },
            default_char: [b'?', 0],
            lead_byte: [0; 12],
        })
    };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsValidCodePage(page: u32) -> i32 {
    i32::from(deados_nls::codepage::Page::from_id(page).is_some())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetOEMCP() -> u32 {
    OEMCP
}
fn single(mut chars: impl Iterator<Item = char>, original: u16) -> u16 {
    let Some(first) = chars.next() else {
        return original;
    };
    if chars.next().is_some() {
        return original;
    }
    u16::try_from(first as u32).unwrap_or(original)
}
pub(crate) fn case(unit: u16, upper: bool) -> u16 {
    let Some(ch) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    if upper {
        single(ch.to_uppercase(), unit)
    } else {
        single(ch.to_lowercase(), unit)
    }
}

// None of the installed single-byte code pages or UTF-8 use DBCS lead bytes.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsDBCSLeadByteEx(page: u32, byte: u8) -> i32 {
    let mut info: CpInfo = unsafe { core::mem::zeroed() };
    if unsafe { GetCPInfo(page, &mut info) } == 0 {
        return 0;
    }
    i32::from(info.lead_byte.chunks_exact(2).take_while(|r| r[0] != 0)
        .any(|r| (r[0]..=r[1]).contains(&byte)))
}
