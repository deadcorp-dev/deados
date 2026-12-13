//! Local service registration. Queries own a snapshot of matching entries
//! and return all variable data in the caller's buffer.
use super::*;
use core::mem::{offset_of, size_of};

type Guid = [u32; 4];
const PROVIDER: Guid = [0x8df7caba, 0x4a4206c5, 0x7e8963b2, 0xfa47c224];
const LOCAL_NS: u32 = 10;
const NO_MORE: u32 = 10110;
const LABEL: &str = "DeadOS local IPv4";
#[repr(C)]
pub struct Namespace {
    id: Guid,
    namespace: u32,
    active: i32,
    version: u32,
    label: *mut u16,
}
#[repr(C)]
struct SocketAddress {
    address: *const SockAddrIn,
    len: i32,
}
#[repr(C)]
struct Pair {
    local: SocketAddress,
    remote: SocketAddress,
    kind: i32,
    protocol: i32,
}
#[repr(C)]
pub struct Query {
    size: u32,
    name: *const u16,
    class: *const Guid,
    version: usize,
    comment: usize,
    namespace: u32,
    provider: *const Guid,
    context: usize,
    protocol_count: u32,
    protocols: *const [i32; 2],
    query: usize,
    count: u32,
    addresses: *const Pair,
    flags: u32,
    blob: usize,
}
const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<Namespace>() == if wide { 40 } else { 32 });
    assert!(size_of::<Query>() == if wide { 120 } else { 60 });
    assert!(offset_of!(Query, addresses) == if wide { 96 } else { 48 });
    assert!(size_of::<Pair>() == if wide { 40 } else { 24 });
};
#[derive(Clone, Copy)]
struct Service {
    class: Guid,
    name: [u16; 256],
    len: usize,
    kind: i32,
    protocol: i32,
    local: Option<SockAddrIn>,
    remote: Option<SockAddrIn>,
}
struct Cursor {
    id: usize,
    entries: Vec<Service>,
    next: usize,
    flags: u32,
}
pub(super) struct Directory {
    entries: Vec<Service>,
    cursors: Vec<Cursor>,
}
impl Directory {
    pub(super) const fn new() -> Self {
        Self {
            entries: Vec::new(),
            cursors: Vec::new(),
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAEnumNameSpaceProvidersW(
    len: *mut u32,
    out: *mut Namespace,
) -> i32 {
    call(-1, |_| unsafe {
        if len.is_null() {
            return Err(FAULT);
        }
        let bytes = (size_of::<Namespace>() + 2 * (LABEL.len() + 1)) as u32;
        if out.is_null() || len.read() < bytes {
            len.write(bytes);
            return Err(FAULT);
        }
        let label = out.add(1).cast::<u16>();
        for (i, c) in LABEL.encode_utf16().chain([0]).enumerate() {
            label.add(i).write_unaligned(c)
        }
        out.write_unaligned(Namespace {
            id: PROVIDER,
            namespace: LOCAL_NS,
            active: 1,
            version: 1,
            label,
        });
        Ok(1)
    })
}
unsafe fn validate<'a>(query: *const Query) -> Result<(&'a Query, Guid, &'a [u16])> {
    let q = unsafe { query.as_ref() }.ok_or(FAULT)?;
    if q.size < size_of::<Query>() as u32 || q.class.is_null() {
        return Err(INVALID);
    }
    if !matches!(q.namespace, 0 | LOCAL_NS)
        || (!q.provider.is_null() && unsafe { q.provider.read_unaligned() } != PROVIDER)
    {
        return Err(10108);
    }
    if q.context != 0 || q.query != 0 || q.blob != 0 || q.comment != 0 || q.version != 0 {
        return Err(UNSUPPORTED);
    }
    let name = if q.name.is_null() {
        &[][..]
    } else {
        unsafe { process::units(q.name, 255) }.ok_or(INVALID)?
    };
    Ok((q, unsafe { q.class.read_unaligned() }, name))
}
unsafe fn parse(a: &SocketAddress) -> Result<Option<SockAddrIn>> {
    if a.address.is_null() && a.len == 0 {
        return Ok(None);
    }
    let addr = unsafe { address(a.address, a.len) }?;
    if addr.ip != 0 && addr.ip as u8 != 127 {
        return Err(10049);
    }
    Ok(Some(addr))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSASetServiceW(
    query: *const Query,
    operation: i32,
    flags: u32,
) -> i32 {
    call(-1, |net| unsafe {
        let (q, class, key) = validate(query)?;
        if key.is_empty() || !(0..=2).contains(&operation) {
            return Err(INVALID);
        }
        if flags != 0 || q.protocol_count != 0 {
            return Err(UNSUPPORTED);
        }
        let entries = &mut net.directory.entries;
        let found = entries
            .iter()
            .position(|v| v.class == class && v.name[..v.len] == *key);
        if operation != 0 {
            entries.swap_remove(found.ok_or(10108u32)?);
            return Ok(0);
        }
        if q.count != 1 {
            return Err(UNSUPPORTED);
        }
        let pair = q.addresses.as_ref().ok_or(FAULT)?;
        if !matches!((pair.kind, pair.protocol), (TCP, 6) | (UDP, 17)) {
            return Err(10043);
        }
        let local = parse(&pair.local)?;
        let remote = parse(&pair.remote)?;
        if local.is_none() && remote.is_none() {
            return Err(INVALID);
        }
        let mut name = [0u16; 256];
        name[..key.len()].copy_from_slice(key);
        let value = Service {
            class,
            name,
            len: key.len(),
            kind: pair.kind,
            protocol: pair.protocol,
            local,
            remote,
        };
        if let Some(i) = found {
            entries[i] = value
        } else {
            if entries.len() >= 64 {
                return Err(10055);
            }
            entries.try_reserve(1).map_err(|_| 10055u32)?;
            entries.push(value)
        }
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSALookupServiceBeginW(
    query: *const Query,
    flags: u32,
    out: *mut usize,
) -> i32 {
    call(-1, |net| unsafe {
        if out.is_null() {
            return Err(FAULT);
        }
        let (q, class, key) = validate(query)?;
        if flags & !0x1ff5 != 0 || q.count != 0 || q.protocol_count > 32 {
            return Err(UNSUPPORTED);
        }
        if q.protocol_count > 0 && q.protocols.is_null() {
            return Err(FAULT);
        }
        let d = &mut net.directory;
        if d.cursors.len() >= 32 {
            return Err(10055);
        }
        let mut entries = Vec::new();
        entries.try_reserve(d.entries.len()).map_err(|_| 10055u32)?;
        for value in &d.entries {
            if value.class != class || (!key.is_empty() && value.name[..value.len] != *key) {
                continue;
            }
            if q.protocol_count != 0
                && !(0..q.protocol_count as usize).any(|i| {
                    let [af, proto] = q.protocols.add(i).read_unaligned();
                    matches!(af, 0 | 2) && (proto == 0 || proto == value.protocol)
                })
            {
                continue;
            }
            entries.push(*value)
        }
        d.cursors.try_reserve(1).map_err(|_| 10055u32)?;
        let id = net.next;
        net.next = net.next.checked_add(1).ok_or(10024u32)?;
        d.cursors.push(Cursor {
            id,
            entries,
            next: 0,
            flags,
        });
        out.write(id);
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSALookupServiceNextW(
    id: usize,
    flags: u32,
    len: *mut u32,
    out: *mut Query,
) -> i32 {
    call(-1, |net| unsafe {
        if len.is_null() {
            return Err(FAULT);
        }
        if flags & !0x2ff0 != 0 {
            return Err(UNSUPPORTED);
        }
        let c = net
            .directory
            .cursors
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(6u32)?;
        if flags & 0x2000 != 0 && c.next < c.entries.len() {
            c.next += 1
        }
        let v = c.entries.get(c.next).ok_or(NO_MORE)?;
        let want = if flags & 0xff0 == 0 {
            c.flags
        } else {
            flags & c.flags
        };
        let with_addr = want & 0x100 != 0;
        let with_name = want & 16 != 0;
        let with_class = want & 32 != 0;
        let bytes = size_of::<Query>()
            + 16
            + 16 * with_class as usize
            + (size_of::<Pair>() + 32) * with_addr as usize
            + 2 * (v.len + 1) * with_name as usize;
        if out.is_null() || len.read() < bytes as u32 {
            len.write(bytes as u32);
            return Err(FAULT);
        }
        let mut q: Query = core::mem::zeroed();
        q.size = size_of::<Query>() as u32;
        q.namespace = LOCAL_NS;
        let mut data = out.add(1).cast::<u8>();
        if with_addr {
            let pair = data.cast::<Pair>();
            let addresses = pair.add(1).cast::<SockAddrIn>();
            let write = |item: Option<SockAddrIn>, address: *mut SockAddrIn| match item {
                Some(a) => {
                    address.write_unaligned(a);
                    SocketAddress { address, len: 16 }
                }
                None => SocketAddress {
                    address: ptr::null(),
                    len: 0,
                },
            };
            pair.write_unaligned(Pair {
                local: write(v.local, addresses),
                remote: write(v.remote, addresses.add(1)),
                kind: v.kind,
                protocol: v.protocol,
            });
            q.addresses = pair;
            q.count = 1;
            data = addresses.add(2).cast()
        }
        data.cast::<Guid>().write_unaligned(PROVIDER);
        q.provider = data.cast();
        data = data.add(16);
        if with_class {
            data.cast::<Guid>().write_unaligned(v.class);
            q.class = data.cast();
            data = data.add(16);
        }
        if with_name {
            ptr::copy_nonoverlapping(v.name.as_ptr().cast::<u8>(), data, 2 * (v.len + 1));
            q.name = data.cast();
        }
        out.write_unaligned(q);
        len.write(bytes as u32);
        c.next += 1;
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSALookupServiceEnd(id: usize) -> i32 {
    call(-1, |net| {
        let cursors = &mut net.directory.cursors;
        let i = cursors.iter().position(|c| c.id == id).ok_or(6u32)?;
        cursors.swap_remove(i);
        Ok(0)
    })
}
