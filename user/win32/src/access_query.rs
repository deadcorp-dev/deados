//! Borrow components from caller-owned absolute and self-relative records.
use super::{Descriptor, RELATIVE, builder::sid_size, fail};
use core::{mem::offset_of, ptr, slice};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AllocateAndInitializeSid(
    authority: *const [u8; 6],
    count: u8,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    e: u32,
    f: u32,
    g: u32,
    h: u32,
    output: *mut *mut u8,
) -> i32 {
    if authority.is_null() || output.is_null() {
        return fail(87);
    }
    if count > 8 {
        return fail(1337);
    }
    let values = [a, b, c, d, e, f, g, h];
    let bytes = usize::from(count) * 4;
    let sid = unsafe { crate::LocalAlloc(0, 8 + bytes) as *mut u8 };
    if sid.is_null() {
        return fail(8);
    }
    unsafe {
        sid.write(1);
        sid.add(1).write(count);
        sid.add(2).cast::<[u8; 6]>().write(authority.read());
        ptr::copy_nonoverlapping(values.as_ptr().cast::<u8>(), sid.add(8), bytes);
        output.write(sid);
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeSid(sid: *mut u8) -> *mut u8 {
    unsafe { crate::LocalFree(sid as usize) as *mut u8 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsValidSid(sid: *const u8) -> i32 {
    unsafe { sid_size(sid).is_ok() as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLengthSid(sid: *const u8) -> u32 {
    unsafe { sid_size(sid).unwrap_or(0) as u32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EqualSid(a: *const u8, b: *const u8) -> i32 {
    unsafe {
        let (Ok(n), Ok(m)) = (sid_size(a), sid_size(b)) else {
            return fail(1337);
        };
        i32::from(n == m && slice::from_raw_parts(a, n) == slice::from_raw_parts(b, m))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSidIdentifierAuthority(sid: *mut u8) -> *mut u8 {
    sid.wrapping_add(2)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSidSubAuthorityCount(sid: *mut u8) -> *mut u8 {
    sid.wrapping_add(1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSidSubAuthority(sid: *mut u8, index: u32) -> *mut u32 {
    sid.wrapping_add(8)
        .cast::<u32>()
        .wrapping_add(index as usize)
}

unsafe fn word(p: *const u8, off: usize) -> u16 {
    unsafe { p.add(off).cast::<u16>().read_unaligned() }
}

// Validate the ACE extent before inspecting its SID. This profile supports
// ordinary access, audit and mandatory label records.
unsafe fn walk(acl: *const u8, index: Option<usize>) -> Option<(*const u8, usize)> {
    unsafe {
        if acl.is_null() || !(2..=4).contains(&acl.read()) {
            return None;
        }
        let size = word(acl, 2) as usize;
        if size < 8 || size % 4 != 0 {
            return None;
        }
        let mut at = 8;
        let mut found = ptr::null();
        for i in 0..word(acl, 4) as usize {
            if at + 4 > size {
                return None;
            }
            let ace = acl.add(at);
            let len = word(ace, 2) as usize;
            if len < 16 || len % 4 != 0 || at + len > size || !matches!(ace.read(), 0..=3 | 17) {
                return None;
            }
            if sid_size(ace.add(8)).ok()? + 8 > len {
                return None;
            }
            if Some(i) == index {
                found = ace;
            }
            at += len;
        }
        Some((found, at))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AddAccessAllowedAce(
    acl: *mut u8,
    revision: u32,
    mask: u32,
    sid: *const u8,
) -> i32 {
    unsafe { append_access(acl, revision, mask, sid, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AddAccessDeniedAce(
    acl: *mut u8,
    revision: u32,
    mask: u32,
    sid: *const u8,
) -> i32 {
    unsafe { append_access(acl, revision, mask, sid, 1) }
}

unsafe fn append_access(acl: *mut u8, revision: u32, mask: u32, sid: *const u8, kind: u8) -> i32 {
    unsafe {
        let Ok(len) = sid_size(sid) else {
            return fail(1337);
        };
        if revision > 4 {
            return fail(1306);
        }
        let Some((_, end)) = walk(acl, None) else {
            return fail(1336);
        };
        if end + 8 + len > word(acl, 2) as usize {
            return fail(1344);
        }
        // The ACL owns its copy, even when the caller immediately frees the SID.
        let count = word(acl, 4);
        let ace = acl.add(end);
        ptr::copy(sid, ace.add(8), len);
        ace.cast::<[u8; 4]>().write([kind, 0, (len + 8) as u8, 0]);
        ace.add(4).cast::<u32>().write_unaligned(mask);
        acl.write(acl.read().max(revision as u8));
        acl.add(4).cast::<u16>().write_unaligned(count + 1);
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AddMandatoryAce(
    acl: *mut u8,
    revision: u32,
    flags: u32,
    policy: u32,
    sid: *const u8,
) -> i32 {
    if !matches!(revision, 2 | 4) || flags & !31 != 0 || policy & !7 != 0 {
        return fail(87);
    }
    unsafe {
        let Some((_, end)) = walk(acl, None) else {
            return fail(1336);
        };
        if sid_size(sid) != Ok(12)
            || sid.cast::<[u8; 8]>().read_unaligned() != [1, 1, 0, 0, 0, 0, 0, 16]
        {
            return fail(1337);
        }
        if end + 20 > word(acl, 2) as usize {
            return fail(1344);
        }
        let count = word(acl, 4);
        let mut bytes = [0u8; 20];
        bytes[..4].copy_from_slice(&[17, flags as u8, 20, 0]);
        bytes[4..8].copy_from_slice(&policy.to_le_bytes());
        ptr::copy_nonoverlapping(sid, bytes.as_mut_ptr().add(8), 12);
        acl.add(end).cast::<[u8; 20]>().write(bytes);
        acl.write(acl.read().max(revision as u8));
        acl.add(4).cast::<u16>().write_unaligned(count + 1);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsValidAcl(p: *const u8) -> i32 {
    unsafe { walk(p, None).is_some() as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAce(p: *const u8, i: u32, out: *mut *const u8) -> i32 {
    let Some((ace, _)) = (unsafe { walk(p, Some(i as usize)) }) else {
        return fail(1336);
    };
    if ace.is_null() || out.is_null() {
        return fail(87);
    }
    unsafe { out.write(ace) };
    1
}

unsafe fn component(sd: *const u8, control: u16, i: usize) -> *const u8 {
    unsafe {
        if control & RELATIVE == 0 {
            sd.add(offset_of!(Descriptor, owner) + size_of::<usize>() * i)
                .cast::<*const u8>()
                .read_unaligned()
        } else {
            let offset = sd.add(4 + i * 4).cast::<u32>().read_unaligned();
            if offset == 0 {
                ptr::null()
            } else {
                sd.wrapping_add(offset as usize)
            }
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsValidSecurityDescriptor(sd: *const u8) -> i32 {
    unsafe {
        if sd.is_null() || sd.read() != 1 {
            return 0;
        }
        let control = word(sd, 2);
        for (i, bit) in [0, 0, 16, 4].into_iter().enumerate() {
            if bit != 0 && control & bit == 0 {
                continue;
            }
            let p = component(sd, control, i);
            if p.is_null() {
                continue;
            }
            if control & RELATIVE != 0 {
                let offset = (p as usize).wrapping_sub(sd as usize);
                if !(20..=65532).contains(&offset) || offset % 4 != 0 {
                    return 0;
                }
            }
            if (i < 2 && sid_size(p).is_err()) || (i >= 2 && walk(p, None).is_none()) {
                return 0;
            }
        }
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSecurityDescriptorControl(
    sd: *const u8,
    out: *mut u16,
    revision: *mut u32,
) -> i32 {
    if sd.is_null() || out.is_null() || revision.is_null() {
        return fail(87);
    }
    unsafe {
        revision.write(sd.read() as u32);
        if sd.read() != 1 {
            return fail(1305);
        }
        out.write(word(sd, 2));
    }
    1
}
unsafe fn principal(sd: *const u8, i: usize, out: *mut usize, defaulted: *mut i32) -> i32 {
    if sd.is_null() || out.is_null() || defaulted.is_null() {
        return fail(87);
    }
    unsafe {
        if sd.read() != 1 {
            return fail(1305);
        }
        let control = word(sd, 2);
        out.write(component(sd, control, i) as usize);
        defaulted.write(i32::from(control & (1 << i) != 0));
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSecurityDescriptorOwner(
    sd: *const u8,
    out: *mut usize,
    defaulted: *mut i32,
) -> i32 {
    unsafe { principal(sd, 0, out, defaulted) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSecurityDescriptorGroup(
    sd: *const u8,
    out: *mut usize,
    defaulted: *mut i32,
) -> i32 {
    unsafe { principal(sd, 1, out, defaulted) }
}
pub(super) unsafe fn acl(
    sd: *const u8,
    i: usize,
    present: *mut i32,
    out: *mut usize,
    defaulted: *mut i32,
) -> i32 {
    if sd.is_null() || present.is_null() || out.is_null() || defaulted.is_null() {
        return fail(87);
    }
    unsafe {
        if sd.read() != 1 {
            return fail(1305);
        }
        let control = word(sd, 2);
        let bit = if i == 3 { 4 } else { 16 };
        let has = control & bit != 0;
        present.write(i32::from(has));
        defaulted.write(i32::from(has && control & (bit << 1) != 0));
        if has {
            out.write(component(sd, control, i) as usize);
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSecurityDescriptorSacl(
    sd: *const u8,
    present: *mut i32,
    out: *mut usize,
    defaulted: *mut i32,
) -> i32 {
    unsafe { acl(sd, 2, present, out, defaulted) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertStringSidToSidW(text: *const u16, out: *mut *mut u8) -> i32 {
    if text.is_null() || out.is_null() {
        return fail(87);
    }
    let mut ascii = [0; 256];
    let Some(units) = (unsafe { crate::process::units(text, ascii.len()) }) else {
        return fail(1337);
    };
    for (p, &c) in ascii.iter_mut().zip(units) {
        if c >= 128 || c == 43 {
            return fail(1337);
        }
        *p = (c as u8).to_ascii_uppercase();
    }
    let mut bytes = [0; 68];
    let value = core::str::from_utf8(&ascii[..units.len()]).unwrap();
    let Ok(len) = crate::sddl::sid(value, &mut bytes) else {
        return fail(1337);
    };
    if len == 8 {
        return fail(1337);
    }
    let p = unsafe { crate::LocalAlloc(0, len) } as *mut u8;
    if p.is_null() {
        return fail(8);
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), p, len);
        out.write(p);
        crate::SetLastError(0);
    }
    1
}

fn number(mut n: u64, base: u64, buf: &mut [u8]) -> usize {
    let mut i = 0;
    loop {
        buf[i] = b"0123456789ABCDEF"[(n % base) as usize];
        i += 1;
        n /= base;
        if n == 0 {
            break;
        }
    }
    buf[..i].reverse();
    i
}

unsafe fn to_string<T: From<u8> + Copy>(sid: *const u8, out: *mut *mut T) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    let Ok(len) = (unsafe { sid_size(sid) }) else {
        return fail(1337);
    };
    let data = unsafe { slice::from_raw_parts(sid, len) };
    let authority = data[2..8].iter().fold(0u64, |n, &b| n << 8 | u64::from(b));
    let mut text = [0u8; 4 + 2 + 12 + 15 * 11 + 1];
    text[..4].copy_from_slice(b"S-1-");
    let mut at = 4;
    if authority > u32::MAX as u64 {
        text[4..6].copy_from_slice(b"0x");
        at = 6;
        at += number(authority, 16, &mut text[at..]);
    } else {
        at += number(authority, 10, &mut text[at..]);
    }
    for sub in data[8..].chunks_exact(4) {
        text[at] = b'-';
        at += 1;
        at += number(
            u32::from_le_bytes(sub.try_into().unwrap()) as u64,
            10,
            &mut text[at..],
        );
    }
    let p = unsafe { crate::LocalAlloc(0, (at + 1) * size_of::<T>()) } as *mut T;
    if p.is_null() {
        return fail(8);
    }
    unsafe {
        for (i, &c) in text[..=at].iter().enumerate() {
            p.add(i).write(T::from(c));
        }
        out.write(p);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertSidToStringSidW(sid: *const u8, out: *mut *mut u16) -> i32 {
    unsafe { to_string(sid, out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertSidToStringSidA(sid: *const u8, out: *mut *mut u8) -> i32 {
    unsafe { to_string(sid, out) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopySid(capacity: u32, dest: *mut u8, src: *const u8) -> i32 {
    let len = match unsafe { sid_size(src) } {
        Ok(len) => len,
        Err(error) => return fail(error),
    };
    if (capacity as usize) < len {
        return fail(122);
    }
    if dest.is_null() {
        return fail(87);
    }
    unsafe { ptr::copy(src, dest, len) };
    1
}

#[path = "access_output.rs"]
mod output;

// Preserve ACE order and copy SID bytes into the same LocalFree allocation
// as the explicit entries. The caller may immediately release the input ACL.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetExplicitEntriesFromAclW(
    acl: *const u8,
    count: *mut u32,
    out: *mut *mut super::ExplicitAccess,
) -> u32 {
    if acl.is_null() || count.is_null() || out.is_null() {
        return 87;
    }
    unsafe {
        count.write(0);
        out.write(ptr::null_mut());
        let Some((_, used)) = walk(acl, None) else {
            return 1336;
        };
        let n = word(acl, 4) as usize;
        if n == 0 {
            return 0;
        }
        let bytes = n * size_of::<super::ExplicitAccess>();
        let list = crate::LocalAlloc(0, bytes + used) as *mut super::ExplicitAccess;
        if list.is_null() {
            return 8;
        }
        let copy = list.cast::<u8>().add(bytes);
        ptr::copy_nonoverlapping(acl, copy, used);
        let mut at = 8;
        for i in 0..n {
            let ace = copy.add(at);
            let mode = match ace.read() {
                0 => 1,
                1 => 3,
                _ => {
                    crate::LocalFree(list as usize);
                    return 50;
                }
            };
            let entry = list.add(i);
            (*entry).permissions = ace.add(4).cast::<u32>().read_unaligned();
            (*entry).mode = mode;
            (*entry).inheritance = u32::from(ace.add(1).read());
            super::trustee(&raw mut (*entry).trustee, ace.add(8) as usize, 0);
            at += word(ace, 2) as usize;
        }
        count.write(n as u32);
        out.write(list);
    }
    0
}
