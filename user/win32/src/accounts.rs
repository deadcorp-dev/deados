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

// All names in PRINCIPALS are ASCII, so ACP bytes and UTF-16 units have
// the same count, including the terminating NUL.
unsafe fn user_name<T: From<u8>>(out: *mut T, size: *mut u32) -> i32 {
    if size.is_null() {
        return fail(87);
    }
    let name = match current_name() {
        Ok((_, name)) => name,
        Err(code) => return fail(code),
    };
    debug_assert!(name.is_ascii());
    let required = name.len() as u32 + 1;
    unsafe {
        let capacity = size.read();
        if capacity < required || out.is_null() {
            // Windows 26100 reports the UTF-16 byte count on ANSI failure.
            size.write(if size_of::<T>() == 1 {
                required * 2
            } else {
                required
            });
            return fail(122);
        }
        size.write(required);
        for (i, c) in name.bytes().chain([0]).enumerate() {
            out.add(i).write(T::from(c));
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserNameA(out: *mut u8, size: *mut u32) -> i32 {
    unsafe { user_name(out, size) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserNameW(out: *mut u16, size: *mut u32) -> i32 {
    unsafe { user_name(out, size) }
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

// WELL_KNOWN_SID_TYPE for the local SID and SDDL profiles. Domain
// relative identities require a domain owner and are outside this set.
fn well_known(kind: u32, bytes: &mut [u8; 68]) -> Result<usize, u32> {
    let name = match kind {
        0 => "S-1-0-0",
        1 => "WD",
        2 => "S-1-2-0",
        3 => "CO",
        4 => "CG",
        9 => "NU",
        11 => "IU",
        12 => "SU",
        13 => "AN",
        17 => "AU",
        18 => "RC",
        22 => "SY",
        23 => "LS",
        24 => "NS",
        25 => "S-1-5-32",
        26 => "BA",
        27 => "BU",
        28 => "BG",
        65 => "S-1-16-0",
        66 => "LW",
        67 => "ME",
        68 => "HI",
        69 => "SI",
        71 => "OW",
        79 => "MP",
        84 => "AC",
        _ => return Err(50),
    };
    sddl::sid(name, bytes).map_err(|_| 1337)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateWellKnownSid(
    kind: u32,
    domain: *const u8,
    sid: *mut u8,
    size: *mut u32,
) -> i32 {
    if size.is_null() {
        return fail(87);
    }
    if !domain.is_null() {
        return fail(50);
    }
    let mut bytes = [0; 68];
    let length = match well_known(kind, &mut bytes) {
        Ok(n) => n,
        Err(e) => return fail(e),
    };
    unsafe {
        let capacity = size.read();
        size.write(length as u32);
        if capacity < length as u32 {
            return fail(122);
        }
        if sid.is_null() {
            return fail(87);
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), sid, length);
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWellKnownSid(sid: *const u8, kind: u32) -> i32 {
    let mut expected = [0; 68];
    let length = match well_known(kind, &mut expected) {
        Ok(n) => n,
        Err(e) => return fail(e),
    };
    if sid.is_null() || unsafe { sid.read() != 1 || sid.add(1).read() as usize * 4 + 8 != length } {
        return 0;
    }
    i32::from(unsafe { core::slice::from_raw_parts(sid, length) } == &expected[..length])
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LookupAccountSidA(
    system: *const u8,
    sid: *const u8,
    name: *mut u8,
    names: *mut u32,
    domain: *mut u8,
    domains: *mut u32,
    kind: *mut u32,
) -> i32 {
    unsafe { lookup_sid(system, sid, name, names, domain, domains, kind) }
}

unsafe fn lookup_sid<T: From<u8> + PartialEq>(
    system: *const T,
    sid: *const u8,
    name: *mut T,
    names: *mut u32,
    domain: *mut T,
    domains: *mut u32,
    kind: *mut u32,
) -> i32 {
    use crate::access::query::{EqualSid, IsValidSid};
    unsafe {
        if names.is_null() || domains.is_null() || kind.is_null() {
            return fail(87);
        }
        if !system.is_null() && system.read() != T::from(0) {
            return fail(50);
        }
        if sid.is_null() || IsValidSid(sid) == 0 {
            return fail(1337);
        }
        for &(authority, account, key, usage) in PRINCIPALS {
            let mut bytes = [0u8; 68];
            if sddl::sid(key, &mut bytes).is_err() || EqualSid(sid, bytes.as_ptr()) == 0 {
                continue;
            }
            let n = account.len() as u32;
            let d = authority.len() as u32;
            if name.is_null() || domain.is_null() || names.read() <= n || domains.read() <= d {
                names.write(n + 1);
                domains.write(d + 1);
                return fail(122);
            }
            for (out, text) in [(name, account), (domain, authority)] {
                for (i, c) in text.bytes().chain([0]).enumerate() {
                    out.add(i).write(T::from(c));
                }
            }
            names.write(n);
            domains.write(d);
            kind.write(usage);
            return 1;
        }
        fail(1332)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LookupAccountSidW(
    system: *const u16,
    sid: *const u8,
    name: *mut u16,
    names: *mut u32,
    domain: *mut u16,
    domains: *mut u32,
    kind: *mut u32,
) -> i32 {
    unsafe { lookup_sid(system, sid, name, names, domain, domains, kind) }
}
