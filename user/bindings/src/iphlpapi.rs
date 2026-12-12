//! IPv4 IP Helper declarations from the public SDK (iptypes.h, iphlpapi.h).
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
#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetAdaptersInfo(info: *mut IpAdapterInfo, bytes: *mut u32) -> u32;
}
