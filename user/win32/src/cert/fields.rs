//! X.509 v3 extension records and public views. The entry owns all OID
//! strings and the DER backing each value for the context's lifetime.
use super::*;
use alloc::string::String;
use core::{ffi::CStr, fmt::Write, mem::offset_of};

#[repr(C)]
pub(super) struct Extension {
    oid: *mut u8,
    critical: i32,
    value: Blob,
}
#[repr(C)]
pub struct Usage {
    pub(super) count: u32,
    ids: *mut *mut u8,
}
const _: () = {
    assert!(size_of::<Extension>() == 4 * size_of::<usize>());
    assert!(offset_of!(Extension, value) == 2 * size_of::<usize>());
    assert!(size_of::<Usage>() == 2 * size_of::<usize>());
};
#[derive(Default)]
pub(super) struct Extensions {
    pub(super) records: Vec<Extension>,
    strings: Vec<Vec<u8>>,
}
pub(super) fn oid(input: &[u8]) -> Option<Vec<u8>> {
    if input.is_empty() || input.len() > 256 {
        return None;
    }
    let mut result = String::new();
    let mut part = 0u64;
    let mut start = true;
    for &b in input {
        if start && b == 0x80 {
            return None;
        }
        part = part.checked_mul(128)?.checked_add(u64::from(b & 127))?;
        start = b & 128 == 0;
        if start {
            if result.is_empty() {
                let first = (part / 40).min(2);
                write!(result, "{first}.{}", part - first * 40).ok()?;
            } else {
                write!(result, ".{part}").ok()?;
            }
            part = 0;
        }
    }
    if !start {
        return None;
    }
    result.push('\0');
    Some(result.into_bytes())
}
pub(super) fn decode(mut input: &[u8]) -> Option<Extensions> {
    let mut result = Extensions::default();
    if input.is_empty() {
        return Some(result);
    }
    let mut inner = item(&mut input, 0xa3)?;
    let mut seq = item(&mut inner, 0x30)?;
    if !input.is_empty() || !inner.is_empty() || seq.is_empty() {
        return None;
    }
    while !seq.is_empty() {
        if result.records.len() >= 128 {
            return None;
        }
        let mut tail = item(&mut seq, 0x30)?;
        let mut id = oid(item(&mut tail, 6)?)?;
        if result.strings.contains(&id) {
            return None;
        }
        let critical = if tail.first() == Some(&1) {
            if item(&mut tail, 1)? != [255] {
                return None;
            }
            1
        } else {
            0
        };
        let value = blob(item(&mut tail, 4)?);
        if !tail.is_empty() {
            return None;
        }
        result.records.push(Extension {
            oid: id.as_mut_ptr(),
            critical,
            value,
        });
        result.strings.push(id)
    }
    Some(result)
}
unsafe fn contents(b: &Blob) -> Option<&[u8]> {
    if b.len == 0 {
        return Some(&[]);
    }
    if b.data.is_null() || b.len > 1048576 {
        return None;
    }
    Some(unsafe { slice::from_raw_parts(b.data, b.len as usize) })
}
pub(super) unsafe fn extension<'a>(info: &'a CertInfo, id: &[u8]) -> Option<&'a [u8]> {
    if info.extensions.is_null() || info.count > 1024 {
        return None;
    }
    let list =
        unsafe { slice::from_raw_parts(info.extensions.cast::<Extension>(), info.count as usize) };
    for e in list {
        if !e.oid.is_null() && unsafe { CStr::from_ptr(e.oid.cast()) }.to_bytes() == id {
            return unsafe { contents(&e.value) };
        }
    }
    None
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertCompareCertificateName(
    encoding: u32,
    a: *const Blob,
    b: *const Blob,
) -> i32 {
    if encoding & 65535 != 1 {
        return 0;
    }
    match unsafe {
        (
            a.as_ref().and_then(|v| contents(v)),
            b.as_ref().and_then(|v| contents(v)),
        )
    } {
        (Some(a), Some(b)) => i32::from(a == b),
        _ => 0,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertVerifyTimeValidity(
    at: *const FileTime,
    info: *const CertInfo,
) -> i32 {
    let Some(info) = (unsafe { info.as_ref() }) else {
        unsafe { SetLastError(87) };
        return -1;
    };
    let mut now = FileTime { low: 0, high: 0 };
    let time = if at.is_null() {
        unsafe { crate::GetSystemTimeAsFileTime((&raw mut now).cast()) };
        &now
    } else {
        unsafe { &*at }
    };
    let ticks = |t: &FileTime| u64::from(t.high) << 32 | u64::from(t.low);
    if ticks(time) < ticks(&info.before) {
        -1
    } else if ticks(time) > ticks(&info.after) {
        1
    } else {
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertGetIntendedKeyUsage(
    encoding: u32,
    info: *const CertInfo,
    out: *mut u8,
    len: u32,
) -> i32 {
    if info.is_null() || encoding & 65535 != 1 || out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { ptr::write_bytes(out, 0, len as usize) };
    let Some(mut der) = (unsafe { extension(&*info, b"2.5.29.15") }) else {
        unsafe { SetLastError(0) };
        return 0;
    };
    let Some([unused, data @ ..]) = item(&mut der, 3) else {
        unsafe { SetLastError(0x8009310b) };
        return 0;
    };
    if *unused > 7 || data.is_empty() || !der.is_empty() {
        unsafe { SetLastError(0x8009310b) };
        return 0;
    }
    unsafe { ptr::copy_nonoverlapping(data.as_ptr(), out, data.len().min(len as usize)) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertGetEnhancedKeyUsage(
    ctx: Context,
    flags: u32,
    out: *mut Usage,
    len: *mut u32,
) -> i32 {
    access(0, |s| unsafe {
        if len.is_null() || !matches!(flags, 0 | 2 | 4) {
            return Err(87);
        }
        let info = &s.entries[s.index(ctx)?]._info;
        let mut ids = Vec::new();
        let data = extension(info, b"2.5.29.37");
        if flags != 4
            && let Some(mut der) = data
        {
            let bad = 0x8009310bu32;
            let mut list = item(&mut der, 0x30).ok_or(bad)?;
            if !der.is_empty() {
                return Err(bad);
            }
            while !list.is_empty() {
                if ids.len() >= 256 {
                    return Err(8);
                }
                ids.push(oid(item(&mut list, 6).ok_or(bad)?).ok_or(bad)?)
            }
        }
        let bytes = size_of::<Usage>()
            + ids.len() * size_of::<usize>()
            + ids.iter().map(Vec::len).sum::<usize>();
        let short = !out.is_null() && len.read() < bytes as u32;
        len.write(bytes as u32);
        if short {
            return Err(234);
        }
        if !out.is_null() {
            let array = out.add(1).cast::<*mut u8>();
            let mut text = array.add(ids.len()).cast::<u8>();
            for (i, id) in ids.iter().enumerate() {
                array.add(i).write_unaligned(text);
                ptr::copy_nonoverlapping(id.as_ptr(), text, id.len());
                text = text.add(id.len());
            }
            out.write_unaligned(Usage {
                count: ids.len() as u32,
                ids: if ids.is_empty() {
                    ptr::null_mut()
                } else {
                    array
                },
            });
        }
        SetLastError(if data.is_none() || flags == 4 {
            MISSING
        } else {
            0
        });
        Ok(1)
    })
}

fn attribute(mut input: &[u8], wanted: &[u8]) -> Option<Vec<u16>> {
    let mut name = item(&mut input, 0x30)?;
    if !input.is_empty() {
        return None;
    }
    while !name.is_empty() {
        let mut set = item(&mut name, 0x31)?;
        while !set.is_empty() {
            let mut field = item(&mut set, 0x30)?;
            let id = oid(item(&mut field, 6)?)?;
            if !wanted.is_empty() && id[..id.len() - 1] != *wanted {
                continue;
            }
            let tag = *field.first()?;
            let text = item(&mut field, tag)?;
            if !field.is_empty() {
                return None;
            }
            let value: Vec<u16> = match tag {
                12 | 19 | 22 => core::str::from_utf8(text).ok()?.encode_utf16().collect(),
                20 => text.iter().copied().map(u16::from).collect(),
                30 if text.len() % 2 == 0 => text
                    .chunks_exact(2)
                    .map(|p| u16::from_be_bytes([p[0], p[1]]))
                    .collect(),
                _ => return None,
            };
            return (!value.contains(&0)).then_some(value);
        }
    }
    None
}
unsafe fn display(
    info: &CertInfo,
    kind: u32,
    flags: u32,
    param: *const c_void,
) -> Option<Vec<u16>> {
    let issuer = flags & 1 != 0;
    let name = unsafe { contents(if issuer { &info.issuer } else { &info.subject })? };
    let mut alternatives = Vec::new();
    if let Some(mut der) =
        unsafe { extension(info, if issuer { b"2.5.29.18" } else { b"2.5.29.17" }) }
    {
        let mut list = item(&mut der, 0x30)?;
        while !list.is_empty() {
            let tag = list[0];
            let bytes = item(&mut list, tag)?;
            if matches!(tag, 0x81 | 0x82 | 0x86) && bytes.is_ascii() && !bytes.contains(&0) {
                alternatives.push((tag, bytes))
            }
        }
    }
    let email = b"1.2.840.113549.1.9.1".as_slice();
    let common = b"2.5.4.3".as_slice();
    let preferred = |ids: &[&[u8]]| ids.iter().find_map(|id| attribute(name, id));
    let alt = |tag| {
        alternatives
            .iter()
            .find(|(t, _)| *t == tag)
            .map(|(_, b)| b.iter().copied().map(u16::from).collect())
    };
    let mut value = match kind {
        1 => alt(0x81).or_else(|| attribute(name, email)),
        3 if !param.is_null() => {
            attribute(name, unsafe { CStr::from_ptr(param.cast()) }.to_bytes())
        }
        3 => preferred(&[email, common, b"2.5.4.11", b"2.5.4.10"]),
        4 | 5 => preferred(&[common, b"2.5.4.11", b"2.5.4.10", email, b""])
            .or_else(|| alt(0x81))
            .or_else(|| alt(0x82)),
        6 => alt(0x82).or_else(|| attribute(name, common)),
        7 => alt(0x86),
        _ => None,
    }?;
    if flags & 2 != 0 && kind == 6 {
        for (_, bytes) in alternatives.iter().filter(|(t, _)| *t == 0x82).skip(1) {
            value.push(0);
            value.extend(bytes.iter().copied().map(u16::from))
        }
        value.push(0)
    }
    Some(value)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertGetNameStringW(
    ctx: Context,
    kind: u32,
    flags: u32,
    param: *const c_void,
    out: *mut u16,
    len: u32,
) -> u32 {
    access(0, |s| unsafe {
        let info = &s.entries[s.index(ctx)?]._info;
        if flags & !3 != 0 || flags & 2 != 0 && kind != 6 || !matches!(kind, 1 | 3..=7) {
            return Err(50);
        }
        let text = display(info, kind, flags, param).unwrap_or_default();
        if out.is_null() || len == 0 {
            return Ok((text.len() + 1) as u32);
        }
        let copied = (len as usize - 1).min(text.len());
        ptr::copy_nonoverlapping(text.as_ptr(), out, copied);
        out.add(copied).write(0);
        Ok((copied + 1) as u32)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertFindExtension(
    oid: *const u8,
    count: u32,
    extensions: *mut Extension,
) -> *mut Extension {
    if !oid.is_null() && !extensions.is_null() {
        let id = unsafe { CStr::from_ptr(oid.cast()) };
        for index in 0..count as usize {
            let item = unsafe { extensions.add(index) };
            let name = unsafe { (*item).oid };
            if !name.is_null() && unsafe { CStr::from_ptr(name.cast()) } == id {
                return item;
            }
        }
    }
    ptr::null_mut()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertGetNameStringA(
    ctx: Context,
    kind: u32,
    flags: u32,
    param: *const c_void,
    out: *mut u8,
    len: u32,
) -> u32 {
    access(0, |s| unsafe {
        let info = &s.entries[s.index(ctx)?]._info;
        if flags & !1 != 0 || !matches!(kind, 1 | 3..=7) {
            return Err(50);
        }
        let text = display(info, kind, flags, param).unwrap_or_default();
        let mut copied = 0;
        for value in char::decode_utf16(text) {
            if !out.is_null() && len != 0 {
                if copied == len - 1 {
                    break;
                }
                let unit = crate::nls::codepage::encode_scalar(value.unwrap_or('?'));
                out.add(copied as usize).write(unit);
            }
            copied += 1;
        }
        if !out.is_null() && len != 0 {
            out.add(copied as usize).write(0);
        }
        Ok(copied + 1)
    })
}
