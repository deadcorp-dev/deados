//! Decimal text formatting. Never convert the input through floating point.
use super::{codepage::fail, named::named};
use alloc::vec::Vec;
use core::{
    mem::{offset_of, size_of},
    ptr,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Number {
    digits: u32,
    leading: u32,
    grouping: u32,
    decimal: *const u16,
    thousand: *const u16,
    negative: u32,
}
#[repr(C)]
pub struct Currency {
    digits: u32,
    leading: u32,
    grouping: u32,
    decimal: *const u16,
    thousand: *const u16,
    negative: u32,
    positive: u32,
    symbol: *const u16,
}
const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<Number>() == if wide { 40 } else { 24 });
    assert!(size_of::<Currency>() == if wide { 48 } else { 32 });
    assert!(offset_of!(Currency, positive) == if wide { 36 } else { 24 });
    assert!(offset_of!(Number, negative) == offset_of!(Currency, negative));
};

struct Style<'a> {
    digits: usize,
    leading: bool,
    grouping: u32,
    decimal: &'a [u16],
    thousand: &'a [u16],
    negative: usize,
    positive: usize,
    symbol: Option<&'a [u16]>,
}
const NEG: [&[u8]; 5] = [b"(n)", b"-n", b"- n", b"n-", b"n -"];
const MONEY: [&[u8]; 4] = [b"$n", b"n$", b"$ n", b"n $"];
const DEBIT: [&[u8]; 16] = [
    b"($n)", b"-$n", b"$-n", b"$n-", b"(n$)", b"-n$", b"n-$", b"n$-", b"-n $", b"-$ n", b"n $-",
    b"$ n-", b"$ -n", b"n- $", b"($ n)", b"(n $)",
];

unsafe fn style<'a>(
    locale: u32,
    number: *const Number,
    money: Option<*const Currency>,
) -> Result<Style<'a>, u32> {
    if number.is_null() {
        return Ok(Style {
            digits: 2,
            leading: true,
            grouping: 3,
            decimal: &[46],
            thousand: &[44],
            negative: if money.is_some() { 0 } else { 1 },
            positive: 0,
            symbol: money.map(|_| {
                if locale == 0x7f {
                    &[164][..]
                } else {
                    &[36][..]
                }
            }),
        });
    }
    let n = unsafe { number.read() };
    let (positive, symbol) = if let Some(c) = money {
        let c = unsafe { &*c };
        (
            c.positive as usize,
            Some(unsafe { crate::process::units(c.symbol, 6) }.ok_or(87u32)?),
        )
    } else {
        (0, None)
    };
    let decimal = unsafe { crate::process::units(n.decimal, 4) }.ok_or(87u32)?;
    let thousand = unsafe { crate::process::units(n.thousand, 4) }.ok_or(87u32)?;
    if n.leading > 1
        || n.digits > 9
        || n.digits != 0 && decimal.is_empty()
        || decimal
            .iter()
            .chain(thousand)
            .any(|x| (48..=57).contains(x))
        || positive >= MONEY.len()
        || n.negative as usize
            >= if money.is_some() {
                DEBIT.len()
            } else {
                NEG.len()
            }
    {
        return Err(87);
    }
    Ok(Style {
        digits: n.digits as usize,
        leading: n.leading != 0,
        grouping: n.grouping,
        decimal,
        thousand,
        negative: n.negative as usize,
        positive,
        symbol,
    })
}

fn format(text: &[u16], f: Style<'_>) -> Result<Vec<u16>, u32> {
    let negative = text.first() == Some(&45);
    let text = &text[negative as usize..];
    let mut parts = text.splitn(2, |x| *x == 46);
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next().unwrap_or_default();
    if whole.iter().chain(fraction).any(|x| !(48..=57).contains(x)) {
        return Err(87);
    }
    // Reserve a leading digit for a carry into the integer part.
    let mut digits = Vec::new();
    digits
        .try_reserve_exact(whole.len() + 1 + f.digits)
        .map_err(|_| 8u32)?;
    digits.push(48);
    digits.extend_from_slice(whole);
    let point = digits.len();
    digits.extend_from_slice(&fraction[..fraction.len().min(f.digits)]);
    digits.resize(point + f.digits, 48);
    if fraction.get(f.digits).is_some_and(|x| *x >= 53) {
        for c in digits.iter_mut().rev() {
            if *c != 57 {
                *c += 1;
                break;
            }
            *c = 48;
        }
    }
    let negative = negative && digits.iter().any(|c| *c != 48);
    let pattern = match (f.symbol.is_some(), negative) {
        (false, false) => &b"n"[..],
        (false, true) => NEG[f.negative],
        (true, false) => MONEY[f.positive],
        (true, true) => DEBIT[f.negative],
    };
    let start = digits[..point]
        .iter()
        .position(|v| *v != 48)
        .unwrap_or(point - usize::from(f.leading || f.digits == 0));
    let mut out = Vec::new();
    out.try_reserve((point - start) * (1 + f.thousand.len()) + 32)
        .map_err(|_| 8u32)?;
    for &token in pattern {
        match token {
            b'n' => {
                // Read groups from right to left. A terminal zero stops
                // grouping, otherwise the final width repeats.
                let at = out.len();
                let mut divisor = 10u32.pow(f.grouping.checked_ilog10().unwrap_or(0));
                let mut left = f.grouping / divisor;
                for &c in digits[start..point].iter().rev() {
                    if left == 0 && out.len() != at && f.grouping != 0 && divisor != 0 {
                        out.extend(f.thousand.iter().rev().copied());
                        divisor = (divisor / 10).max(1);
                        left = f.grouping / divisor % 10;
                        if left == 0 {
                            divisor = 0
                        }
                    }
                    out.push(c);
                    left = left.saturating_sub(1);
                }
                out[at..].reverse();
                if f.digits != 0 {
                    out.extend_from_slice(f.decimal);
                    out.extend_from_slice(&digits[point..]);
                }
            }
            b'$' => out.extend_from_slice(f.symbol.unwrap_or_default()),
            c => out.push(u16::from(c)),
        }
    }
    out.push(0);
    Ok(out)
}

unsafe fn emit(
    locale: *const u16,
    flags: u32,
    value: *const u16,
    number: *const Number,
    money: Option<*const Currency>,
    out: *mut u16,
    count: i32,
) -> i32 {
    if count < 0 || count > 0 && out.is_null() || value.is_null() || value == out.cast_const() {
        return fail(87);
    }
    if flags != 0 && (flags != 0x80000000 || !number.is_null()) {
        return fail(1004);
    }
    let Some(locale) = (unsafe { named(locale) }) else {
        return fail(87);
    };
    let Some(text) = (unsafe { crate::process::units(value, 32768) }) else {
        return fail(87);
    };
    let v = match unsafe { style(locale, number, money) }.and_then(|f| format(text, f)) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    if count > 0 {
        if (count as usize) < v.len() {
            return fail(122);
        }
        unsafe { ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) }
    }
    v.len() as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNumberFormatEx(
    locale: *const u16,
    flags: u32,
    value: *const u16,
    format: *const Number,
    out: *mut u16,
    count: i32,
) -> i32 {
    unsafe { emit(locale, flags, value, format, None, out, count) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrencyFormatEx(
    locale: *const u16,
    flags: u32,
    value: *const u16,
    format: *const Currency,
    out: *mut u16,
    count: i32,
) -> i32 {
    unsafe {
        emit(
            locale,
            flags,
            value,
            format.cast(),
            Some(format),
            out,
            count,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNumberFormatW(
    locale: u32,
    flags: u32,
    value: *const u16,
    format: *const Number,
    out: *mut u16,
    count: i32,
) -> i32 {
    let invariant = [0u16];
    let name = match super::Locale::resolve(locale) {
        Ok(super::Locale::EnglishUs) => ptr::null(),
        Ok(super::Locale::Invariant) => invariant.as_ptr(),
        Err(e) => return fail(e),
    };
    unsafe { GetNumberFormatEx(name, flags, value, format, out, count) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrencyFormatW(
    locale: u32,
    flags: u32,
    value: *const u16,
    format: *const Currency,
    out: *mut u16,
    count: i32,
) -> i32 {
    let invariant = [0u16];
    let name = match super::Locale::resolve(locale) {
        Ok(super::Locale::EnglishUs) => ptr::null(),
        Ok(super::Locale::Invariant) => invariant.as_ptr(),
        Err(e) => return fail(e),
    };
    unsafe { GetCurrencyFormatEx(name, flags, value, format, out, count) }
}
