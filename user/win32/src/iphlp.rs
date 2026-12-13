//! IP Helper's read-only IPv4 adapter snapshot over the native network owner.
use core::{
    mem::{MaybeUninit, size_of},
};
use deados_abi as abi;
use deados_bindings::iphlpapi::{IpAdapterInfo, IpAddressString};

fn snapshot() -> Result<Option<abi::NetworkInfo>, u32> {
    let mut data = MaybeUninit::<abi::NetworkInfo>::uninit();
    unsafe {
        let result = crate::arch::service(abi::NETWORK_INFO_SERVICE, &[data.as_mut_ptr() as u64]);
        match result {
            0 => Ok(None),
            1 => Ok(Some(data.assume_init())),
            _ => Err(13), // ERROR_INVALID_DATA
        }
    }
}
pub(crate) fn dotted(ip: [u8; 4]) -> [u8; 16] {
    let mut text = [0; 16];
    let mut at = 0;
    for (index, part) in ip.into_iter().enumerate() {
        if index != 0 {
            text[at] = b'.';
            at += 1;
        }
        if part >= 100 {
            text[at] = b'0' + part / 100;
            at += 1;
        }
        if part >= 10 {
            text[at] = b'0' + part / 10 % 10;
            at += 1;
        }
        text[at] = b'0' + part % 10;
        at += 1;
    }
    text
}
fn address(ip: [u8; 4], mask: [u8; 4]) -> IpAddressString {
    IpAddressString {
        next: core::ptr::null_mut(),
        address: dotted(ip),
        mask: dotted(mask),
        context: 0,
    }
}
fn string<const N: usize>(input: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    let n = input.len().min(N - 1);
    out[..n].copy_from_slice(&input[..n]);
    out
}

/// One legacy Ethernet interface, or ERROR_NO_DATA when none is started.
/// Required size is reported on the documented two-call buffer path.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAdaptersInfo(info: *mut IpAdapterInfo, bytes: *mut u32) -> u32 {
    if bytes.is_null() || !bytes.is_aligned() {
        return 87;
    }
    let data = match snapshot() {
        Ok(Some(data)) => data,
        Ok(None) => return 232,
        Err(error) => return error,
    };
    let required = size_of::<IpAdapterInfo>() as u32;
    if info.is_null() || unsafe { bytes.read() } < required {
        unsafe {
            bytes.write(required);
        }
        return 111;
    }
    if !info.is_aligned() {
        return 87;
    }
    let mut mac = [0; 8];
    mac[..6].copy_from_slice(&data.mac);
    let any = [0; 4];
    let (name, description): (&[u8], &[u8]) = match (data.pci_vendor, data.pci_device) {
        (0x8086, 0x1502) => (b"E1000PCH", b"Intel 82579LM Gigabit Network Connection"),
        (0x8086, 0x10d3) => (b"E1000E", b"Intel 82574L Gigabit Network Connection"),
        (0x10ec, 0x8139) | (0, 0) => (b"RTL8139", b"Realtek RTL8139 PCI Ethernet Adapter"),
        _ => (b"Ethernet", b"Ethernet Adapter"),
    };
    let result = IpAdapterInfo {
        next: core::ptr::null_mut(),
        combo_index: 0,
        name: string(name),
        description: string(description),
        address_length: 6,
        address: mac,
        index: 1,
        kind: 6,
        dhcp_enabled: 1,
        current_ip_address: core::ptr::null_mut(),
        ip_address_list: address(data.address, data.mask),
        gateway_list: address(data.router, any),
        dhcp_server: address(
            if data.server == any {
                [255; 4]
            } else {
                data.server
            },
            any,
        ),
        have_wins: 0,
        primary_wins_server: address(any, any),
        secondary_wins_server: address(any, any),
        lease_obtained: data.lease_obtained,
        lease_expires: data.lease_expires,
    };
    unsafe {
        info.write(result);
        bytes.write(required);
    }
    0
}

/// Native DeadOS diagnostics, intentionally not a Windows IP Helper API.
/// Sized separately from NetworkInfo so existing snapshots remain ABI-compatible.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeadosQueryNetworkDiagnostics(
    data: *mut abi::NetworkDiagnostics,
    bytes: u32,
) -> u32 {
    if data.is_null()
        || !data.is_aligned()
        || (bytes != size_of::<abi::NetworkDiagnostics>() as u32
            && bytes != size_of::<abi::NetworkDiagnosticsV2>() as u32
            && bytes != size_of::<abi::NetworkDiagnosticsV3>() as u32)
    {
        return 87;
    }
    let result = unsafe {
        crate::arch::service(abi::NETWORK_DIAGNOSTICS_SERVICE, &[data as u64, u64::from(bytes)])
    };
    match result {
        0 => 232,
        1 => 0,
        _ => 13,
    }
}

// The native network service provides snapshots only. No pending IO
// may be reported until a request can actually be completed or cancelled.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NotifyAddrChange(
    handle: *mut crate::Handle,
    overlapped: *mut core::ffi::c_void,
) -> u32 {
    if handle.is_null() != overlapped.is_null() {
        return 87;
    }
    50
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CancelIPChangeNotify(_request: *mut core::ffi::c_void) -> i32 {
    0
}

// Report a disconnected installation without inventing Ethernet data.
// A live adapter needs a full linked IP_ADAPTER_ADDRESSES record.
fn no_interfaces() -> u32 {
    match snapshot() {
        Ok(None) => 232,
        Ok(Some(_)) => 50,
        Err(error) => error,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAdaptersAddresses(
    family: u32,
    _flags: u32,
    reserved: *mut core::ffi::c_void,
    _adapters: *mut core::ffi::c_void,
    bytes: *mut u32,
) -> u32 {
    if !matches!(family, 0 | 2 | 23) || !reserved.is_null() || bytes.is_null() {
        return 87;
    }
    no_interfaces()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetInterfaceInfo(
    _table: *mut core::ffi::c_void,
    bytes: *mut u32,
) -> u32 {
    if bytes.is_null() {
        return 87;
    }
    no_interfaces()
}
