//! Construct self-relative descriptors and ACLs in LocalAlloc storage.
//! SetEntriesInAclW can batch ordinary grants and revocations on
//! canonical ACLs. Unsupported changes leave the source untouched.
use super::{ExplicitAccess, Trustee};
use core::{ptr, slice};
type Result<T> = core::result::Result<T, u32>;

pub(super) unsafe fn sid_size(p: *const u8) -> Result<usize> {
    if p.is_null() || unsafe { p.read() } != 1 {
        return Err(1337);
    }
    let n = unsafe { p.add(1).read() };
    if n > 15 {
        return Err(1337);
    }
    Ok(8 + 4 * n as usize)
}
unsafe fn resolve(t: &Trustee, buf: &mut [u8]) -> Result<usize> {
    if t.name == 0 || t.operation != 0 || t.multiple != 0 {
        return Err(87);
    }
    if t.form == 0 {
        let p = t.name as *const u8;
        let n = unsafe { sid_size(p) }?;
        buf.get_mut(..n)
            .ok_or(8u32)?
            .copy_from_slice(unsafe { slice::from_raw_parts(p, n) });
        return Ok(n);
    }
    if t.form != 1 {
        return Err(50);
    }
    let name = unsafe { crate::process::units(t.name as *const u16, 256) }.ok_or(1332u32)?;
    if crate::accounts::same(name, "CURRENT_USER") {
        return crate::snapshot::call(22, buf.as_mut_ptr() as u64, buf.len() as u64, 0)
            .map(|n| n as usize);
    }
    let (_, _, alias, _) = crate::accounts::principal(name).ok_or(1332u32)?;
    crate::sddl::sid(alias, buf)
}

unsafe fn old_part(old: *const u8, index: usize, buf: &mut [u8]) -> Result<usize> {
    if old.is_null() {
        return Ok(0);
    }
    let control = unsafe { old.add(2).cast::<u16>().read_unaligned() };
    if control & 0x8000 == 0 || unsafe { old.read() } != 1 {
        return Err(1338);
    }
    if index == 2 && control & 16 == 0 || index == 3 && control & 4 == 0 {
        return Ok(0);
    }
    let offset = unsafe { old.add(4 + index * 4).cast::<u32>().read_unaligned() } as usize;
    if offset == 0 {
        return Ok(0);
    }
    if !(20..=4096).contains(&offset) || offset % 4 != 0 {
        return Err(1338);
    }
    let p = unsafe { old.add(offset) };
    let n = if index <= 1 {
        unsafe { sid_size(p) }?
    } else {
        let n = unsafe { p.add(2).cast::<u16>().read_unaligned() } as usize;
        if n < 8 || n % 4 != 0 {
            return Err(1336);
        }
        n
    };
    buf.get_mut(..n)
        .ok_or(8u32)?
        .copy_from_slice(unsafe { slice::from_raw_parts(p, n) });
    Ok(n)
}

unsafe fn merge(entry: &ExplicitAccess, tail: &mut [u8], n: usize) -> Result<usize> {
    if !(1..=4).contains(&entry.mode) || entry.inheritance & !0x1f != 0 {
        return Err(50);
    }
    let mut sid = [0u8; 68];
    let len = unsafe { resolve(&entry.trustee, &mut sid) }?;
    let sid = &sid[..len];
    let count = if n == 0 {
        0
    } else {
        u16::from_le_bytes([tail[4], tail[5]])
    };
    if count != 0 && (!matches!(entry.mode, 1 | 4) || tail[0] != 2 || entry.inheritance != 0) {
        return Err(50);
    }
    let mut at = 8;
    let mut insert = 8;
    let mut matched = None;
    let mut kept = 8;
    let mut remaining = count;
    for _ in 0..count {
        let head = tail[..n].get(at..at + 8).ok_or(1336u32)?;
        let bytes = u16::from_le_bytes([head[2], head[3]]) as usize;
        if bytes < 16 || at + bytes > n || bytes % 4 != 0 {
            return Err(1336);
        }
        let target = &tail[at + 8..at + bytes];
        if target[0] != 1 || target[1] > 15 || target.len() != 8 + 4 * target[1] as usize {
            return Err(1337);
        }
        if head[1] != 0 || head[0] > 1 {
            return Err(50);
        }
        if head[0] == 1 {
            if at != insert {
                return Err(50);
            }
            insert += bytes;
        } else if target == sid {
            if entry.mode == 4 {
                remaining -= 1;
                at += bytes;
                continue;
            }
            matched = Some(at + 4);
        }
        if kept != at {
            tail.copy_within(at..at + bytes, kept);
        }
        kept += bytes;
        at += bytes;
    }
    if entry.mode == 4 {
        if kept > tail.len() {
            return Err(8);
        }
        tail[..8].copy_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0]);
        tail[2..4].copy_from_slice(&(kept as u16).to_le_bytes());
        tail[4..6].copy_from_slice(&remaining.to_le_bytes());
        return Ok(kept);
    }
    if let Some(p) = matched {
        let mask = u32::from_le_bytes(tail[p..p + 4].try_into().unwrap());
        tail[p..p + 4].copy_from_slice(&(mask | entry.permissions).to_le_bytes());
        return Ok(n);
    }
    let end = at + 8 + len;
    if end > tail.len() {
        return Err(8);
    }
    tail.copy_within(insert..at, insert + 8 + len);
    tail[..8].copy_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0]);
    tail[2..4].copy_from_slice(&(end as u16).to_le_bytes());
    tail[4..6].copy_from_slice(&(count + 1).to_le_bytes());
    tail[insert..insert + 4].copy_from_slice(&[
        u8::from(entry.mode == 3),
        entry.inheritance as u8,
        (8 + len) as u8,
        0,
    ]);
    tail[insert + 4..insert + 8].copy_from_slice(&entry.permissions.to_le_bytes());
    tail[insert + 8..insert + 8 + len].copy_from_slice(sid);
    Ok(end)
}
unsafe fn build(
    owner: *const Trustee,
    group: *const Trustee,
    access: Option<&ExplicitAccess>,
    old: *const u8,
    buf: &mut [u8],
) -> Result<usize> {
    let mut pos = 20;
    buf[0] = 1;
    buf[2..4].copy_from_slice(&0x8014u16.to_le_bytes());
    for index in [2, 3, 0, 1] {
        let tail = &mut buf[pos..];
        let replacement = match index {
            0 => owner,
            1 => group,
            _ => ptr::null(),
        };
        let mut n = if !replacement.is_null() {
            unsafe { resolve(&*replacement, tail) }?
        } else {
            unsafe { old_part(old, index, tail) }?
        };
        if let Some(entry) = access.filter(|_| index == 3) {
            n = unsafe { merge(entry, tail, n) }?;
        }
        if n != 0 {
            let at = 4 + 4 * index;
            buf[at..at + 4].copy_from_slice(&(pos as u32).to_le_bytes());
            pos += n;
        }
    }
    Ok(pos)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BuildSecurityDescriptorW(
    owner: *const Trustee,
    group: *const Trustee,
    count: u32,
    access: *const ExplicitAccess,
    audits: u32,
    _audit: *const ExplicitAccess,
    old: *const u8,
    size: *mut u32,
    out: *mut *mut u8,
) -> u32 {
    if size.is_null() || out.is_null() || count != 0 && access.is_null() {
        return 87;
    }
    if count > 1 || audits != 0 {
        return 50;
    }
    let mut buf = [0u8; 4096];
    let entry = if count == 1 {
        Some(unsafe { &*access })
    } else {
        None
    };
    let n = match unsafe { build(owner, group, entry, old, &mut buf) } {
        Ok(n) => n,
        Err(e) => return e,
    };
    let p = unsafe { crate::LocalAlloc(0, n) } as *mut u8;
    if p.is_null() {
        return 8;
    }
    unsafe {
        ptr::copy_nonoverlapping(buf.as_ptr(), p, n);
        size.write(n as u32);
        out.write(p);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetEntriesInAclW(
    count: u32,
    entries: *const ExplicitAccess,
    old: *const u8,
    out: *mut *mut u8,
) -> u32 {
    if out.is_null() || count != 0 && entries.is_null() {
        return 87;
    }
    unsafe { out.write(ptr::null_mut()) }
    if count > 32 {
        return 50;
    }
    let mut buf = [0u8; 4096];
    let mut len = 0;
    if !old.is_null() {
        if unsafe { super::query::IsValidAcl(old) } == 0 {
            return 1336;
        }
        len = unsafe { old.add(2).cast::<u16>().read_unaligned() } as usize;
        if len > buf.len() {
            return 8;
        }
        unsafe { ptr::copy_nonoverlapping(old, buf.as_mut_ptr(), len) }
    }
    if count != 0 {
        let changes = unsafe { slice::from_raw_parts(entries, count as usize) };
        if count > 1
            && changes
                .iter()
                .any(|e| !matches!(e.mode, 1 | 4) || e.inheritance != 0)
        {
            return 50;
        }
        // Remove old grants first. New grants are inserted before the
        // old allow list, in the order supplied by the caller.
        let removals = changes.iter().filter(|e| e.mode == 4);
        let additions = changes.iter().rev().filter(|e| e.mode != 4);
        for entry in removals.chain(additions) {
            len = match unsafe { merge(entry, &mut buf, len) } {
                Ok(n) => n,
                Err(e) => return e,
            };
        }
    }
    if len != 0 {
        let acl = unsafe { crate::LocalAlloc(0, len) } as *mut u8;
        if acl.is_null() {
            return 8;
        }
        unsafe {
            ptr::copy_nonoverlapping(buf.as_ptr(), acl, len);
            out.write(acl);
        }
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MapGenericMask(mask: *mut u32, mapping: *const u32) {
    unsafe {
        let mut value = mask.read();
        for (i, bit) in [0x80000000, 0x40000000, 0x20000000, 0x10000000]
            .into_iter()
            .enumerate()
        {
            if value & bit != 0 {
                value |= mapping.add(i).read();
            }
        }
        mask.write(value & 0x0fffffff);
    }
}

// Standalone ACLs can be evaluated for the trustee and Everyone. A
// different SID needs group expansion. Do not guess its membership.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetEffectiveRightsFromAclW(
    acl: *const u8,
    trustee: *const Trustee,
    rights: *mut u32,
) -> u32 {
    if trustee.is_null() || rights.is_null() {
        return 87;
    }
    if unsafe { super::query::IsValidAcl(acl) } == 0 {
        return 1336;
    }
    let mut sid = [0; 68];
    let n = match unsafe { resolve(&*trustee, &mut sid) } {
        Ok(n) => n,
        Err(e) => return e,
    };
    let mut world = [0; 68];
    let Ok(w) = crate::sddl::sid("WD", &mut world) else {
        return 1337;
    };
    let size = unsafe { acl.add(2).cast::<u16>().read_unaligned() } as usize;
    let mut entries = &unsafe { slice::from_raw_parts(acl, size) }[8..];
    let mut allow = 0;
    let mut deny = 0;
    for _ in 0..unsafe { acl.add(4).cast::<u16>().read_unaligned() } {
        let len = u16::from_le_bytes([entries[2], entries[3]]) as usize;
        let (ace, rest) = entries.split_at(len);
        entries = rest;
        if ace[0] > 1 {
            return 50;
        }
        if ace[0] == 1 && ace[1] & 16 != 0 {
            return 1336;
        }
        if ace[1] & 8 != 0 {
            continue;
        }
        let member = &ace[8..16 + 4 * ace[9] as usize];
        if member != &sid[..n] && member != &world[..w] {
            return 50;
        }
        let mask = u32::from_le_bytes(ace[4..8].try_into().unwrap());
        if ace[0] == 1 {
            deny |= mask
        } else {
            allow |= mask
        }
    }
    unsafe { rights.write(allow & !deny) };
    0
}
