//! English well-known principals only. No SAM or domain controller lookup.
use crate::{SetLastError, process, sddl};

fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}

const PRINCIPALS: &[(&str, &str, &str, u32)] = &[
    ("", "Everyone", "WD", 5),
    ("NT AUTHORITY", "SYSTEM", "SY", 5),
    ("NT AUTHORITY", "LOCAL SERVICE", "LS", 5),
    ("NT AUTHORITY", "NETWORK SERVICE", "NS", 5),
    ("NT AUTHORITY", "Authenticated Users", "AU", 5),
    ("NT AUTHORITY", "INTERACTIVE", "IU", 5),
    ("NT AUTHORITY", "SERVICE", "SU", 5),
    ("NT AUTHORITY", "ANONYMOUS LOGON", "AN", 5),
    ("BUILTIN", "Administrators", "BA", 4),
    ("BUILTIN", "Users", "BU", 4),
    ("BUILTIN", "Guests", "BG", 4),
    (
        "APPLICATION PACKAGE AUTHORITY",
        "ALL APPLICATION PACKAGES",
        "AC",
        5,
    ),
];

pub(super) fn same(units: &[u16], name: &str) -> bool {
    units.len() == name.len()
        && units
            .iter()
            .zip(name.bytes())
            .all(|(&u, c)| u <= 127 && (u as u8).eq_ignore_ascii_case(&c))
}

pub(super) fn principal(
    name: &[u16],
) -> Option<&'static (&'static str, &'static str, &'static str, u32)> {
    let (prefix, leaf) = match name.iter().position(|&c| c == 92) {
        Some(i) => (Some(&name[..i]), &name[i + 1..]),
        None => (None, name),
    };
    PRINCIPALS
        .iter()
        .find(|(d, n, _, _)| same(leaf, n) && prefix.is_none_or(|p| same(p, d)))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LookupAccountNameW(
    system: *const u16,
    account: *const u16,
    sid: *mut u8,
    sid_bytes: *mut u32,
    domain: *mut u16,
    domain_len: *mut u32,
    usage: *mut u32,
) -> i32 {
    if sid_bytes.is_null() || domain_len.is_null() || usage.is_null() || account.is_null() {
        return fail(87);
    }
    if !system.is_null() && unsafe { system.read() } != 0 {
        return fail(50);
    }
    let Some(name) = (unsafe { process::units(account, 512) }) else {
        return fail(1332);
    };
    let Some(&(authority, _, key, kind)) = principal(name) else {
        return fail(1332);
    };
    let mut bytes = [0u8; 68];
    let Ok(length) = sddl::sid(key, &mut bytes) else {
        return fail(1337);
    };
    let chars = authority.len() as u32;
    unsafe {
        if sid_bytes.read() < length as u32
            || domain_len.read() <= chars
            || sid.is_null()
            || domain.is_null()
        {
            sid_bytes.write(length as u32);
            domain_len.write(chars + 1);
            return fail(122);
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), sid, length);
        for (i, c) in authority.encode_utf16().chain([0]).enumerate() {
            domain.add(i).write(c);
        }
        // Windows 26100 leaves the SID capacity intact on success.
        domain_len.write(chars);
        usage.write(kind);
    }
    1
}

fn current_name() -> Result<(&'static str, &'static str), u32> {
    let user = crate::token::current_user()?;
    let Some(&(domain, name, _, _)) = PRINCIPALS.iter().find(|(_, _, key, _)| {
        let mut bytes = [0u8; 68];
        sddl::sid(key, &mut bytes).is_ok() && bytes == user.sid
    }) else {
        return Err(1332);
    };
    Ok((domain, name))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserNameW(out: *mut u16, size: *mut u32) -> i32 {
    if size.is_null() {
        return fail(87);
    }
    let name = match current_name() {
        Ok((_, name)) => name,
        Err(code) => return fail(code),
    };
    let units = name.encode_utf16().chain([0]);
    let required = units.clone().count() as u32;
    unsafe {
        let capacity = size.read();
        size.write(required);
        if capacity < required || out.is_null() {
            return fail(122);
        }
        for (i, c) in units.enumerate() {
            out.add(i).write(c);
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserNameExW(format: u32, out: *mut u16, size: *mut u32) -> u8 {
    if size.is_null() {
        return fail(87) as u8;
    }
    if format != 2 {
        return fail(1332) as u8;
    }
    let (domain, name) = match current_name() {
        Ok(pair) => pair,
        Err(code) => return fail(code) as u8,
    };
    let units = domain.encode_utf16().chain([92]).chain(name.encode_utf16());
    let length = units.clone().count() as u32;
    if unsafe { size.read() } <= length || out.is_null() {
        unsafe { size.write(length + 1) };
        return fail(234) as u8;
    }
    unsafe {
        for (i, c) in units.chain([0]).enumerate() {
            out.add(i).write(c)
        }
        size.write(length);
    }
    1
}
