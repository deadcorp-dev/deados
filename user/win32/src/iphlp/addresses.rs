//! IPv4 IP_ADAPTER_ADDRESSES lists over the same snapshot as GetAdaptersInfo.
use super::{adapter, interfaces};
use deados_abi::NetworkList;
use deados_bindings::{
    iphlpapi::{AdapterAddress, AdapterPrefix, IpAdapterAddresses, SocketAddress, UnicastAddress},
    ws2_32::SockAddrIn,
};

const SKIP_UNICAST: u32 = 1;
const SKIP_DNS_SERVER: u32 = 8;
const INCLUDE_PREFIX: u32 = 0x10;
const SKIP_FRIENDLY_NAME: u32 = 0x20;
const INCLUDE_GATEWAYS: u32 = 0x80;

// One allocation in the caller buffer. There are no borrowed kernel pointers,
// and the private backing storage is excluded from each public Length.
#[repr(C)]
struct Record {
    info: IpAdapterAddresses,
    name: [u8; 260],
    description: [u16; 132],
    friendly: [u16; 260],
    suffix: u16,
    unicast: UnicastAddress,
    dns: AdapterAddress,
    gateway: AdapterAddress,
    ip: SockAddrIn,
    dns_ip: SockAddrIn,
    gateway_ip: SockAddrIn,
    server_ip: SockAddrIn,
    prefixes: [AdapterPrefix; 5],
    networks: [SockAddrIn; 5],
}

fn socket(dest: &mut SockAddrIn, ip: [u8; 4]) -> SocketAddress {
    dest.family = 2;
    dest.ip = u32::from_ne_bytes(ip);
    SocketAddress {
        address: (dest as *mut SockAddrIn).cast(),
        length: size_of::<SockAddrIn>() as i32,
    }
}

fn prefixes(r: &mut Record, ip: [u8; 4], mask: [u8; 4]) {
    let host = u32::from_be_bytes(ip);
    let mask = u32::from_be_bytes(mask);
    let nets = [
        (host, 32),
        (host & mask, mask.leading_ones()),
        (host | !mask, 32),
        (0xe0000000, 4), // IPv4 multicast
        (u32::MAX, 32),  // limited broadcast
    ];
    let mut link = &mut r.info.prefix;
    for (i, (node, (network, length))) in r.prefixes.iter_mut().zip(nets).enumerate() {
        if nets[..i].contains(&(network, length)) {
            continue;
        }
        node.length = size_of::<AdapterPrefix>() as u32;
        node.socket = socket(&mut r.networks[i], network.to_be_bytes());
        node.prefix_length = length;
        *link = node;
        link = &mut node.next;
    }
}

fn fill(r: &mut Record, list: &NetworkList, index: u32, flags: u32, now: i64) {
    let a = &mut r.info;
    a.length = size_of::<IpAdapterAddresses>() as u32;
    a.index = index;
    a.luid = interfaces::luid(list, index);
    a.compartment = 1;
    a.connection_type = 1;
    a.mtu = 1500;
    a.flags = 0x80; // IP_ADAPTER_IPV4_ENABLED
    let local = index == interfaces::LOCAL;
    let (ip, mask, lifetime) = if local {
        a.kind = 24;
        a.status = 1;
        r.name[..8].copy_from_slice(b"Loopback");
        interfaces::wide(&mut r.description, b"Software Loopback Interface");
        ([127, 0, 0, 1], [255, 0, 0, 0], u32::MAX)
    } else {
        let data = &list.slots[index as usize - 1];
        let legacy = adapter(data, index);
        a.kind = legacy.kind;
        a.status = if data.link_up != 0 { 1 } else { 2 };
        a.flags |= 4; // IP_ADAPTER_DHCP_ENABLED
        r.name = legacy.name;
        interfaces::wide(&mut r.description, &legacy.description);
        a.physical_address = legacy.address;
        a.physical_address_length = legacy.address_length;
        if data.server != [0; 4] {
            a.dhcpv4_server = socket(&mut r.server_ip, data.server);
        }
        if flags & SKIP_DNS_SERVER == 0 && data.dns != [0; 4] {
            r.dns.length = size_of::<AdapterAddress>() as u32;
            r.dns.socket = socket(&mut r.dns_ip, data.dns);
            a.dns_server = &raw mut r.dns;
        }
        if flags & INCLUDE_GATEWAYS != 0 && data.router != [0; 4] {
            r.gateway.length = size_of::<AdapterAddress>() as u32;
            r.gateway.socket = socket(&mut r.gateway_ip, data.router);
            a.gateway = &raw mut r.gateway;
        }
        let remaining = data
            .lease_expires
            .saturating_sub(now)
            .clamp(0, i64::from(u32::MAX));
        (data.address, data.mask, remaining as u32)
    };
    a.name = r.name.as_mut_ptr();
    a.description = r.description.as_mut_ptr();
    a.dns_suffix = &raw mut r.suffix;
    if flags & SKIP_FRIENDLY_NAME == 0 {
        interfaces::wide(&mut r.friendly, &r.name);
        a.friendly_name = r.friendly.as_mut_ptr();
    }
    if ip == [0; 4] {
        return;
    }
    if flags & SKIP_UNICAST == 0 {
        let u = &mut r.unicast;
        u.length = size_of::<UnicastAddress>() as u32;
        u.socket = socket(&mut r.ip, ip);
        u.prefix_origin = if local { 2 } else { 3 }; // well-known or DHCP
        u.suffix_origin = u.prefix_origin;
        u.dad_state = 4; // preferred
        u.valid_lifetime = lifetime;
        u.preferred_lifetime = lifetime;
        u.lease_lifetime = lifetime;
        u.prefix_length = u32::from_be_bytes(mask).leading_ones() as u8;
        a.unicast = u;
    }
    if flags & INCLUDE_PREFIX != 0 {
        prefixes(r, ip, mask);
    }
}

pub(super) unsafe fn write(
    list: &NetworkList,
    flags: u32,
    output: *mut IpAdapterAddresses,
    bytes: *mut u32,
) -> u32 {
    // The guest has no anycast, multicast membership or WINS lists.
    if flags & !0x1ff != 0 {
        return 50;
    }
    let count = interfaces::each(list).count();
    let required = (size_of::<Record>() * count) as u32;
    if output.is_null() || unsafe { bytes.read_unaligned() } < required {
        unsafe { bytes.write_unaligned(required) };
        return 111;
    }
    let records = output.cast::<Record>();
    if !records.is_aligned() {
        return 87;
    }
    let mut time = crate::FileTime { low: 0, high: 0 };
    unsafe { crate::GetSystemTimeAsFileTime(&mut time) };
    let ticks = (u64::from(time.high) << 32) | u64::from(time.low);
    let now = (ticks / 10_000_000) as i64 - 11_644_473_600;
    // Every record contains only integers and raw pointers. Initialize all
    // absent options and list terminators before linking records in place.
    unsafe { records.write_bytes(0, count) };
    for (i, index) in interfaces::each(list).enumerate() {
        let r = unsafe { &mut *records.add(i) };
        fill(r, list, index, flags, now);
        if i + 1 < count {
            r.info.next = unsafe { records.add(i + 1).cast() };
        }
    }
    0
}
