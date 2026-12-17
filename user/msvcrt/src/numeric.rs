//! C-locale conversions and AMD64 floating point control.
use super::stdlib::errno;
use core::arch::asm;

pub(crate) fn integer(bytes: &[u8], mut base: i32) -> Option<(u64, bool, usize, bool)> {
    if base != 0 && !(2..=36).contains(&base) {
        errno(22);
        return None;
    }
    let mut i = 0;
    while bytes
        .get(i)
        .is_some_and(|&c| crate::strings::isspace(c.into()) != 0)
    {
        i += 1
    }
    let negative = bytes.get(i) == Some(&45);
    if matches!(bytes.get(i), Some(43 | 45)) {
        i += 1
    }
    if (base == 16 || base == 0)
        && bytes.get(i) == Some(&48)
        && matches!(bytes.get(i + 1), Some(b'x' | b'X'))
        && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
    {
        base = 16;
        i += 2
    }
    if base == 0 {
        base = if bytes.get(i) == Some(&48) { 8 } else { 10 }
    }
    let start = i;
    let mut value = 0u64;
    let mut overflow = false;
    while let Some(&byte) = bytes.get(i) {
        let Some(d) = (byte as char).to_digit(base as u32) else {
            break;
        };
        value = value
            .checked_mul(base as u64)
            .and_then(|v| v.checked_add(d as u64))
            .unwrap_or_else(|| {
                overflow = true;
                u64::MAX
            });
        i += 1;
    }
    (start != i).then_some((value, negative, i, overflow))
}
unsafe fn number(s: *const u8, end: *mut *mut u8, base: i32, signed: bool) -> u32 {
    if !end.is_null() {
        unsafe { *end = s.cast_mut() }
    }
    let bytes = unsafe { core::slice::from_raw_parts(s, crate::strlen(s.cast())) };
    let Some((v, neg, n, _)) = integer(bytes, base) else {
        return 0;
    };
    if !end.is_null() {
        unsafe { *end = s.add(n).cast_mut() }
    }
    let max = if signed {
        i32::MAX as u32 + u32::from(neg)
    } else {
        u32::MAX
    };
    if v > max as u64 {
        errno(34);
        return max;
    }
    if neg {
        (v as u32).wrapping_neg()
    } else {
        v as u32
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strtol(s: *const u8, end: *mut *mut u8, base: i32) -> i32 {
    unsafe { number(s, end, base, true) as i32 }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strtoul(s: *const u8, end: *mut *mut u8, base: i32) -> u32 {
    unsafe { number(s, end, base, false) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atoi(s: *const u8) -> i32 {
    unsafe { strtol(s, core::ptr::null_mut(), 10) }
}
pub(crate) fn decimal(bytes: &[u8]) -> Option<(f64, usize)> {
    let mut i = 0;
    while bytes
        .get(i)
        .is_some_and(|&c| crate::strings::isspace(c.into()) != 0)
    {
        i += 1
    }
    let start = i;
    if matches!(bytes.get(i), Some(43 | 45)) {
        i += 1
    }
    let mut digits = 0;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
        digits += 1
    }
    if bytes.get(i) == Some(&46) {
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
            digits += 1
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mark = i;
        i += 1;
        if matches!(bytes.get(i), Some(43 | 45)) {
            i += 1
        }
        let exponent = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1
        }
        if i == exponent {
            i = mark
        }
    }
    let value = core::str::from_utf8(&bytes[start..i])
        .ok()?
        .parse::<f64>()
        .ok()?;
    if value.is_infinite() {
        errno(34)
    }
    Some((value, i))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atof(s: *const u8) -> f64 {
    decimal(unsafe { core::slice::from_raw_parts(s, crate::strlen(s.cast())) }).map_or(0.0, |p| p.0)
}

// x87 operations have a balanced stack and leave the result in memory.
// FPATAN computes atan2(ST1,ST0), including signed zero and infinities.
fn angle(y: f64, x: f64) -> f64 {
    let mut out = 0.0f64;
    unsafe {
        asm!("fld qword ptr [{y}]","fld qword ptr [{x}]","fpatan","fstp qword ptr [{o}]",y=in(reg)&y,x=in(reg)&x,o=in(reg)&mut out,options(nostack))
    }
    out
}
#[unsafe(no_mangle)]
pub extern "C" fn atan(x: f64) -> f64 {
    angle(x, 1.0)
}
fn complement(x: f64) -> f64 {
    unsafe { crate::sqrt((1.0 - x) * (1.0 + x)) }
}
#[unsafe(no_mangle)]
pub extern "C" fn acos(x: f64) -> f64 {
    angle(complement(x), x)
}
#[unsafe(no_mangle)]
pub extern "C" fn asin(x: f64) -> f64 {
    angle(x, complement(x))
}
#[unsafe(no_mangle)]
pub extern "C" fn log10(x: f64) -> f64 {
    if x < 0.0 {
        errno(33)
    } else if x == 0.0 {
        errno(34)
    }
    let mut out = 0.0f64;
    unsafe {
        asm!("fldlg2","fld qword ptr [{x}]","fyl2x","fstp qword ptr [{o}]",x=in(reg)&x,o=in(reg)&mut out,options(nostack))
    }
    out
}
#[unsafe(no_mangle)]
pub extern "C" fn tan(x: f64) -> f64 {
    // FPTAN leaves its argument on the stack outside its reduction range.
    if !x.is_finite() || x.abs() >= 9223372036854775808.0 {
        errno(33);
        return f64::NAN;
    }
    let mut out = 0.0f64;
    unsafe {
        asm!("fld qword ptr [{x}]","fptan","fstp st(0)","fstp qword ptr [{o}]",x=in(reg)&x,o=in(reg)&mut out,options(nostack))
    }
    out
}
#[unsafe(no_mangle)]
pub extern "C" fn _controlfp(value: u32, mask: u32) -> u32 {
    let mut csr = 0u32;
    unsafe { asm!("stmxcsr [{}]",in(reg)&mut csr,options(nostack)) }
    // Map float.h exception masks and rounding bits to MXCSR. _controlfp
    // preserves the denormal exception mask, unlike _control87.
    let mut result = 0;
    for (i, bit) in [0x10, 0x80000, 8, 4, 2, 1, 0x100, 0x200]
        .into_iter()
        .enumerate()
    {
        let flag = 1 << (7 + i);
        if mask & bit != 0 && bit != 0x80000 {
            csr = (csr & !flag) | if value & bit != 0 { flag } else { 0 }
        }
        if csr & flag != 0 {
            result |= bit
        }
    }
    let modes = [0, 0x8040, 0x40, 0x8000];
    let old = modes.iter().position(|&v| v == csr & 0x8040).unwrap();
    let dn = (((old as u32) << 24) & !mask | value & mask) & 0x03000000;
    csr = (csr & !0x8040) | modes[(dn >> 24) as usize];
    if mask != 0 {
        unsafe { asm!("ldmxcsr [{}]",in(reg)&csr,options(nostack)) }
    }
    result | dn
}
