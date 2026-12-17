//! AMD64 C varargs. Home the unnamed integer registers into the caller's
//! shadow space, immediately before the stack arguments. For variadic calls
//! the Microsoft ABI duplicates floating arguments into these registers.
use crate::{
    stdlib::errno,
    streams::{self, File},
};
use alloc::{string::String, vec::Vec};
use core::{arch::naked_asm, fmt::Write};

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn printf(_: *const u8) -> i32 {
    naked_asm!(
        "mov [rsp+16],rdx",
        "mov [rsp+24],r8",
        "mov [rsp+32],r9",
        "lea rdx,[rsp+16]",
        "jmp {}",
        sym print
    )
}
unsafe extern "C" fn print(fmt: *const u8, args: *const u64) -> i32 {
    unsafe { vfprintf(streams::__iob_func().add(1), fmt, args) }
}
macro_rules! variadic {
    ($name:ident, $dst:ty, $ch:ty, $body:ident) => {
        #[unsafe(naked)]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(_: $dst, _: *const $ch) -> i32 {
            naked_asm!(
                "mov [rsp+24],r8",
                "mov [rsp+32],r9",
                "lea r8,[rsp+24]",
                "jmp {}",
                sym $body
            )
        }
    };
}
variadic!(fprintf, *mut File, u8, vfprintf);
variadic!(fwprintf, *mut File, u16, wide_print);
variadic!(sprintf, *mut u8, u8, unbounded);
variadic!(sscanf, *const u8, u8, scan);
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _snwprintf(_: *mut u16, _: usize, _: *const u16) -> i32 {
    naked_asm!("mov [rsp+32],r9", "lea r9,[rsp+32]", "jmp {}", sym wide_buffer)
}

struct Args(*const u64);
impl Args {
    // The C caller supplies a matching promoted argument for every conversion.
    unsafe fn take(&mut self) -> u64 {
        unsafe {
            let n = self.0.read_unaligned();
            self.0 = self.0.add(1);
            n
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Length {
    Byte,
    Short,
    Default,
    Long,
    Quad,
}
fn length(f: &[u16], i: &mut usize) -> Length {
    let text = &f[*i..];
    let (n, len) = match text {
        [104, 104, ..] => (2, Length::Byte),
        [104, ..] => (1, Length::Short),
        [108, 108, ..] | [73, 54, 52, ..] => (if text[0] == 73 { 3 } else { 2 }, Length::Quad),
        [73, 51, 50, ..] => (3, Length::Default),
        [122 | 116 | 106 | 73, ..] => (1, Length::Quad),
        [108 | 119 | 76, ..] => (1, Length::Long),
        _ => (0, Length::Default),
    };
    *i += n;
    len
}
fn number(f: &[u16], i: &mut usize) -> Option<usize> {
    let mut n = 0usize;
    let start = *i;
    while let Some(&v @ 48..=57) = f.get(*i) {
        *i += 1;
        n = n.saturating_mul(10).saturating_add((v - 48) as usize)
    }
    (start != *i).then_some(n)
}
type Result<T> = core::result::Result<T, i32>;
fn reserve<T>(v: &mut Vec<T>, n: usize) -> Result<()> {
    if n > i32::MAX as usize - v.len() {
        return Err(34);
    }
    v.try_reserve(n).map_err(|_| 12)
}
fn repeat(out: &mut Vec<u16>, unit: u16, n: usize) -> Result<()> {
    reserve(out, n)?;
    out.resize(out.len() + n, unit);
    Ok(())
}
unsafe fn text(p: *const u8, wide: bool, limit: usize) -> Result<Vec<u16>> {
    if p.is_null() {
        return Err(22);
    }
    let mut v = Vec::new();
    for i in 0..limit {
        let unit = unsafe {
            if wide {
                p.cast::<u16>().add(i).read_unaligned()
            } else {
                *p.add(i) as u16
            }
        };
        if unit == 0 {
            break;
        }
        reserve(&mut v, 1)?;
        v.push(unit);
    }
    Ok(v)
}
fn wide_arg(len: Length, spec: u8, wide: bool) -> bool {
    match len {
        Length::Short | Length::Byte => false,
        Length::Long => true,
        _ => wide != spec.is_ascii_uppercase(),
    }
}
fn floating(value: f64, spec: u8, precision: Option<usize>, alternate: bool) -> Result<String> {
    let mut s = String::new();
    let mut digits = precision.unwrap_or(6);
    if digits > 1024 {
        return Err(34);
    }
    s.try_reserve(1400).map_err(|_| 12)?;
    let general = matches!(spec, b'g' | b'G');
    let mut scientific = matches!(spec, b'e' | b'E');
    if general {
        digits = digits.max(1);
        write!(s, "{:.*e}", digits - 1, value).map_err(|_| 22)?;
        let exp = s
            .split_once('e')
            .and_then(|(_, e)| e.parse::<i32>().ok())
            .unwrap_or(0);
        scientific = exp < -4 || exp >= digits as i32;
        digits = if scientific {
            digits - 1
        } else {
            (digits as i32 - exp - 1) as usize
        };
        s.clear();
    }
    if scientific {
        write!(s, "{:.*e}", digits, value).map_err(|_| 22)?
    } else {
        write!(s, "{:.*}", digits, value).map_err(|_| 22)?
    }
    let exp = if let Some(at) = s.find('e') {
        let e = s[at + 1..].parse::<i32>().map_err(|_| 22)?;
        s.truncate(at);
        Some(e)
    } else {
        None
    };
    if general && !alternate && s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if alternate && !s.contains('.') && value.is_finite() {
        s.push('.')
    }
    if let Some(e) = exp {
        write!(s, "e{:+04}", e).map_err(|_| 22)?
    }
    if spec.is_ascii_uppercase() {
        s.make_ascii_uppercase()
    }
    Ok(s)
}
unsafe fn render(fmt: *const u8, wide: bool, mut args: Args) -> Result<Vec<u16>> {
    let f = unsafe { text(fmt, wide, usize::MAX) }?;
    let mut out = Vec::new();
    let mut i = 0;
    while i < f.len() {
        let ch = f[i];
        i += 1;
        if ch != 37 || f.get(i) == Some(&37) {
            if ch == 37 {
                i += 1
            }
            repeat(&mut out, ch, 1)?;
            continue;
        }
        let (mut left, mut zero, mut plus, mut space, mut alt) =
            (false, false, false, false, false);
        loop {
            match f.get(i) {
                Some(45) => left = true,
                Some(48) => zero = true,
                Some(43) => plus = true,
                Some(32) => space = true,
                Some(35) => alt = true,
                _ => break,
            }
            i += 1
        }
        let width = if f.get(i) == Some(&42) {
            i += 1;
            let v = unsafe { args.take() } as i32;
            left |= v < 0;
            v.unsigned_abs() as usize
        } else {
            number(&f, &mut i).unwrap_or(0)
        };
        let prec = if f.get(i) == Some(&46) {
            i += 1;
            if f.get(i) == Some(&42) {
                i += 1;
                usize::try_from(unsafe { args.take() } as i32).ok()
            } else {
                Some(number(&f, &mut i).unwrap_or(0))
            }
        } else {
            None
        };
        let len = length(&f, &mut i);
        let spec = u8::try_from(*f.get(i).ok_or(22)?).map_err(|_| 22)?;
        i += 1;
        let mut prefix = "";
        let mut field = Vec::new();
        let mut zeros = 0;
        let sign = |neg| {
            if neg {
                "-"
            } else if plus {
                "+"
            } else if space {
                " "
            } else {
                ""
            }
        };
        match spec {
            b'c' | b'C' => {
                zero = false;
                let value = unsafe { args.take() } as u16;
                repeat(
                    &mut field,
                    if wide_arg(len, spec, wide) {
                        value
                    } else {
                        value & 255
                    },
                    1,
                )?;
            }
            b's' | b'S' => {
                zero = false;
                let p = unsafe { args.take() } as *const u8;
                let limit = prec.unwrap_or(usize::MAX);
                field = if p.is_null() {
                    unsafe { text(b"(null)\0".as_ptr(), false, limit)? }
                } else {
                    unsafe { text(p, wide_arg(len, spec, wide), limit)? }
                };
            }
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' => {
                let raw = unsafe { args.take() };
                let bits = if spec == b'p' {
                    64
                } else {
                    match len {
                        Length::Byte => 8,
                        Length::Short => 16,
                        Length::Quad => 64,
                        _ => 32,
                    }
                };
                let signed = matches!(spec, b'd' | b'i');
                let mut v = raw & (u64::MAX >> (64 - bits));
                if signed {
                    let x = ((raw << (64 - bits)) as i64) >> (64 - bits);
                    prefix = sign(x < 0);
                    v = x.unsigned_abs()
                }
                let base = match spec {
                    b'o' => 8,
                    b'x' | b'X' | b'p' => 16,
                    _ => 10,
                };
                if alt && v != 0 && base == 16 {
                    prefix = if spec == b'x' { "0x" } else { "0X" }
                }
                if prec.is_some() {
                    zero = false
                }
                reserve(&mut field, 24)?;
                if v != 0 || prec != Some(0) {
                    loop {
                        let d = (v % base) as u16;
                        field.push(if d < 10 {
                            48 + d
                        } else if spec == b'x' {
                            87 + d
                        } else {
                            55 + d
                        });
                        v /= base;
                        if v == 0 {
                            break;
                        }
                    }
                    field.reverse();
                }
                zeros =
                    if spec == b'p' { 16 } else { prec.unwrap_or(0) }.saturating_sub(field.len());
                if alt && base == 8 && zeros == 0 && field.first() != Some(&48) {
                    zeros = 1
                }
            }
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' => {
                let v = f64::from_bits(unsafe { args.take() });
                prefix = sign(v.is_sign_negative());
                let s = floating(v.abs(), spec, prec, alt)?;
                reserve(&mut field, s.len())?;
                field.extend(s.encode_utf16());
            }
            _ => return Err(22),
        }
        let pad = width.saturating_sub(
            prefix
                .len()
                .saturating_add(zeros)
                .saturating_add(field.len()),
        );
        if !left && !zero {
            repeat(&mut out, 32, pad)?
        }
        reserve(&mut out, prefix.len())?;
        out.extend(prefix.encode_utf16());
        if !left && zero {
            repeat(&mut out, 48, pad)?
        }
        repeat(&mut out, 48, zeros)?;
        reserve(&mut out, field.len())?;
        out.extend_from_slice(&field);
        if left {
            repeat(&mut out, 32, pad)?
        }
    }
    Ok(out)
}

unsafe fn output(dst: *mut u8, cap: usize, fmt: *const u8, wide: bool, args: *const u64) -> i32 {
    let text = match unsafe { render(fmt, wide, Args(args)) } {
        Ok(s) => s,
        Err(e) => {
            errno(e);
            return -1;
        }
    };
    if dst.is_null() && cap != 0 {
        errno(22);
        return -1;
    }
    let n = text.len().min(cap);
    // Legacy _vsnprintf writes no terminator at the exact limit.
    unsafe {
        if wide {
            if n != 0 {
                core::ptr::copy_nonoverlapping(text.as_ptr(), dst.cast(), n)
            }
            if n < cap {
                dst.cast::<u16>().add(n).write(0)
            }
        } else {
            for (i, &v) in text[..n].iter().enumerate() {
                if v > 255 {
                    errno(42);
                    return -1;
                }
                dst.add(i).write(v as u8)
            }
            if n < cap {
                dst.add(n).write(0)
            }
        }
    }
    if text.len() > cap { -1 } else { n as i32 }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vsnprintf(
    dst: *mut u8,
    n: usize,
    fmt: *const u8,
    args: *const u64,
) -> i32 {
    unsafe { output(dst, n, fmt, false, args) }
}
unsafe extern "C" fn unbounded(dst: *mut u8, fmt: *const u8, args: *const u64) -> i32 {
    unsafe { output(dst, usize::MAX, fmt, false, args) }
}
unsafe extern "C" fn wide_buffer(
    dst: *mut u16,
    cap: usize,
    fmt: *const u16,
    args: *const u64,
) -> i32 {
    unsafe { output(dst.cast(), cap, fmt.cast(), true, args) }
}
unsafe fn stream(p: *mut File, fmt: *const u8, wide: bool, args: *const u64) -> i32 {
    let mut text = match unsafe { render(fmt, wide, Args(args)) } {
        Ok(s) => s,
        Err(e) => {
            errno(e);
            return -1;
        }
    };
    let n = text.len();
    let raw = text.as_mut_ptr().cast::<u8>();
    let bytes = if wide && unsafe { streams::binary(p) } {
        n * 2
    } else {
        // Compact the wide staging buffer in place, always behind the read cursor.
        for i in 0..n {
            let v = text[i];
            if v > 255 {
                errno(42);
                return -1;
            }
            unsafe { raw.add(i).write(v as u8) }
        }
        n
    };
    if unsafe { streams::fwrite(raw, 1, bytes, p) } == bytes {
        n as i32
    } else {
        -1
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vfprintf(p: *mut File, fmt: *const u8, args: *const u64) -> i32 {
    unsafe { stream(p, fmt, false, args) }
}
unsafe extern "C" fn wide_print(p: *mut File, fmt: *const u16, args: *const u64) -> i32 {
    unsafe { stream(p, fmt.cast(), true, args) }
}

unsafe fn store(dst: *mut u8, len: Length, v: u64) {
    unsafe {
        match len {
            Length::Byte => dst.write(v as u8),
            Length::Short => dst.cast::<u16>().write_unaligned(v as u16),
            Length::Quad => dst.cast::<u64>().write_unaligned(v),
            _ => dst.cast::<u32>().write_unaligned(v as u32),
        }
    }
}
unsafe extern "C" fn scan(input: *const u8, fmt: *const u8, args: *const u64) -> i32 {
    let mut args = Args(args);
    if input.is_null() || fmt.is_null() {
        errno(22);
        return -1;
    }
    let f = match unsafe { text(fmt, false, usize::MAX) } {
        Ok(f) => f,
        Err(e) => {
            errno(e);
            return -1;
        }
    };
    let data = unsafe { core::slice::from_raw_parts(input, crate::strlen(input.cast())) };
    let (mut i, mut pos, mut count) = (0, 0, 0);
    let space = |v: &u8| crate::strings::isspace(*v as i32) != 0;
    let skip = |p: &mut usize| {
        while data.get(*p).is_some_and(space) {
            *p += 1
        }
    };
    while i < f.len() {
        let ch = f[i] as u8;
        i += 1;
        if space(&ch) {
            skip(&mut pos);
            continue;
        }
        if ch != 37 || f.get(i) == Some(&37) {
            if pos == data.len() && count == 0 {
                return -1;
            }
            if data.get(pos) != Some(&ch) {
                break;
            }
            if ch == 37 {
                i += 1
            }
            pos += 1;
            continue;
        }
        let suppress = f.get(i) == Some(&42);
        if suppress {
            i += 1
        }
        let width = number(&f, &mut i);
        let len = length(&f, &mut i);
        let Some(&v) = f.get(i) else { break };
        let spec = v as u8;
        i += 1;
        if !matches!(spec, b'c' | b'C' | b'[' | b'n') {
            skip(&mut pos)
        }
        if pos == data.len() && spec != b'n' {
            return if count == 0 { -1 } else { count };
        }
        let take = width
            .unwrap_or(if matches!(spec, b'c' | b'C') {
                1
            } else {
                usize::MAX
            })
            .min(data.len() - pos);
        let source = &data[pos..pos + take];
        match spec {
            b'd' | b'i' | b'o' | b'u' | b'x' | b'X' | b'p' => {
                let base = match spec {
                    b'i' => 0,
                    b'o' => 8,
                    b'x' | b'X' | b'p' => 16,
                    _ => 10,
                };
                let Some((v, neg, n, _)) = crate::numeric::integer(source, base) else {
                    break;
                };
                if !suppress {
                    unsafe {
                        store(
                            args.take() as _,
                            if spec == b'p' { Length::Quad } else { len },
                            if neg { v.wrapping_neg() } else { v },
                        )
                    }
                }
                pos += n;
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => {
                let Some((v, n)) = crate::numeric::decimal(source) else {
                    break;
                };
                if !suppress {
                    unsafe {
                        let dst = args.take() as *mut u8;
                        if len == Length::Long {
                            dst.cast::<f64>().write_unaligned(v)
                        } else {
                            dst.cast::<f32>().write_unaligned(v as f32)
                        }
                    }
                }
                pos += n;
            }
            b'n' => {
                if !suppress {
                    unsafe { store(args.take() as _, len, pos as u64) }
                }
                continue;
            }
            b's' | b'S' | b'c' | b'C' | b'[' => {
                let raw = matches!(spec, b'c' | b'C');
                let n = if raw {
                    take
                } else if spec == b'[' {
                    let invert = f.get(i) == Some(&94);
                    if invert {
                        i += 1
                    }
                    let mut set = [false; 256];
                    if f.get(i) == Some(&93) {
                        set[93] = true;
                        i += 1
                    }
                    while i < f.len() && f[i] != 93 {
                        let start = f[i] as usize;
                        i += 1;
                        if f.get(i) == Some(&45) && i + 1 < f.len() && f[i + 1] != 93 {
                            let end = f[i + 1] as usize;
                            i += 2;
                            if start <= end {
                                set[start..=end].fill(true)
                            }
                        } else {
                            set[start] = true
                        }
                    }
                    if i == f.len() {
                        break;
                    }
                    i += 1;
                    source
                        .iter()
                        .take_while(|&&c| set[c as usize] != invert)
                        .count()
                } else {
                    source.iter().position(space).unwrap_or(take)
                };
                if n == 0 {
                    break;
                }
                if !suppress {
                    unsafe {
                        let dst = args.take() as *mut u8;
                        if wide_arg(len, spec, false) {
                            let dst = dst.cast::<u16>();
                            for (at, &v) in source[..n].iter().enumerate() {
                                dst.add(at).write(v as u16)
                            }
                            if !raw {
                                dst.add(n).write(0)
                            }
                        } else {
                            core::ptr::copy_nonoverlapping(source.as_ptr(), dst, n);
                            if !raw {
                                dst.add(n).write(0)
                            }
                        }
                    }
                }
                pos += n;
            }
            _ => {
                errno(22);
                break;
            }
        }
        if !suppress {
            count += 1
        }
    }
    count
}
