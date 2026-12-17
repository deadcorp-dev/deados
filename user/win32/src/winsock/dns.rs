//! Synchronous single-answer IPv4 records, sharing the Winsock resolver.
//! DNS_SERVICE exposes an address only. Use zero TTL to prohibit caching.
use alloc::boxed::Box;
use core::{mem::offset_of, ptr};
#[repr(C)]
pub struct Answer {
    next: *mut Answer,
    name: *mut u16,
    kind: u16,
    len: u16,
    flags: u32,
    ttl: u32,
    reserved: u32,
    ip: u32,
}
const _: () = {
    assert!(offset_of!(Answer, ip) == 2 * size_of::<usize>() + 16);
    assert!(size_of::<Answer>() == if size_of::<usize>() == 4 { 28 } else { 40 });
};
#[repr(C)]
struct Owned {
    answer: Answer,
    name: [u16; 256],
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DnsQuery_W(
    name: *const u16,
    kind: u16,
    options: u32,
    servers: usize,
    out: *mut *mut Answer,
    reserved: usize,
) -> u32 {
    if out.is_null() || name.is_null() {
        return 87;
    }
    unsafe { out.write(ptr::null_mut()) }
    if kind != 1 || options != 0 || servers != 0 || reserved != 0 {
        return 50;
    }
    let Some(text) = (unsafe { crate::process::units(name, 255) }) else {
        return 123;
    };
    if text.is_empty() || text.iter().any(|&u| u > 127) {
        return 123;
    }
    let mut bytes = [0u8; 256];
    for (dest, &src) in bytes.iter_mut().zip(text) {
        *dest = src as u8
    }
    let name = &bytes[..text.len()];
    let ip = if name.eq_ignore_ascii_case(b"localhost") || name.eq_ignore_ascii_case(b"localhost.")
    {
        super::LOCAL
    } else {
        match super::resolver::ipv4(name, false) {
            Ok(v) => v,
            Err(11001) => return 9003,
            Err(11002) => return 9002,
            Err(e) => return e,
        }
    };
    let mut record = Box::new(Owned {
        answer: Answer {
            next: ptr::null_mut(),
            name: ptr::null_mut(),
            kind,
            len: 4,
            flags: 1 | (1 << 3),
            ttl: 0,
            reserved: 0,
            ip,
        },
        name: [0; 256],
    });
    record.name[..text.len()].copy_from_slice(text);
    record.answer.name = record.name.as_mut_ptr();
    unsafe { out.write(Box::into_raw(record).cast()) }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DnsFree(data: *mut Answer, kind: i32) {
    if kind != 1 || data.is_null() {
        return;
    }
    unsafe { drop(Box::from_raw(data.cast::<Owned>())) }
}
