//! Standalone DER contexts and local issuer lookup. A name match alone
//! never implies that an issuer is trusted.
use super::*;
use fields::CertCompareCertificateName as same;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertCreateCertificateContext(
    encoding: u32,
    data: *const u8,
    len: u32,
) -> Context {
    access(ptr::null(), |s| {
        if encoding & 65535 != 1 || data.is_null() || len == 0 || len > 1048576 {
            return Err(87);
        }
        s.entries.try_reserve(1).map_err(|_| 8u32)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(len as usize).map_err(|_| 8u32)?;
        bytes.extend_from_slice(unsafe { slice::from_raw_parts(data, len as usize) });
        let mut entry = decode(ptr::null_mut(), bytes).ok_or(0x8009310bu32)?;
        let ctx = entry.take()?;
        s.entries.push(entry);
        Ok(ctx)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertGetIssuerCertificateFromStore(
    store: Store,
    subject: Context,
    previous: Context,
    flags: *mut u32,
) -> Context {
    access(ptr::null(), |s| {
        let (first, start) = if previous.is_null() {
            (0, 0)
        } else {
            let i = s.index(previous)?;
            let pos = s.position(store, s.entries[i].context.store);
            let old_len = s.entries.len();
            s.release(previous)?;
            (pos.ok_or(87u32)?, i + usize::from(s.entries.len() == old_len))
        };
        s.check(store)?;
        if flags.is_null() {
            return Err(87);
        }
        if unsafe { *flags } != 0 {
            return Err(50);
        }
        let subject = s.index(subject)?;
        let info = &s.entries[subject]._info;
        if unsafe { same(1, &info.issuer, &info.subject) } != 0 {
            return Err(0x80092007);
        }
        for member in first..s.sources(store) {
            let source = s.source(store, member);
            let skip = if member == first { start } else { 0 };
            let found = s.entries.iter().enumerate().skip(skip).find(|(_, e)| {
                !e.deleted && e.context.store == source && unsafe { same(1, &info.issuer, &e._info.subject) } != 0
            });
            if let Some((i, _)) = found {
                return s.entries[i].take();
            }
        }
        Err(MISSING)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptMemFree(memory: *mut c_void) {
    if !memory.is_null() {
        unsafe {
            crate::HeapFree(crate::GetProcessHeap(), 0, memory);
        }
    }
}

fn render(mut der: &[u8], kind: u32) -> Option<alloc::string::String> {
    use alloc::string::String;
    let mut names = item(&mut der, 0x30)?;
    if !der.is_empty() {
        return None;
    }
    let mut values = Vec::new();
    while !names.is_empty() {
        let mut set = item(&mut names, 0x31)?;
        let mut pair = item(&mut set, 0x30)?;
        if !set.is_empty() {
            return None;
        }
        let oid = item(&mut pair, 6)?;
        let tag = *pair.first()?;
        if !matches!(tag, 12 | 19 | 22) {
            return None;
        }
        let data = item(&mut pair, tag)?;
        if !pair.is_empty() || !data.iter().all(|v| matches!(v, 32..=126)) {
            return None;
        }
        let mut value = String::new();
        if kind & 255 == 3 {
            value.push_str(match oid {
                [85, 4, 3] => "CN=",
                [85, 4, 6] => "C=",
                [85, 4, 7] => "L=",
                [85, 4, 8] => "S=",
                [85, 4, 10] => "O=",
                [85, 4, 11] => "OU=",
                _ => return None,
            });
        }
        let text = core::str::from_utf8(data).ok()?;
        let quote = text.starts_with(' ')
            || text.ends_with(' ')
            || text.contains([',', '+', '=', '"', '\n', '<', '>', '#', ';']);
        if quote {
            value.push('"')
        }
        for ch in text.chars() {
            if ch == '"' {
                value.push('"')
            }
            value.push(ch)
        }
        if quote {
            value.push('"')
        }
        values.push(value);
    }
    if kind & 0x02000000 != 0 {
        values.reverse()
    }
    Some(values.join(", "))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertNameToStrA(
    encoding: u32,
    name: *const Blob,
    kind: u32,
    out: *mut u8,
    n: u32,
) -> u32 {
    let fail = |e| {
        unsafe { SetLastError(e) };
        0
    };
    let Some(name) = (unsafe { name.as_ref() }) else {
        return fail(87);
    };
    if name.data.is_null() || name.len > 65536 || encoding & 65535 != 1 {
        return fail(87);
    }
    if !matches!(kind & !0x02000000, 1 | 3) {
        return fail(50);
    }
    let Some(value) = render(
        unsafe { slice::from_raw_parts(name.data, name.len as usize) },
        kind,
    ) else {
        return fail(50);
    };
    let required = value.len() as u32 + 1;
    if !out.is_null() && n > 0 {
        if n < required {
            unsafe { *out = 0 };
            return fail(122);
        }
        unsafe {
            ptr::copy_nonoverlapping(value.as_ptr(), out, value.len());
            *out.add(value.len()) = 0
        }
    }
    required
}

fn base64(input: &[u16]) -> Result<Vec<u8>, u32> {
    let mut data = Vec::new();
    data.try_reserve(input.len()).map_err(|_| 8u32)?;
    let (mut value, mut bits, mut pads) = (0u32, 0, 0);
    for &unit in input {
        let b = u8::try_from(unit).map_err(|_| 13u32)?;
        let digit = match b {
            b' ' | b'\r' | b'\n' | b'\t' => continue,
            b'=' => {
                pads += 1;
                if pads > 2 {
                    return Err(13);
                }
                continue;
            }
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(13),
        };
        if pads != 0 {
            return Err(13);
        }
        value = value << 6 | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            data.push((value >> bits) as u8)
        }
    }
    if bits == 6 || pads != 0 && bits != 2 * pads {
        return Err(13);
    }
    Ok(data)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptStringToBinaryW(
    text: *const u16,
    n: u32,
    flags: u32,
    out: *mut u8,
    size: *mut u32,
    skip: *mut u32,
    format: *mut u32,
) -> i32 {
    let f = || -> Result<(), u32> {
        if text.is_null() || size.is_null() || n > 1048576 {
            return Err(87);
        }
        if flags != 1 {
            return Err(50);
        }
        let src = if n == 0 {
            unsafe { crate::process::units(text, 1048576) }.ok_or(87u32)?
        } else {
            unsafe { slice::from_raw_parts(text, n as usize) }
        };
        let bytes = base64(src)?;
        unsafe {
            let len = bytes.len() as u32;
            if !out.is_null() {
                if *size < len {
                    *size = len;
                    return Err(234);
                }
                ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
            }
            *size = len;
            if !skip.is_null() {
                *skip = 0
            }
            if !format.is_null() {
                *format = 1
            }
        }
        Ok(())
    };
    match f() {
        Ok(()) => 1,
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}
