//! Folding for the installed character tables. Lengths count UTF-16 units.
use super::codepage::fail;
use alloc::vec::Vec;
use deados_nls::codepage::{compose, decomposition};

fn digit(unit: u16) -> Option<u16> {
    match unit {
        0xb9 => Some(49),
        0xb2 | 0xb3 => Some(unit - 0xb0 + 48),
        0x2070 => Some(48),
        0x2074..=0x2079 => Some(unit - 0x2070 + 48),
        0x2080..=0x2089 => Some(unit - 0x2080 + 48),
        0x2460..=0x2468 => Some(unit - 0x2460 + 49),
        0x24ea => Some(48),
        _ => None,
    }
}
fn number(unit: u16) -> u16 {
    const START: &[u16] = &[
        0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xde6,
        0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
        0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0,
        0xff10,
    ];
    let i = START.partition_point(|&c| c <= unit);
    if i != 0 && unit - START[i - 1] < 10 {
        return unit - START[i - 1] + 48;
    }
    digit(unit).unwrap_or(unit)
}
fn split(c: u16, output: &mut Vec<u16>) {
    if let Some((base, mark)) = decomposition(c) {
        split(base, output);
        output.push(mark);
    } else {
        output.push(c)
    }
}
fn fold(mut c: u16, flags: u32, out: &mut Vec<u16>) {
    let expand = flags & 0x2000 != 0;
    let compatibility = flags & 16 != 0;
    if expand || compatibility {
        let text: &[u8] = match c {
            0xc6 if expand => b"AE",
            0xe6 if expand => b"ae",
            0xdf if expand => b"ss",
            0x152 if expand => b"OE",
            0x153 if expand => b"oe",
            0x132 => b"IJ",
            0x133 => b"ij",
            0xfb00 => b"ff",
            0xfb01 => b"fi",
            0xfb02 => b"fl",
            0xfb03 => b"ffi",
            0xfb04 => b"ffl",
            0xfb05 | 0xfb06 => b"st",
            _ => b"",
        };
        if !text.is_empty() {
            out.extend(text.iter().copied().map(u16::from));
            return;
        }
    }
    if compatibility {
        c = match c {
            0xff01..=0xff5e => c - 0xfee0,
            0xa0 | 0x3000 => 32,
            _ => digit(c).unwrap_or(c),
        };
    }
    if flags & 128 != 0 {
        c = number(c)
    }
    if flags & 64 != 0 {
        split(c, out)
    } else if flags & 0x30 != 0
        && let Some(base) = out.last_mut()
        && let Some(joined) = compose(*base, c)
    {
        *base = joined
    } else {
        out.push(c)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FoldStringW(
    flags: u32,
    source: *const u16,
    n: i32,
    out: *mut u16,
    count: i32,
) -> i32 {
    if source.is_null()
        || n == 0
        || count < 0
        || count > 0 && out.is_null()
        || source == out.cast_const()
    {
        return fail(87);
    }
    if flags == 0 || flags & !0x20f0 != 0 || (flags & 0x2060).count_ones() > 1 {
        return fail(1004);
    }
    let len = if n < 0 {
        let Some(s) = (unsafe { crate::process::units(source, 32768) }) else {
            return fail(87);
        };
        s.len() + 1
    } else {
        n as usize
    };
    if len > isize::MAX as usize / 2 {
        return fail(87);
    }
    let mut buffer = Vec::new();
    for &c in unsafe { core::slice::from_raw_parts(source, len) } {
        if buffer.try_reserve(8).is_err() {
            return fail(8);
        }
        fold(c, flags, &mut buffer);
    }
    let Ok(need) = i32::try_from(buffer.len()) else {
        return fail(122);
    };
    if count != 0 {
        if count < need {
            return fail(122);
        }
        unsafe { core::ptr::copy_nonoverlapping(buffer.as_ptr(), out, buffer.len()) }
    }
    need
}

// Restricted to ASCII and the installed Latin canonical pairs. Other
// scripts and arbitrary combining sequences require normalization tables.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NormalizeString(
    form: i32,
    source: *const u16,
    n: i32,
    out: *mut u16,
    count: i32,
) -> i32 {
    if source.is_null()
        || n < -1
        || count < 0
        || (count != 0 && out.is_null())
        || source == out.cast_const()
        || !matches!(form, 1 | 2 | 5 | 6)
    {
        return fail(87);
    }
    let length = if n == -1 {
        let Some(s) = (unsafe { crate::process::units(source, 32767) }) else {
            return fail(87);
        };
        s.len() + 1
    } else {
        n as usize
    };
    if length > isize::MAX as usize / 2 {
        return fail(87);
    }
    let units = unsafe { core::slice::from_raw_parts(source, length) };
    let mut buffer = Vec::new();
    if buffer.try_reserve(length.saturating_mul(2)).is_err() {
        return fail(8);
    }
    for (i, &c) in units.iter().enumerate() {
        if c < 128 {
            buffer.push(c);
            continue;
        }
        if form > 2 {
            return fail(50);
        }
        if (0xc0..=0xff).contains(&c) {
            if form == 2 {
                split(c, &mut buffer)
            } else {
                buffer.push(c)
            }
        } else if matches!(c, 0x300..=0x303 | 0x308 | 0x30a | 0x327) && i > 0 && units[i - 1] < 128
        {
            if form == 1 {
                let Some(joined) = compose(units[i - 1], c) else {
                    return fail(50);
                };
                *buffer.last_mut().unwrap() = joined
            } else {
                buffer.push(c)
            }
        } else {
            return fail(50);
        }
    }
    let Ok(need) = i32::try_from(buffer.len()) else {
        return fail(122);
    };
    if count != 0 {
        if count < need {
            unsafe { crate::SetLastError(122) };
            return -need;
        }
        unsafe { core::ptr::copy_nonoverlapping(buffer.as_ptr(), out, buffer.len()) }
    }
    need
}
