//! Name, LCID and UI language conversions for the installed English profile.
use super::{
    codepage::fail,
    named::{case, named},
};
use crate::SystemTime;
use core::ffi::c_void;

const NEUTRAL: u32 = 0x08000000;
unsafe fn put(text: &[u8], out: *mut u16, cap: i32) -> i32 {
    if cap < 0 || (cap > 0 && out.is_null()) {
        return fail(87);
    }
    let need = text.len() as i32 + 1;
    if cap == 0 {
        return need;
    }
    if cap < need {
        return fail(122);
    }
    for (i, c) in text.iter().copied().chain([0]).enumerate() {
        unsafe {
            out.add(i).write(c as u16);
        }
    }
    need
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CompareStringOrdinal(
    a: *const u16,
    an: i32,
    b: *const u16,
    bn: i32,
    ignore: i32,
) -> i32 {
    if !matches!(ignore, 0 | 1) || a.is_null() || b.is_null() || an < -1 || bn < -1 {
        return fail(87);
    }
    // Stop reading each NUL-terminated argument at its first NUL. Explicit
    // counts can include NULs and unpaired surrogate code units.
    let read = |s: *const u16, n: i32, i: usize| {
        if n >= 0 && i >= n as usize {
            return None;
        }
        let c = unsafe { s.add(i).read_unaligned() };
        if n < 0 && c == 0 {
            return None;
        }
        Some(if ignore == 1 { case(c, true) } else { c })
    };
    for i in 0.. {
        let l = read(a, an, i);
        let r = read(b, bn, i);
        if l != r {
            return if l < r { 1 } else { 3 };
        }
        if l.is_none() {
            return 2;
        }
    }
    unreachable!()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserDefaultLocaleName(out: *mut u16, cap: i32) -> i32 {
    unsafe { put(b"en-US", out, cap) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetUserDefaultLangID() -> u16 {
    0x409
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetUserDefaultUILanguage() -> u16 {
    GetUserDefaultLangID()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetSystemDefaultLCID() -> u32 {
    0x409
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetThreadLocale() -> u32 {
    GetSystemDefaultLCID()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LCIDToLocaleName(
    id: u32,
    out: *mut u16,
    cap: i32,
    flags: u32,
) -> i32 {
    if flags & !NEUTRAL != 0 {
        return fail(1004);
    }
    let name: &[u8] = match id {
        9 if flags == NEUTRAL => b"en",
        0x7f => b"",
        0x400 | 0x800 | 0x409 | 9 => b"en-US",
        _ => return fail(87),
    };
    unsafe { put(name, out, cap) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LocaleNameToLCID(name: *const u16, flags: u32) -> u32 {
    if flags & !NEUTRAL != 0 {
        return fail(1004) as u32;
    }
    let Some(id) = (unsafe { named(name) }) else {
        return fail(87) as u32;
    };
    if id == 0x409 && flags == NEUTRAL && !name.is_null() && unsafe { name.add(2).read() == 0 } {
        9
    } else {
        id
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ResolveLocaleName(name: *const u16, out: *mut u16, cap: i32) -> i32 {
    let Some(id) = (unsafe { named(name) }) else {
        return fail(87);
    };
    unsafe { LCIDToLocaleName(id, out, cap, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumSystemLocalesEx(
    callback: Option<unsafe extern "system" fn(*mut u16, u32, isize) -> i32>,
    flags: u32,
    param: isize,
    reserved: *mut c_void,
) -> i32 {
    let Some(callback) = callback else {
        return fail(87);
    };
    if !reserved.is_null() {
        return fail(87);
    }
    if flags & !0x37 != 0 {
        return fail(1004);
    }
    if flags & 7 != 0 && flags & 1 == 0 {
        return 1;
    }
    for (kind, text) in [(0x21, &b""[..]), (0x11, &b"en"[..]), (0x21, &b"en-US"[..])] {
        if flags & 0x30 != 0 && kind & flags & 0x30 == 0 {
            continue;
        }
        let mut name = [0u16; 6];
        unsafe { put(text, name.as_mut_ptr(), 6) };
        if unsafe { callback(name.as_mut_ptr(), kind, param) } == 0 {
            break;
        }
    }
    1
}

unsafe fn preferred(
    thread: bool,
    flags: u32,
    count: *mut u32,
    buf: *mut u16,
    capacity: *mut u32,
) -> i32 {
    if count.is_null() || capacity.is_null() {
        return fail(87);
    }
    let filter = flags & !12;
    if flags & 12 == 12 || (!thread && filter != 0) || !matches!(filter, 0 | 0x20 | 0x30 | 0x40) {
        return fail(87);
    }
    // No thread overrides are installed. Each nonempty MULTI_SZ ends
    // with an extra NUL after the last language's own terminator.
    let (text, languages): (&[u8], u32) = match (thread, filter, flags & 4 != 0) {
        (true, 0x40, _) => (b"\0\0", 0),
        (true, _, true) => (b"0409\00009\0\0", 2),
        (true, _, false) => (b"en-US\0en\0\0", 2),
        (false, _, true) => (b"0409\0\0", 1),
        (false, _, false) => (b"en-US\0\0", 1),
    };
    let cap = unsafe { capacity.read() };
    if cap != 0 && buf.is_null() {
        return fail(87);
    }
    unsafe {
        capacity.write(text.len() as u32);
        count.write(languages);
    }
    if cap == 0 {
        return 1;
    }
    if cap < text.len() as u32 {
        return fail(122);
    }
    for (i, &c) in text.iter().enumerate() {
        unsafe { buf.add(i).write(c as u16) };
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserPreferredUILanguages(
    flags: u32,
    count: *mut u32,
    buf: *mut u16,
    cap: *mut u32,
) -> i32 {
    unsafe { preferred(false, flags, count, buf, cap) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadPreferredUILanguages(
    flags: u32,
    count: *mut u32,
    buf: *mut u16,
    cap: *mut u32,
) -> i32 {
    unsafe { preferred(true, flags, count, buf, cap) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDateFormatEx(
    name: *const u16,
    flags: u32,
    date: *const SystemTime,
    format: *const u16,
    out: *mut u16,
    cap: i32,
    calendar: *const u16,
) -> i32 {
    if !calendar.is_null() {
        return fail(87);
    }
    let Some(id) = (unsafe { named(name) }) else {
        return fail(87);
    };
    unsafe { super::GetDateFormatW(id, flags, date, format, out, cap) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTimeFormatEx(
    name: *const u16,
    flags: u32,
    time: *const SystemTime,
    format: *const u16,
    out: *mut u16,
    cap: i32,
) -> i32 {
    let Some(id) = (unsafe { named(name) }) else {
        return fail(87);
    };
    unsafe { super::GetTimeFormatW(id, flags, time, format, out, cap) }
}

// The installed profile has a US home location and world region. GEOCLASS_REGION
// and several fields below are retained for older callers.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetUserGeoID(class: u32) -> i32 {
    match class {
        16 => 244,
        14 => 39070,
        _ => -1,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetGeoInfoW(
    id: i32,
    kind: u32,
    out: *mut u16,
    count: i32,
    language: u16,
) -> i32 {
    if !matches!(language, 0 | 9 | 0x409) {
        return fail(87);
    }
    let s = match (id, kind) {
        (244, 1 | 18) => "244",
        (244, 2) => "39.450",
        (244, 3) => "-98.908",
        (244, 4 | 17) => "US",
        (244, 5) => "USA",
        (244, 6) => "en-us",
        (244 | 39070, 7) => "00000409",
        (244, 8) => "United States",
        (244, 9) => "United States of America",
        (244, 12) => "840",
        (244, 13) => "23581",
        (244, 14) => "1",
        (244, 15) => "USD",
        (244, 16) => "$",
        (39070, 2 | 3) => "0.000",
        (39070, 4 | 5) => "XX",
        (39070, 6) => "en-xx",
        (39070, 8 | 9) => "World",
        (39070, 12 | 17) => "001",
        (39070, 13 | 18) => "39070",
        (39070, 14) => "0",
        (39070, 15) => "XDR",
        (39070, 16) => "\u{a4}",
        _ => return fail(87),
    };
    if count < 0 || count > 0 && out.is_null() {
        return fail(87);
    }
    let need = s.encode_utf16().count() as i32 + 1;
    if count != 0 {
        if count < need {
            return fail(122);
        }
        for (i, c) in s.encode_utf16().chain([0]).enumerate() {
            unsafe { out.add(i).write(c) }
        }
    }
    need
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn SetThreadLocale(locale: u32) -> i32 {
    // All supported default locale selectors resolve to the one installed LCID.
    match locale {
        0x400 | 0x800 | 0x409 => 1,
        _ => fail(87),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemDefaultLangID() -> u16 {
    GetUserDefaultLangID()
}
