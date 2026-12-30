//! IPv4 IP Helper declarations from the public SDK (iptypes.h, iphlpapi.h).

/// MIB_TCPROW_OWNER_PID from tcpmib.h. The low two bytes of each port
/// are in network byte order.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TcpRowOwnerPid {
    pub state: u32,
    pub local_addr: u32,
    pub local_port: u32,
    pub remote_addr: u32,
    pub remote_port: u32,
    pub owning_pid: u32,
}
const _: () = {
    assert!(core::mem::size_of::<TcpRowOwnerPid>() == 24);
    assert!(core::mem::align_of::<TcpRowOwnerPid>() == 4);
    assert!(core::mem::offset_of!(TcpRowOwnerPid, local_port) == 8);
    assert!(core::mem::offset_of!(TcpRowOwnerPid, owning_pid) == 20);
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct IpAddressString {
    pub next: *mut IpAddressString,
    pub address: [u8; 16],
    pub mask: [u8; 16],
    pub context: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct IpAdapterInfo {
    pub next: *mut IpAdapterInfo,
    pub combo_index: u32,
    pub name: [u8; 260],
    pub description: [u8; 132],
    pub address_length: u32,
    pub address: [u8; 8],
    pub index: u32,
    pub kind: u32,
    pub dhcp_enabled: u32,
    pub current_ip_address: *mut IpAddressString,
    pub ip_address_list: IpAddressString,
    pub gateway_list: IpAddressString,
    pub dhcp_server: IpAddressString,
    pub have_wins: i32,
    pub primary_wins_server: IpAddressString,
    pub secondary_wins_server: IpAddressString,
    pub lease_obtained: i64,
    pub lease_expires: i64,
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(core::mem::size_of::<IpAddressString>() == 40);
    assert!(core::mem::size_of::<IpAdapterInfo>() == 648);
    assert!(core::mem::align_of::<IpAdapterInfo>() == 8);
    assert!(core::mem::offset_of!(IpAdapterInfo, name) == 8);
    assert!(core::mem::offset_of!(IpAdapterInfo, current_ip_address) == 424);
    assert!(core::mem::offset_of!(IpAdapterInfo, ip_address_list) == 428);
    assert!(core::mem::offset_of!(IpAdapterInfo, lease_obtained) == 632);
};
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::size_of::<IpAddressString>() == 48);
    assert!(core::mem::size_of::<IpAdapterInfo>() == 704);
    assert!(core::mem::align_of::<IpAdapterInfo>() == 8);
    assert!(core::mem::offset_of!(IpAdapterInfo, name) == 12);
    assert!(core::mem::offset_of!(IpAdapterInfo, current_ip_address) == 432);
    assert!(core::mem::offset_of!(IpAdapterInfo, ip_address_list) == 440);
    assert!(core::mem::offset_of!(IpAdapterInfo, lease_obtained) == 688);
};
// iptypes.h uses a ULONGLONG union for the first two ULONGs of each
// list node, including on I386. The address itself is a SOCKADDR pointer.
#[repr(C)]
pub struct SocketAddress {
    pub address: *mut core::ffi::c_void,
    pub length: i32,
}

#[repr(C, align(8))]
pub struct AdapterAddress {
    pub length: u32,
    pub flags: u32,
    pub next: *mut Self,
    pub socket: SocketAddress,
}

#[repr(C, align(8))]
pub struct UnicastAddress {
    pub length: u32,
    pub flags: u32,
    pub next: *mut Self,
    pub socket: SocketAddress,
    pub prefix_origin: u32,
    pub suffix_origin: u32,
    pub dad_state: u32,
    pub valid_lifetime: u32,
    pub preferred_lifetime: u32,
    pub lease_lifetime: u32,
    pub prefix_length: u8,
}

#[repr(C, align(8))]
pub struct AdapterPrefix {
    pub length: u32,
    pub flags: u32,
    pub next: *mut Self,
    pub socket: SocketAddress,
    pub prefix_length: u32,
}

#[repr(C, align(8))]
pub struct IpAdapterAddresses {
    pub length: u32,
    pub index: u32,
    pub next: *mut Self,
    pub name: *mut u8,
    pub unicast: *mut UnicastAddress,
    pub anycast: *mut AdapterAddress,
    pub multicast: *mut AdapterAddress,
    pub dns_server: *mut AdapterAddress,
    pub dns_suffix: *mut u16,
    pub description: *mut u16,
    pub friendly_name: *mut u16,
    pub physical_address: [u8; 8],
    pub physical_address_length: u32,
    pub flags: u32,
    pub mtu: u32,
    pub kind: u32,
    pub status: u32,
    pub ipv6_index: u32,
    pub zones: [u32; 16],
    pub prefix: *mut AdapterPrefix,
    pub transmit_speed: u64,
    pub receive_speed: u64,
    pub wins_server: *mut AdapterAddress,
    pub gateway: *mut AdapterAddress,
    pub ipv4_metric: u32,
    pub ipv6_metric: u32,
    pub luid: u64,
    pub dhcpv4_server: SocketAddress,
    pub compartment: u32,
    pub network_guid: crate::rpcrt4::Uuid,
    pub connection_type: u32,
    pub tunnel_type: u32,
    pub dhcpv6_server: SocketAddress,
    pub dhcpv6_duid: [u8; 130],
    pub dhcpv6_duid_length: u32,
    pub dhcpv6_iaid: u32,
    pub first_dns_suffix: *mut core::ffi::c_void,
}

const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    let x64 = size_of::<usize>() == 8;
    assert!(size_of::<SocketAddress>() == if x64 { 16 } else { 8 });
    assert!(size_of::<AdapterAddress>() == if x64 { 32 } else { 24 });
    assert!(size_of::<AdapterPrefix>() == if x64 { 40 } else { 24 });
    assert!(size_of::<UnicastAddress>() == if x64 { 64 } else { 48 });
    assert!(offset_of!(UnicastAddress, prefix_length) == if x64 { 56 } else { 44 });
    assert!(align_of::<IpAdapterAddresses>() == 8);
    assert!(size_of::<IpAdapterAddresses>() == if x64 { 448 } else { 376 });
    assert!(offset_of!(IpAdapterAddresses, unicast) == if x64 { 24 } else { 16 });
    assert!(offset_of!(IpAdapterAddresses, prefix) == if x64 { 176 } else { 140 });
    assert!(offset_of!(IpAdapterAddresses, luid) == if x64 { 224 } else { 176 });
    assert!(offset_of!(IpAdapterAddresses, first_dns_suffix) == if x64 { 440 } else { 368 });
};

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetAdaptersAddresses(
        family: u32,
        flags: u32,
        reserved: *mut core::ffi::c_void,
        adapters: *mut IpAdapterAddresses,
        bytes: *mut u32,
    ) -> u32;
    pub fn GetAdaptersInfo(info: *mut IpAdapterInfo, bytes: *mut u32) -> u32;
}
