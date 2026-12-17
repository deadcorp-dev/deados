//! SDDL revision 1 output for the SID and ACL profile in sddl.rs.
use super::{Descriptor, IsValidSecurityDescriptor, RELATIVE, component, fail, ptr, slice, word};
use alloc::string::String;
use core::fmt::Write;

unsafe fn sid(p: *const u8, s: &mut String) -> Result<(), u32> {
    let bytes = unsafe { slice::from_raw_parts(p, super::sid_size(p)?) };
    let authority = bytes[2..8].iter().fold(0u64, |n, &b| n << 8 | u64::from(b));
    let start = s.len();
    if authority > u32::MAX as u64 {
        write!(s, "S-1-0x{authority:X}").unwrap()
    } else {
        write!(s, "S-1-{authority}").unwrap()
    }
    for v in bytes[8..].chunks_exact(4) {
        write!(s, "-{}", u32::from_le_bytes(v.try_into().unwrap())).unwrap()
    }
    if let Some((alias, _)) = crate::sddl::ALIASES
        .iter()
        .find(|(_, id)| **id == s[start..])
    {
        s.truncate(start);
        s.push_str(alias)
    }
    Ok(())
}
unsafe fn acl(p: *const u8, c: u16, s: &mut String) -> Result<(), u32> {
    if p.is_null() {
        s.push_str("NO_ACCESS_CONTROL");
        return Ok(());
    }
    for (bit, code) in [(0x1000, "P"), (0x100, "AR"), (0x400, "AI")] {
        if c & bit != 0 {
            s.push_str(code)
        }
    }
    let mut at = 8;
    for _ in 0..unsafe { word(p, 4) } {
        if s.len() > 3700 {
            return Err(8);
        }
        // IsValidSecurityDescriptor has already walked the entire ACL.
        let ace = unsafe { p.add(at) };
        let kind = unsafe { ace.read() };
        let flags = unsafe { ace.add(1).read() };
        let mask = unsafe { ace.add(4).cast::<u32>().read_unaligned() };
        at += unsafe { word(ace, 2) } as usize;
        s.push_str(match kind {
            0 => "(A;",
            1 => "(D;",
            2 => "(AU;",
            _ => return Err(50),
        });
        if flags & 32 != 0 {
            return Err(50);
        }
        for (bit, code) in [
            (1, "OI"),
            (2, "CI"),
            (4, "NP"),
            (8, "IO"),
            (16, "ID"),
            (64, "SA"),
            (128, "FA"),
        ] {
            if flags & bit != 0 {
                s.push_str(code)
            }
        }
        s.push(';');
        let rights = match mask {
            0 => "",
            0x1f01ff => "FA",
            0x120089 => "FR",
            0x120116 => "FW",
            0x1200a0 => "FX",
            0xf003f => "KA",
            0x20019 => "KR",
            0x20006 => "KW",
            _ => {
                let mut left = mask;
                let start = s.len();
                for (bit, code) in [
                    (1, "CC"),
                    (2, "DC"),
                    (4, "LC"),
                    (8, "SW"),
                    (16, "RP"),
                    (32, "WP"),
                    (64, "DT"),
                    (128, "LO"),
                    (256, "CR"),
                    (0x10000, "SD"),
                    (0x20000, "RC"),
                    (0x40000, "WD"),
                    (0x80000, "WO"),
                    (0x10000000, "GA"),
                    (0x20000000, "GX"),
                    (0x40000000, "GW"),
                    (0x80000000, "GR"),
                ] {
                    if left & bit != 0 {
                        s.push_str(code);
                        left &= !bit;
                    }
                }
                if left != 0 {
                    s.truncate(start);
                    write!(s, "0x{mask:x}").unwrap();
                }
                ""
            }
        };
        s.push_str(rights);
        s.push_str(";;;");
        unsafe { sid(ace.add(8), s)? };
        s.push(')');
    }
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
    sd: *const u8,
    rev: u32,
    info: u32,
    out: *mut *mut u16,
    count: *mut u32,
) -> i32 {
    if sd.is_null() || out.is_null() {
        return fail(87);
    }
    if rev != 1 {
        return fail(1305);
    }
    if info & !15 != 0 {
        return fail(50);
    }
    if unsafe { IsValidSecurityDescriptor(sd) } == 0 {
        return fail(1338);
    }
    let c = unsafe { word(sd, 2) };
    let mut s = String::new();
    if s.try_reserve(4096).is_err() {
        return fail(8);
    }
    for (bit, i, name, present) in [
        (1, 0, "O:", 0),
        (2, 1, "G:", 0),
        (4, 3, "D:", 4),
        (8, 2, "S:", 16),
    ] {
        if info & bit == 0 || (present != 0 && c & present == 0) {
            continue;
        }
        let p = unsafe { component(sd, c, i) };
        if i < 2 && p.is_null() {
            continue;
        }
        s.push_str(name);
        if let Err(e) = unsafe {
            if i < 2 {
                sid(p, &mut s)
            } else {
                acl(p, c >> (i == 2) as u16, &mut s)
            }
        } {
            return fail(e);
        }
    }
    let n = s.len() + 1;
    let buf = unsafe { crate::LocalAlloc(0, 2 * n) } as *mut u16;
    if buf.is_null() {
        return fail(8);
    }
    unsafe {
        for (i, b) in s.bytes().chain([0]).enumerate() {
            buf.add(i).write(b as u16)
        }
        out.write(buf);
        if !count.is_null() {
            count.write(n as u32)
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MakeAbsoluteSD(
    sd: *const u8,
    out: *mut Descriptor,
    sz: *mut u32,
    dacl: *mut u8,
    ds: *mut u32,
    sacl: *mut u8,
    ss: *mut u32,
    owner: *mut u8,
    os: *mut u32,
    group: *mut u8,
    gs: *mut u32,
) -> i32 {
    if sd.is_null() || [sz, ds, ss, os, gs].iter().any(|p| p.is_null()) {
        return fail(87);
    }
    let control = unsafe { word(sd, 2) };
    if control & RELATIVE == 0 || unsafe { IsValidSecurityDescriptor(sd) } == 0 {
        return fail(1338);
    }
    let parts = [
        (owner, os, 0),
        (group, gs, 0),
        (sacl, ss, 16),
        (dacl, ds, 4),
    ];
    let mut copies = [(ptr::null(), 0usize); 4];
    let mut short = out.is_null() || unsafe { *sz } < size_of::<Descriptor>() as u32;
    unsafe {
        *sz = size_of::<Descriptor>() as u32;
    }
    for (i, (dst, len, bit)) in parts.into_iter().enumerate() {
        let p = if bit == 0 || control & bit != 0 {
            unsafe { component(sd, control, i) }
        } else {
            ptr::null()
        };
        let n = if p.is_null() {
            0
        } else if i < 2 {
            (unsafe { super::GetLengthSid(p) }) as usize
        } else {
            (unsafe { word(p, 2) }) as usize
        };
        short |= n != 0 && (dst.is_null() || unsafe { *len } < n as u32);
        unsafe { *len = n as u32 };
        copies[i] = (p, n);
    }
    if short {
        return fail(122);
    }
    let mut pointers = [0; 4];
    for (i, (p, n)) in copies.into_iter().enumerate() {
        if n != 0 {
            unsafe { ptr::copy(p, parts[i].0, n) };
            pointers[i] = parts[i].0 as usize
        }
    }
    unsafe {
        out.write(Descriptor {
            revision: 1,
            reserved: *sd.add(1),
            control: control & !RELATIVE,
            owner: pointers[0],
            group: pointers[1],
            sacl: pointers[2],
            dacl: pointers[3],
        })
    };
    1
}
