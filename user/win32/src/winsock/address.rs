//! Address conversion only. IPv6 text support does not enable IPv6 sockets.
use super::{
    FAULT, INVALID, SockAddrIn, UNSUPPORTED, WSAAddressToStringA, c_void, call, fail, ptr, text,
};
use core::net::{Ipv4Addr, Ipv6Addr};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn inet_pton(family: i32, input: *const u8, out: *mut u8) -> i32 {
    if !matches!(family, 2 | 23) {
        return fail(10047, -1);
    }
    if out.is_null() || input.is_null() {
        return fail(FAULT, -1);
    }
    let Some(s) = unsafe { text(input) }
        .ok()
        .and_then(|b| core::str::from_utf8(b).ok())
    else {
        return 0;
    };
    if family == 2 {
        let Ok(ip) = s.parse::<Ipv4Addr>() else {
            return 0;
        };
        unsafe { ptr::copy_nonoverlapping(ip.octets().as_ptr(), out, 4) }
    } else {
        let Ok(ip) = s.parse::<Ipv6Addr>() else {
            return 0;
        };
        unsafe { ptr::copy_nonoverlapping(ip.octets().as_ptr(), out, 16) }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAAddressToStringW(
    addr: *mut SockAddrIn,
    size: u32,
    protocol: *mut c_void,
    dst: *mut u16,
    len: *mut u32,
) -> i32 {
    if len.is_null() {
        return fail(FAULT, -1);
    }
    let mut text = [0u8; 22];
    let mut n = text.len() as u32;
    if unsafe { WSAAddressToStringA(addr, size, protocol, text.as_mut_ptr(), &mut n) } != 0 {
        return -1;
    }
    let capacity = unsafe { len.replace(n) };
    if dst.is_null() || capacity < n {
        return fail(FAULT, -1);
    }
    for (i, &v) in text[..n as usize].iter().enumerate() {
        unsafe { *dst.add(i) = v.into() }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAStringToAddressW(
    s: *mut u16,
    family: i32,
    protocol: *mut c_void,
    out: *mut SockAddrIn,
    len: *mut i32,
) -> i32 {
    call(-1, |_| {
        if family != 2 {
            return Err(10047);
        }
        if !protocol.is_null() {
            return Err(UNSUPPORTED);
        }
        if s.is_null() || len.is_null() {
            return Err(FAULT);
        }
        if out.is_null() || unsafe { *len } < 16 {
            unsafe { *len = 16 };
            return Err(FAULT);
        }
        let input = unsafe { crate::process::units(s, 32) }.ok_or(INVALID)?;
        let mut buf = [0u8; 32];
        for (i, &x) in input.iter().enumerate() {
            buf[i] = u8::try_from(x).map_err(|_| INVALID)?
        }
        let text = core::str::from_utf8(&buf[..input.len()]).map_err(|_| INVALID)?;
        let (host, port) = match text.split_once(':') {
            Some((a, p)) if p.bytes().all(|c| c.is_ascii_digit()) => {
                (a, p.parse::<u16>().map_err(|_| INVALID)?)
            }
            Some(_) => return Err(INVALID),
            None => (text, 0),
        };
        let ip = host.parse::<Ipv4Addr>().map_err(|_| INVALID)?;
        unsafe {
            out.write(SockAddrIn {
                family: 2,
                port: port.to_be(),
                ip: u32::from_ne_bytes(ip.octets()),
                zero: [0; 8],
            });
            *len = 16
        }
        Ok(0)
    })
}
