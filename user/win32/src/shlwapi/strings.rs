use core::{cmp::Ordering, ptr};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsCharSpaceW(unit: u16) -> i32 {
    i32::from(matches!(unit, 9..=13 | 0x20 | 0xa0 | 0x2000..=0x200b | 0x3000 | 0xfeff))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrChrW(text: *const u16, unit: u16) -> *mut u16 {
    if text.is_null() {
        return ptr::null_mut();
    }
    let mut at = text;
    loop {
        let current = unsafe { at.read() };
        if current == 0 {
            return ptr::null_mut();
        }
        if current == unit {
            return at.cast_mut();
        }
        at = unsafe { at.add(1) };
    }
}

pub(super) fn fold(unit: u16) -> u16 {
    char::from_u32(u32::from(unit))
        .and_then(|ch| ch.to_lowercase().next())
        .and_then(|ch| u16::try_from(u32::from(ch)).ok())
        .unwrap_or(unit)
}

// Simple Latin letter weights for the selected English collation profile.
// Primary differences sort before accents, and accents sort before case.
fn weight(unit: u16) -> (u16, u16) {
    let folded = fold(unit);
    let base = match char::from_u32(u32::from(folded)) {
        Some('à'..='å') => 'a',
        Some('ç') => 'c',
        Some('è'..='ë') => 'e',
        Some('ì'..='ï') => 'i',
        Some('ñ') => 'n',
        Some('ò'..='ö' | 'ø') => 'o',
        Some('ù'..='ü') => 'u',
        Some('ý' | 'ÿ') => 'y',
        _ => return (folded, 0),
    };
    (base as u16, folded)
}

unsafe fn compare(
    mut left: *const u16,
    mut right: *const u16,
    count: i32,
    ignore_case: bool,
) -> i32 {
    if left.is_null() || right.is_null() {
        return 0;
    }
    let mut accents = Ordering::Equal;
    let mut case = Ordering::Equal;
    let limit = usize::try_from(count).unwrap_or(usize::MAX);
    for _ in 0..limit {
        let (a, b) = unsafe { (left.read(), right.read()) };
        let ((a_base, a_accent), (b_base, b_accent)) = (weight(a), weight(b));
        let primary = a_base.cmp(&b_base);
        if primary != Ordering::Equal {
            return primary as i32;
        }
        accents = accents.then(a_accent.cmp(&b_accent));
        case = case.then(b.cmp(&a));
        if a == 0 {
            break;
        }
        left = unsafe { left.add(1) };
        right = unsafe { right.add(1) };
    }
    (if ignore_case {
        accents
    } else {
        accents.then(case)
    }) as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrCmpIW(left: *const u16, right: *const u16) -> i32 {
    unsafe { compare(left, right, -1, true) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrCmpNW(left: *const u16, right: *const u16, count: i32) -> i32 {
    unsafe { compare(left, right, count, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrCmpNIW(left: *const u16, right: *const u16, count: i32) -> i32 {
    unsafe { compare(left, right, count, true) }
}

unsafe fn integer(mut text: *const u16, flags: Option<u32>) -> Option<i32> {
    if text.is_null() {
        return None;
    }
    unsafe {
        if flags.is_some() {
            while matches!(text.read(), 9..=13 | 32) {
                text = text.add(1);
            }
        }
        let negative = text.read() == b'-' as u16;
        if negative || (flags.is_some() && text.read() == b'+' as u16) {
            text = text.add(1);
        }
        let hex = flags.is_some_and(|flags| flags & 1 != 0)
            && text.read() == 48
            && matches!(text.add(1).read(), 88 | 120);
        let radix = if hex { 16 } else { 10 };
        if hex {
            text = text.add(2);
        }
        let mut value = 0u32;
        let mut found = false;
        while let Some(digit) =
            char::from_u32(u32::from(text.read())).and_then(|ch| ch.to_digit(radix))
        {
            value = value.wrapping_mul(radix).wrapping_add(digit);
            text = text.add(1);
            found = true;
        }
        found.then_some(if negative && !hex {
            value.wrapping_neg()
        } else {
            value
        } as i32)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrToIntW(text: *const u16) -> i32 {
    unsafe { integer(text, None) }.unwrap_or(0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrToIntExW(text: *const u16, flags: u32, result: *mut i32) -> i32 {
    if result.is_null() {
        return 0;
    }
    let value = unsafe { integer(text, Some(flags)) };
    unsafe { result.write(value.unwrap_or(0)) };
    i32::from(value.is_some())
}

// Compare digit runs without converting to a fixed-width integer. Equal
// values with more leading zeroes sorted first on Windows build 26100.
unsafe fn digits(mut p: *const u16) -> (*const u16, usize, usize) {
    let mut zeroes = 0;
    while unsafe { p.read() } == 48 {
        zeroes += 1;
        p = unsafe { p.add(1) }
    }
    let mut n = 0;
    while (48..=57).contains(&unsafe { p.add(n).read() }) {
        n += 1
    }
    (p, n, zeroes)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrCmpLogicalW(mut a: *const u16, mut b: *const u16) -> i32 {
    if a.is_null() || b.is_null() {
        return 0;
    }
    let mut accent = Ordering::Equal;
    loop {
        let (x, y) = unsafe { (a.read(), b.read()) };
        if (48..=57).contains(&x) && (48..=57).contains(&y) {
            let (left, n, zeroes) = unsafe { digits(a) };
            let (right, m, padding) = unsafe { digits(b) };
            let order = n
                .cmp(&m)
                .then_with(|| unsafe {
                    core::slice::from_raw_parts(left, n).cmp(core::slice::from_raw_parts(right, m))
                })
                .then(padding.cmp(&zeroes));
            if order != Ordering::Equal {
                return order as i32;
            }
            a = unsafe { left.add(n) };
            b = unsafe { right.add(m) };
        } else {
            let (base, secondary) = weight(x);
            let (other, mark) = weight(y);
            if base != other {
                return base.cmp(&other) as i32;
            }
            if x == 0 {
                return accent as i32;
            }
            accent = accent.then(secondary.cmp(&mark));
            a = unsafe { a.add(1) };
            b = unsafe { b.add(1) };
        }
    }
}
