//! Modern IP Helper interface rows over the same adapter indices as
//! GetAdaptersInfo. Keep a separate index for the always-local IPv4 path.
use super::{IpAddressString, adapter, address, snapshot, string};
use crate::{GetProcessHeap, HeapAlloc, HeapFree};
use core::{ffi::c_void, mem::offset_of, ptr};
use deados_abi::{NETWORK_LIMIT, NetworkList};
use deados_bindings::rpcrt4::Uuid;

pub(super) const LOCAL: u32 = NETWORK_LIMIT as u32 + 1;
#[repr(C)]
pub struct Row {
    luid: u64,
    index: u32,
    guid: Uuid,
    alias: [u16; 257],
    description: [u16; 257],
    length: u32,
    mac: [u8; 32],
    permanent: [u8; 32],
    mtu: u32,
    kind: u32,
    tunnel: u32,
    media: u32,
    physical: u32,
    access: u32,
    direction: u32,
    flags: u8,
    status: u32,
    admin: u32,
    connect: u32,
    network: Uuid,
    connection: u32,
    tx_rate: u64,
    rx_rate: u64,
    counters: [u64; 18],
}
#[repr(C)]
pub struct Table {
    count: u32,
    rows: [Row; 1],
}
#[repr(C)]
pub struct Fixed {
    host: [u8; 132],
    domain: [u8; 132],
    current: *mut IpAddressString,
    dns: IpAddressString,
    node: u32,
    scope: [u8; 260],
    routing: u32,
    proxy: u32,
    enabled: u32,
}
const _: () = {
    assert!(size_of::<Row>() == 1352);
    assert!(offset_of!(Row, alias) == 28);
    assert!(offset_of!(Row, mtu) == 1124);
    assert!(offset_of!(Row, status) == 1156);
    assert!(offset_of!(Row, tx_rate) == 1192);
    assert!(offset_of!(Table, rows) == 8);
    assert!(offset_of!(Fixed, current) == 264);
    assert!(size_of::<Fixed>() == if size_of::<usize>() == 8 { 600 } else { 584 });
    assert!(NETWORK_LIMIT < 10);
};

fn active(list: &NetworkList, i: u32) -> bool {
    i == LOCAL || ((1..LOCAL).contains(&i) && list.active & (1 << (i - 1)) != 0)
}
pub(super) fn luid(list: &NetworkList, i: u32) -> u64 {
    if i == LOCAL {
        24u64 << 48
    } else {
        let kind = if super::wireless(&list.slots[i as usize - 1]) { 71u64 } else { 6 };
        (kind << 48) | (u64::from(i - 1) << 24)
    }
}
// Interface GUIDs belong to DeadOS. Use a name-based UUID over the
// interface slot and MAC so independently started processes agree.
fn guid(list: &NetworkList, i: u32) -> Uuid {
    use crate::digest::{Digest, SHA1};
    let mut hash = Digest::new(SHA1);
    hash.update(&[
        0x6b, 0xa7, 0xb8, 0x11, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0, 0xc0, 0x4f, 0xd4, 0x30, 0xc8,
    ]);
    hash.update(b"urn:deados:interface:");
    hash.update(&luid(list, i).to_be_bytes());
    if i != LOCAL {
        hash.update(&list.slots[i as usize - 1].mac)
    }
    let mut b = hash.finish();
    b[6] = (b[6] & 15) | 0x50;
    b[8] = (b[8] & 63) | 128;
    Uuid {
        data1: u32::from_be_bytes(b[0..4].try_into().unwrap()),
        data2: u16::from_be_bytes(b[4..6].try_into().unwrap()),
        data3: u16::from_be_bytes(b[6..8].try_into().unwrap()),
        data4: b[8..16].try_into().unwrap(),
    }
}
fn name(list: &NetworkList, i: u32) -> [u8; 11] {
    let mut b = *b"ethernet_0\0";
    if i == LOCAL {
        b = *b"loopback_0\0"
    } else {
        if super::wireless(&list.slots[i as usize - 1]) {
            b = *b"wireless_0\0";
        }
        b[9] += i as u8 - 1
    }
    b
}
pub(super) fn wide(out: &mut [u16], s: &[u8]) {
    for (a, b) in out.iter_mut().zip(s) {
        *a = (*b).into()
    }
}
pub(super) fn each(list: &NetworkList) -> impl Iterator<Item = u32> + '_ {
    (1..=LOCAL).filter(|&i| active(list, i))
}
fn with_list(f: impl FnOnce(&NetworkList) -> u32) -> u32 {
    match snapshot() {
        Ok(v) => f(&v.unwrap_or_default()),
        Err(e) => e,
    }
}
unsafe fn from_luid(p: *const u64, f: impl FnOnce(&NetworkList, u32) -> u32) -> u32 {
    if p.is_null() {
        return 87;
    }
    let key = unsafe { p.read_unaligned() };
    with_list(|list| match each(list).find(|&i| luid(list, i) == key) {
        Some(i) => f(list, i),
        None => 2,
    })
}
fn fill_row(list: &NetworkList, i: u32, r: &mut Row) {
    r.luid = luid(list, i);
    r.index = i;
    r.guid = guid(list, i);
    r.mtu = 1500;
    r.admin = 1;
    r.connection = 1;
    let up = if i == LOCAL {
        wide(&mut r.alias, b"Loopback");
        wide(&mut r.description, b"Software Loopback Interface");
        r.kind = 24;
        r.media = 17;
        r.access = 1;
        true
    } else {
        let info = &list.slots[i as usize - 1];
        let legacy = adapter(info, i);
        wide(&mut r.alias, &legacy.name);
        wide(&mut r.description, &legacy.description);
        r.length = 6;
        r.mac[..6].copy_from_slice(&info.mac);
        r.permanent = r.mac;
        r.kind = legacy.kind;
        if r.kind == 71 {
            r.media = 16; // NdisMediumNative802_11
            r.physical = 9; // NdisPhysicalMediumNative802_11
        }
        r.access = 2;
        r.flags = 5;
        if info.link_up == 0 {
            r.flags |= 16
        }
        info.link_up != 0
    };
    r.status = if up { 1 } else { 2 };
    r.connect = r.status;
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetIfTable2(out: *mut *mut Table) -> u32 {
    if out.is_null() {
        return 87;
    }
    unsafe { out.write(ptr::null_mut()) }
    with_list(|list| unsafe {
        let n = each(list).count();
        let bytes = offset_of!(Table, rows) + n * size_of::<Row>();
        let table = HeapAlloc(GetProcessHeap(), 8, bytes).cast::<Table>();
        if table.is_null() {
            return 8;
        }
        (*table).count = n as u32;
        // The allocation contains n rows, including the flexible array member.
        let rows = table
            .cast::<u8>()
            .add(offset_of!(Table, rows))
            .cast::<Row>();
        for (slot, i) in each(list).enumerate() {
            let r = &mut *rows.add(slot);
            fill_row(list, i, r);
        }
        out.write(table);
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeMibTable(table: *mut c_void) {
    if !table.is_null() {
        unsafe {
            HeapFree(GetProcessHeap(), 0, table);
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertInterfaceIndexToLuid(index: u32, out: *mut u64) -> u32 {
    if out.is_null() {
        return 87;
    }
    with_list(|list| {
        if !active(list, index) {
            return 2;
        }
        unsafe { out.write_unaligned(luid(list, index)) };
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertInterfaceLuidToIndex(key: *const u64, out: *mut u32) -> u32 {
    if out.is_null() {
        return 87;
    }
    unsafe {
        from_luid(key, |_, i| {
            out.write(i);
            0
        })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertInterfaceLuidToGuid(key: *const u64, out: *mut Uuid) -> u32 {
    if out.is_null() {
        return 87;
    }
    unsafe {
        from_luid(key, |list, i| {
            out.write(guid(list, i));
            0
        })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertInterfaceLuidToNameW(
    key: *const u64,
    out: *mut u16,
    n: usize,
) -> u32 {
    if out.is_null() {
        return 87;
    }
    unsafe {
        from_luid(key, |list, i| {
            let s = name(list, i);
            if n < s.len() {
                return 8;
            }
            wide(core::slice::from_raw_parts_mut(out, s.len()), &s);
            0
        })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertInterfaceNameToLuidW(text: *const u16, out: *mut u64) -> u32 {
    if text.is_null() || out.is_null() {
        return 87;
    }
    let Some(text) = (unsafe { crate::process::units(text, 256) }) else {
        return 123;
    };
    with_list(|list| {
        for i in each(list) {
            if text.len() == 10
                && text
                    .iter()
                    .zip(name(list, i))
                    .all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(&b))
            {
                unsafe { out.write_unaligned(luid(list, i)) };
                return 0;
            }
        }
        123
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetBestInterface(dest: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return 87;
    }
    let ip = dest.to_ne_bytes();
    if ip[0] == 127 {
        unsafe { out.write(LOCAL) };
        return 0;
    }
    with_list(|list| {
        let mut gateway = None;
        for i in each(list).filter(|&i| i != LOCAL) {
            let s = &list.slots[i as usize - 1];
            if s.link_up == 0 || s.address == [0; 4] {
                continue;
            }
            let mask = u32::from_ne_bytes(s.mask);
            if mask != 0 && (dest ^ u32::from_ne_bytes(s.address)) & mask == 0 {
                unsafe { out.write(i) };
                return 0;
            }
            if s.router != [0; 4] {
                gateway.get_or_insert(i);
            }
        }
        let Some(i) = gateway else { return 1231 };
        unsafe { out.write(i) };
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNetworkParams(out: *mut Fixed, bytes: *mut u32) -> u32 {
    if bytes.is_null() {
        return 87;
    }
    let size = size_of::<Fixed>() as u32;
    if out.is_null() || unsafe { bytes.read() } < size {
        unsafe { bytes.write(size) };
        return 111;
    }
    with_list(|list| {
        let dns = list
            .slots
            .iter()
            .enumerate()
            .find(|(i, s)| list.active & (1 << i) != 0 && s.link_up != 0 && s.dns != [0; 4])
            .map_or([0; 4], |(_, s)| s.dns);
        unsafe {
            out.write(Fixed {
                host: string(crate::winsock::COMPUTER),
                domain: [0; 132],
                current: ptr::null_mut(),
                dns: address(dns, [0; 4]),
                node: 1,
                scope: [0; 260],
                routing: 0,
                proxy: 0,
                enabled: u32::from(dns != [0; 4]),
            });
            bytes.write(size);
        }
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IpReleaseAddress(adapter: *const c_void) -> u32 {
    if adapter.is_null() { 87 } else { 50 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IpRenewAddress(adapter: *const c_void) -> u32 {
    if adapter.is_null() { 87 } else { 50 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetIfEntry2(row: *mut Row) -> u32 {
    if row.is_null() {
        return 87;
    }
    let key = unsafe { (&raw const (*row).luid).read() };
    let index = if key == 0 { unsafe { (&raw const (*row).index).read() } } else { 0 };
    if key == 0 && index == 0 {
        return 87;
    }
    with_list(|list| {
        let Some(i) = each(list).find(|&i| {
            if key != 0 { luid(list, i) == key } else { i == index }
        }) else {
            return 2;
        };
        unsafe {
            row.write_bytes(0, 1);
            fill_row(list, i, &mut *row);
        }
        0
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ConvertInterfaceGuidToLuid(id: *const Uuid, out: *mut u64) -> u32 {
    if id.is_null() || out.is_null() {
        return 87;
    }
    let id = unsafe { id.read_unaligned() };
    with_list(|list| {
        let Some(i) = each(list).find(|&i| guid(list, i) == id) else {
            return 87;
        };
        unsafe { out.write_unaligned(luid(list, i)) };
        0
    })
}
