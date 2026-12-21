//! The built-in socket provider exposes its IPv4 stream and datagram
//! endpoints through both the SPI and Winsock catalogue entry points.
use super::*;
use core::mem::{offset_of, size_of};

const PROVIDER: [u32; 4] = [0xcb8ca637, 0x4c5b050e, 0xa8ee1aa9, 0xce58fbb6];
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Protocol<C = u16> {
    services: [u32; 4],
    flags: u32,
    provider: [u32; 4],
    id: u32,
    chain: [u32; 8],
    version: i32,
    family: i32,
    max: i32,
    min: i32,
    kind: i32,
    protocol: i32,
    offset: i32,
    order: i32,
    security: i32,
    message: u32,
    token: u32,
    name: [C; 256],
}
const _: () = {
    assert!(size_of::<Protocol<u8>>() == 372);
    assert!(offset_of!(Protocol<u8>, name) == 116);
    assert!(size_of::<Protocol>() == 628);
    assert!(offset_of!(Protocol, name) == 116);
    assert!(offset_of!(Protocol, kind) == 88);
};
fn protocol(kind: i32, token: u32) -> Protocol {
    let tcp = kind == TCP;
    let id = if tcp { 1 } else { 2 };
    let mut name = [0u16; 256];
    let label = if tcp {
        "DeadOS TCP/IPv4"
    } else {
        "DeadOS UDP/IPv4"
    };
    for (out, c) in name.iter_mut().zip(label.encode_utf16()) {
        *out = c
    }
    Protocol {
        services: [if tcp { 2 | 4 | 32 } else { 1 | 8 }, 0, 0, 0],
        flags: 1 | 8,
        provider: PROVIDER,
        id,
        chain: [1, id, 0, 0, 0, 0, 0, 0],
        version: 2,
        family: 2,
        max: 16,
        min: 16,
        kind,
        protocol: if tcp { 6 } else { 17 },
        offset: 0,
        order: 0,
        security: 0,
        message: if tcp { 0 } else { 65507 },
        token,
        name,
    }
}
unsafe fn enumerate(filter: *const i32, out: *mut Protocol, len: *mut u32) -> Result<i32> {
    if len.is_null() {
        return Err(FAULT);
    }
    let mut mask = if filter.is_null() { 3 } else { 0 };
    if !filter.is_null() {
        for i in 0..256 {
            match unsafe { filter.add(i).read() } {
                0 => break,
                6 => mask |= 1,
                17 => mask |= 2,
                _ => (),
            }
            if i == 255 {
                return Err(INVALID);
            }
        }
    }
    let bytes = (mask as u32).count_ones() * size_of::<Protocol>() as u32;
    if bytes != 0 && (out.is_null() || unsafe { len.read() } < bytes) {
        unsafe { len.write(bytes) }
        return Err(10055);
    }
    let mut n = 0;
    for (bit, kind) in [(1, TCP), (2, UDP)] {
        if mask & bit != 0 {
            unsafe { out.add(n).write_unaligned(protocol(kind, 0)) };
            n += 1;
        }
    }
    Ok(n as i32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAEnumProtocolsW(
    filter: *const i32,
    out: *mut Protocol,
    len: *mut u32,
) -> i32 {
    call(-1, |_| unsafe { enumerate(filter, out, len) })
}
fn spi(error: *mut i32, result: Result<i32>) -> i32 {
    match result {
        Ok(v) => v,
        Err(e) => {
            if !error.is_null() {
                unsafe { error.write(e as i32) }
            }
            -1
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSCEnumProtocols(
    filter: *const i32,
    out: *mut Protocol,
    len: *mut u32,
    error: *mut i32,
) -> i32 {
    spi(error, unsafe { enumerate(filter, out, len) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSCGetProviderPath(
    provider: *const [u32; 4],
    out: *mut u16,
    len: *mut i32,
    error: *mut i32,
) -> i32 {
    let result = (|| unsafe {
        if provider.is_null() || len.is_null() {
            return Err(FAULT);
        }
        if provider.read_unaligned() != PROVIDER {
            return Err(INVALID);
        }
        let module =
            GetModuleHandleW(deados_abi::ascii_wide::<19>("deados_runtime.dll\0").as_ptr());
        if module == 0 {
            return Err(10106);
        }
        let mut path = [0u16; 512];
        let n = GetModuleFileNameW(module, path.as_mut_ptr(), 512);
        if n == 0 || n >= 512 {
            return Err(10106);
        }
        if out.is_null() || len.read() <= n as i32 {
            len.write(n as i32 + 1);
            return Err(FAULT);
        }
        ptr::copy_nonoverlapping(path.as_ptr(), out, n as usize + 1);
        Ok(0)
    })();
    spi(error, result)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSADuplicateSocketW(id: usize, pid: u32, out: *mut Protocol) -> i32 {
    call(-1, |n| {
        let ep = n.get(id)?;
        if out.is_null() {
            return Err(FAULT);
        }
        if pid != unsafe { GetCurrentProcessId() } {
            return Err(UNSUPPORTED);
        }
        let (origin, kind) = (ep.id, ep.kind);
        if n.tickets.len() >= 256 {
            return Err(10024);
        }
        n.tickets.try_reserve(1).map_err(|_| 10055u32)?;
        let token = u32::try_from(n.next).map_err(|_| 10024u32)?;
        n.next = n.next.checked_add(1).ok_or(10024u32)?;
        n.tickets.push((token as usize, origin));
        unsafe { out.write_unaligned(protocol(kind, token)) }
        Ok(0)
    })
}
pub(super) unsafe fn from_info(info: *const c_void, family: i32, kind: i32, proto: i32) -> usize {
    // WSAPROTOCOL_INFOA and W differ only in the trailing display name.
    // Read just the shared fields and never copy a W-sized record from A.
    let p = info.cast::<Protocol<u8>>();
    let (provider, entry_family, entry_kind, entry_proto, token) = unsafe {
        (
            (&raw const (*p).provider).read_unaligned(),
            (&raw const (*p).family).read_unaligned(),
            (&raw const (*p).kind).read_unaligned(),
            (&raw const (*p).protocol).read_unaligned(),
            (&raw const (*p).token).read_unaligned(),
        )
    };
    if provider != PROVIDER || !matches!(entry_kind, TCP | UDP) {
        return fail(INVALID, BAD);
    }
    if token == 0 {
        return unsafe {
            socket(
                if family == -1 { entry_family } else { family },
                if kind == -1 { entry_kind } else { kind },
                if proto == -1 { entry_proto } else { proto },
            )
        };
    }
    call(BAD, |net| {
        let index = net
            .tickets
            .iter()
            .position(|&(k, _)| k == token as usize)
            .ok_or(INVALID)?;
        let (alias, id) = net.tickets[index];
        if net.get(id)?.kind != entry_kind {
            return Err(INVALID);
        }
        if net.aliases.len() >= 256 {
            return Err(10024);
        }
        net.aliases.try_reserve(1).map_err(|_| 10055u32)?;
        net.tickets.swap_remove(index);
        net.aliases.push((alias, id));
        Ok(alias)
    })
}
