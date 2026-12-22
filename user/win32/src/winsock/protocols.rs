//! Protocol database names and aliases observed on Windows build 26100.
//! Lookup is independent of which transports can open sockets.
use super::{Result, call, names, ptr, text};
use core::ffi::CStr;

#[repr(C)]
pub struct ProtoEnt {
    name: *const u8,
    aliases: *const *const u8,
    number: i16,
}

const _: () = {
    assert!(size_of::<ProtoEnt>() == 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(ProtoEnt, number) == 2 * size_of::<usize>());
};

const PROTOCOLS: &[(i16, &CStr, &CStr)] = &[
    (0, c"ip", c"IP"),
    (1, c"icmp", c"ICMP"),
    (3, c"ggp", c"GGP"),
    (6, c"tcp", c"TCP"),
    (8, c"egp", c"EGP"),
    (12, c"pup", c"PUP"),
    (17, c"udp", c"UDP"),
    (20, c"hmp", c"HMP"),
    (22, c"xns-idp", c"XNS-IDP"),
    (27, c"rdp", c"RDP"),
    (41, c"ipv6", c"IPv6"),
    (43, c"ipv6-route", c"IPv6-Route"),
    (44, c"ipv6-frag", c"IPv6-Frag"),
    (50, c"esp", c"ESP"),
    (51, c"ah", c"AH"),
    (58, c"ipv6-icmp", c"IPv6-ICMP"),
    (59, c"ipv6-nonxt", c"IPv6-NoNxt"),
    (60, c"ipv6-opts", c"IPv6-Opts"),
    (66, c"rvd", c"RVD"),
];

fn lookup(matches: impl Fn(i16, &[u8]) -> bool) -> Result<*mut ProtoEnt> {
    let &(number, name, alias) = PROTOCOLS
        .iter()
        .find(|&&(n, s, _)| matches(n, s.to_bytes()))
        .ok_or(11004u32)?;
    names(|row| {
        row.protocol_aliases = [alias.as_ptr().cast(), ptr::null()];
        row.protocol = ProtoEnt {
            name: name.as_ptr().cast(),
            aliases: row.protocol_aliases.as_ptr(),
            number,
        };
        Ok(&raw mut row.protocol)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getprotobyname(name: *const u8) -> *mut ProtoEnt {
    call(ptr::null_mut(), |_| {
        let input = unsafe { text(name)? };
        lookup(|_, s| input.eq_ignore_ascii_case(s))
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getprotobynumber(number: i32) -> *mut ProtoEnt {
    call(ptr::null_mut(), |_| lookup(|n, _| i32::from(n) == number))
}
