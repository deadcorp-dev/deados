//! This desktop has no registered MSIX packages. Validate the package
//! identity before returning an empty family or ERROR_NOT_FOUND.
use crate::process::units;
fn part(s: &[u16], min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len())
        && s.iter()
            .all(|&v| v < 128 && ((v as u8).is_ascii_alphanumeric() || matches!(v, 45 | 46)))
}
fn publisher(s: &[u16]) -> bool {
    s.len() == 13
        && s.iter().all(|&v| {
            v < 128 && b"0123456789abcdefghjkmnpqrstvwxyz".contains(&(v as u8).to_ascii_lowercase())
        })
}
fn version(s: &[u16]) -> bool {
    let mut groups = 0;
    for g in s.split(|v| *v == 46) {
        if g.is_empty() || g.len() > 5 {
            return false;
        }
        let mut n = 0u32;
        for &v in g {
            if !(48..=57).contains(&v) {
                return false;
            }
            n = n * 10 + u32::from(v - 48);
        }
        if n > 65535 {
            return false;
        }
        groups += 1;
    }
    groups == 4
}
fn full(s: &[u16]) -> bool {
    let mut fields = s.split(|v| *v == 95);
    let (Some(name), Some(v), Some(arch), Some(resource), Some(id), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return false;
    };
    part(name, 3, 50)
        && version(v)
        && ["x86", "x64", "arm", "arm64", "neutral", "x86a64"]
            .iter()
            .any(|a| a.encode_utf16().eq(arch.iter().copied()))
        && (part(resource, 0, 30) || resource == [126])
        && publisher(id)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPackagePathByFullName(
    name: *const u16,
    len: *mut u32,
    path: *mut u16,
) -> i32 {
    if len.is_null()
        || path.is_null() && unsafe { len.read() } != 0
        || !unsafe { units(name, 127) }.is_some_and(full)
    {
        return 87;
    }
    1168
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPackagesByPackageFamily(
    family: *const u16,
    count: *mut u32,
    names: *mut *mut u16,
    len: *mut u32,
    buffer: *mut u16,
) -> i32 {
    if count.is_null()
        || len.is_null()
        || names.is_null() && unsafe { count.read() } != 0
        || buffer.is_null() && unsafe { len.read() } != 0
    {
        return 87;
    }
    let Some(s) = (unsafe { units(family, 64) }) else {
        return 87;
    };
    let Some(i) = s.iter().position(|v| *v == 95) else {
        return 87;
    };
    if !part(&s[..i], 3, 50) || !publisher(&s[i + 1..]) {
        return 87;
    }
    unsafe {
        count.write(0);
        len.write(0)
    }
    0
}

// Processes on this desktop do not have a package identity.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentPackageId(length: *mut u32, _buffer: *mut u8) -> i32 {
    if length.is_null() { 87 } else { 15700 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentPackageFullName(length: *mut u32, _name: *mut u16) -> i32 {
    if length.is_null() { 87 } else { 15700 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentPackageFamilyName(
    length: *mut u32,
    _name: *mut u16,
) -> i32 {
    if length.is_null() { 87 } else { 15700 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentApplicationUserModelId(
    length: *mut u32,
    _id: *mut u16,
) -> i32 {
    if length.is_null() { 87 } else { 15703 }
}
