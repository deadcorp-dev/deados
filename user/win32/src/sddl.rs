//! Bounded SDDL revision 1 conversion. Parse all fields before publishing
//! one self-relative descriptor. Unsupported syntax never drops an ACE.
use crate::{LocalAlloc, SetLastError};
use core::ptr;

const BAD_ACL: u32 = 1336;
const BAD_SID: u32 = 1337;
type Result<T> = core::result::Result<T, u32>;

pub(super) const ALIASES: &[(&str, &str)] = &[
    ("WD", "S-1-1-0"),
    ("CO", "S-1-3-0"),
    ("CG", "S-1-3-1"),
    ("OW", "S-1-3-4"),
    ("NU", "S-1-5-2"),
    ("IU", "S-1-5-4"),
    ("SU", "S-1-5-6"),
    ("AN", "S-1-5-7"),
    ("AU", "S-1-5-11"),
    ("RC", "S-1-5-12"),
    ("SY", "S-1-5-18"),
    ("LS", "S-1-5-19"),
    ("NS", "S-1-5-20"),
    ("BA", "S-1-5-32-544"),
    ("BU", "S-1-5-32-545"),
    ("BG", "S-1-5-32-546"),
    ("AC", "S-1-15-2-1"),
    ("LW", "S-1-16-4096"),
    ("ME", "S-1-16-8192"),
    ("MP", "S-1-16-8448"),
    ("HI", "S-1-16-12288"),
    ("SI", "S-1-16-16384"),
];

pub(super) fn sid(value: &str, buf: &mut [u8]) -> Result<usize> {
    let text = ALIASES
        .iter()
        .find(|(k, _)| *k == value)
        .map_or(value, |(_, v)| *v);
    let mut parts = text.strip_prefix("S-1-").ok_or(BAD_SID)?.split('-');
    let a = parts.next().ok_or(BAD_SID)?;
    let auth = if let Some(hex) = a.strip_prefix("0X") {
        u64::from_str_radix(hex, 16)
    } else {
        a.parse::<u64>()
    }
    .map_err(|_| BAD_SID)?;
    if auth > 0xffff_ffff_ffff {
        return Err(BAD_SID);
    }
    let header = buf.get_mut(..8).ok_or(8u32)?;
    header[0] = 1;
    header[2..].copy_from_slice(&auth.to_be_bytes()[2..]);
    let mut count = 0;
    for v in parts {
        if count >= 15 {
            return Err(BAD_SID);
        }
        let rid = if let Some(hex) = v.strip_prefix("0X") {
            if hex.starts_with('+') {
                return Err(BAD_SID);
            }
            u32::from_str_radix(hex, 16)
        } else {
            if v.starts_with('+') {
                return Err(BAD_SID);
            }
            v.parse::<u32>()
        }
        .map_err(|_| BAD_SID)?;
        let pos = 8 + 4 * count;
        buf.get_mut(pos..pos + 4)
            .ok_or(8u32)?
            .copy_from_slice(&rid.to_le_bytes());
        count += 1;
    }
    buf[1] = count as u8;
    Ok(8 + 4 * count)
}
fn mask(text: &str, flags: bool) -> Result<u32> {
    if !flags {
        if let Some(hex) = text.strip_prefix("0X") {
            return u32::from_str_radix(hex, 16).map_err(|_| BAD_ACL);
        }
        if text.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return text.parse().map_err(|_| BAD_ACL);
        }
    }
    let mut value = 0;
    for code in text.as_bytes().chunks(2) {
        value |= if flags {
            match code {
                b"OI" => 1,
                b"CI" => 2,
                b"NP" => 4,
                b"IO" => 8,
                b"ID" => 16,
                b"SA" => 64,
                b"FA" => 128,
                _ => return Err(BAD_ACL),
            }
        } else {
            match code {
                b"GA" => 0x10000000,
                b"GX" => 0x20000000,
                b"GW" => 0x40000000,
                b"GR" => 0x80000000,
                b"RC" => 0x20000,
                b"SD" => 0x10000,
                b"WD" => 0x40000,
                b"WO" => 0x80000,
                b"FA" => 0x1f01ff,
                b"FR" => 0x120089,
                b"FW" => 0x120116,
                b"FX" => 0x1200a0,
                b"KA" => 0xf003f,
                b"KR" | b"KX" => 0x20019,
                b"KW" => 0x20006,
                b"NW" | b"CC" => 1,
                b"NR" | b"DC" => 2,
                b"NX" | b"LC" => 4,
                b"SW" => 8,
                b"RP" => 16,
                b"WP" => 32,
                b"DT" => 64,
                b"LO" => 128,
                b"CR" => 256,
                _ => return Err(BAD_ACL),
            }
        };
    }
    Ok(value)
}
fn acl(mut value: &str, buf: &mut [u8], control: &mut u16, system: bool) -> Result<usize> {
    *control |= if system { 0x10 } else { 4 };
    if value == "NO_ACCESS_CONTROL" {
        return Ok(0);
    }
    while !value.is_empty() && !value.starts_with('(') {
        let (bit, rest) = if let Some(t) = value.strip_prefix('P') {
            (0x1000, t)
        } else if let Some(t) = value.strip_prefix("AR") {
            (0x100, t)
        } else if let Some(t) = value.strip_prefix("AI") {
            (0x400, t)
        } else {
            return Err(BAD_ACL);
        };
        *control |= bit << u32::from(system);
        value = rest;
    }
    let mut pos = 8;
    let mut count = 0u16;
    while !value.is_empty() {
        let (entry, tail) = value
            .strip_prefix('(')
            .and_then(|v| v.split_once(')'))
            .ok_or(BAD_ACL)?;
        value = tail;
        let mut fields = entry.split(';');
        let kind = match fields.next() {
            Some("A") => 0,
            Some("D") => 1,
            Some("AU") => 2,
            Some("ML") => 17,
            _ => return Err(BAD_ACL),
        };
        let flags = mask(fields.next().ok_or(BAD_ACL)?, true)?;
        let rights = mask(fields.next().ok_or(BAD_ACL)?, false)?;
        if fields.next() != Some("") || fields.next() != Some("") {
            return Err(BAD_ACL);
        }
        let target = fields.next().ok_or(BAD_ACL)?;
        if fields.next().is_some() {
            return Err(BAD_ACL);
        }
        let size = 8 + sid(target, buf.get_mut(pos + 8..).ok_or(8u32)?)?;
        buf[pos] = kind;
        buf[pos + 1] = flags as u8;
        buf[pos + 2..pos + 4].copy_from_slice(&(size as u16).to_le_bytes());
        buf[pos + 4..pos + 8].copy_from_slice(&rights.to_le_bytes());
        pos += size;
        count += 1;
    }
    let header = buf.get_mut(..8).ok_or(8u32)?;
    header[0] = 2;
    header[2..4].copy_from_slice(&(pos as u16).to_le_bytes());
    header[4..6].copy_from_slice(&count.to_le_bytes());
    Ok(pos)
}
fn descriptor(mut text: &str, buf: &mut [u8]) -> Result<usize> {
    let mut sections = [None; 4];
    while !text.is_empty() {
        let key = match text.as_bytes() {
            [b'O', b':', ..] => 0,
            [b'G', b':', ..] => 1,
            [b'S', b':', ..] => 2,
            [b'D', b':', ..] => 3,
            _ => return Err(87),
        };
        text = &text[2..];
        let len = match text.find(':') {
            Some(i) => i.checked_sub(1).ok_or(87u32)?,
            None => text.len(),
        };
        let (value, tail) = text.split_at(len);
        if sections[key].replace(value).is_some() {
            return Err(87);
        }
        text = tail;
    }
    let mut control = 0x8000;
    let mut pos = 20;
    buf[0] = 1;
    // Build 26100 writes SACL, DACL, owner, group regardless of input order.
    for index in [2, 3, 0, 1] {
        let Some(value) = sections[index] else {
            continue;
        };
        let len = if index >= 2 {
            acl(value, &mut buf[pos..], &mut control, index == 2)?
        } else {
            sid(value, &mut buf[pos..])?
        };
        if len != 0 {
            let at = 4 + 4 * index;
            buf[at..at + 4].copy_from_slice(&(pos as u32).to_le_bytes());
            pos += len;
        }
    }
    buf[2..4].copy_from_slice(&control.to_le_bytes());
    Ok(pos)
}
unsafe fn convert(
    input: *const u16,
    revision: u32,
    out: *mut *mut u8,
    size: *mut u32,
) -> Result<()> {
    if input.is_null() || out.is_null() {
        return Err(87);
    }
    if revision != 1 {
        return Err(1305);
    }
    if !size.is_null() {
        unsafe { size.write(0) }
    }
    let mut chars = [0u8; 4096];
    let units = unsafe { crate::process::units(input, chars.len()) }.ok_or(8u32)?;
    for (c, &unit) in chars.iter_mut().zip(units) {
        if unit >= 128 {
            return Err(87);
        }
        *c = (unit as u8).to_ascii_uppercase();
    }
    let text = core::str::from_utf8(&chars[..units.len()]).map_err(|_| 87u32)?;
    let mut buf = [0u8; 4096];
    let len = descriptor(text, &mut buf)?;
    let p = unsafe { LocalAlloc(0, len) } as *mut u8;
    if p.is_null() {
        return Err(8);
    }
    unsafe {
        ptr::copy_nonoverlapping(buf.as_ptr(), p, len);
        out.write(p);
        if !size.is_null() {
            size.write(len as u32)
        }
    }
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
    input: *const u16,
    revision: u32,
    out: *mut *mut u8,
    size: *mut u32,
) -> i32 {
    let error = unsafe { convert(input, revision, out, size) }
        .err()
        .unwrap_or(0);
    unsafe { SetLastError(error) };
    i32::from(error == 0)
}
