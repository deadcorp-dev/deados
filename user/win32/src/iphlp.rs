//! IP Helper's read-only IPv4 adapter snapshot over the native network owner.
mod addresses;
mod interfaces;
use core::mem::size_of;
use deados_abi as abi;
use deados_bindings::iphlpapi::{IpAdapterInfo, IpAddressString};

fn snapshot() -> Result<Option<abi::NetworkList>, u32> {
    let mut list = abi::NetworkList::default();
    let result = unsafe {
        crate::arch::service(
            abi::NETWORK_LIST_SERVICE,
            &[(&raw mut list) as u64, size_of::<abi::NetworkList>() as u64],
        )
    };
    if result != 1 || list.active >> abi::NETWORK_LIMIT != 0 {
        return Err(13);
    }
    Ok((list.active != 0).then_some(list))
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

/// Return a linked list in the caller buffer, or ERROR_NO_DATA if empty.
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
    unsafe { write_adapters(info, bytes, &data) }
}

unsafe fn write_adapters(
    info: *mut IpAdapterInfo,
    bytes: *mut u32,
    list: &abi::NetworkList,
) -> u32 {
    let count = list.active.count_ones();
    let required = size_of::<IpAdapterInfo>() as u32 * count;
    if info.is_null() || unsafe { bytes.read() } < required {
        unsafe {
            bytes.write(required);
        }
        return 111;
    }
    if !info.is_aligned() {
        return 87;
    }
    let mut written = 0;
    for (i, data) in list.slots.iter().enumerate() {
        if list.active & (1 << i) == 0 {
            continue;
        }
        let mut entry = adapter(data, (i + 1) as u32);
        // Only link records in the final caller buffer, never a stack copy.
        let dest = unsafe { info.add(written) };
        written += 1;
        if written < count as usize {
            entry.next = unsafe { dest.add(1) };
        }
        unsafe { dest.write(entry) };
    }
    unsafe { bytes.write(required) };
    0
}

fn wireless(data: &abi::NetworkInfo) -> bool {
    (data.pci_vendor, data.pci_device) == (0x8086, 0x4238)
}

fn adapter(data: &abi::NetworkInfo, index: u32) -> IpAdapterInfo {
    let mut mac = [0; 8];
    mac[..6].copy_from_slice(&data.mac);
    let any = [0; 4];
    let (name, description): (&[u8], &[u8]) = match (data.pci_vendor, data.pci_device) {
        (0x8086, 0x4238) => (b"IWL6300", b"Intel Centrino Ultimate-N 6300"),
        (0x8086, 0x1502) => (b"E1000PCH", b"Intel 82579LM Gigabit Network Connection"),
        (0x8086, 0x10d3) => (b"E1000E", b"Intel 82574L Gigabit Network Connection"),
        (0, 0) if data.reserved == abi::NETWORK_USB_ECM => (b"USBECM", b"USB CDC Ethernet Adapter"),
        (0x10ec, 0x8139) | (0, 0) => (b"RTL8139", b"Realtek RTL8139 PCI Ethernet Adapter"),
        _ => (b"Ethernet", b"Ethernet Adapter"),
    };
    let mut identifier = string::<260>(name);
    // Keep the original first adapter name. Slots never move on link loss.
    if index > 1 {
        identifier[name.len()] = b'-';
        identifier[name.len() + 1] = b'0' + index as u8;
    }
    IpAdapterInfo {
        next: core::ptr::null_mut(),
        combo_index: 0,
        name: identifier,
        description: string(description),
        address_length: 6,
        address: mac,
        index,
        kind: if wireless(data) { 71 } else { 6 },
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
    }
}

/// Private lab image only. The kernel checks the exact output range.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn DeadosLabRead(op: u32, cursor: u64, output: *mut u8, size: u32) -> u64 {
    if !matches!(u64::from(op), abi::LAB_LOG | abi::LAB_SCREEN | abi::LAB_DISPLAY_COPY | abi::LAB_RENDER_SCENE) {
        return u64::MAX;
    }
    unsafe {
        crate::arch::service(abi::LAB_SERVICE, &[u64::from(op), cursor, output as u64, u64::from(size)])
    }
}

/// Lab reports, exact-name lookups and one WPA2 exchange accept buffers. No register values,
/// executable data or firmware addresses are accepted from userspace.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn DeadosWlanLab(action: u32, report: *mut abi::WlanLabReport, bytes: u32) -> u32 {
    if action == abi::WLAN_LAB_REPORT {
        let valid = bytes == size_of::<abi::WlanLabReport>() as u32
            || bytes == size_of::<abi::WlanLabReportV2>() as u32
            || bytes == size_of::<abi::WlanLabReportV3>() as u32
            || bytes == size_of::<abi::WlanLabReportV4>() as u32;
        if report.is_null() || !report.is_aligned() || !valid {
            return 87;
        }
    } else if action == abi::WLAN_LAB_DHCP {
        if report.is_null() || !report.is_aligned() || bytes != size_of::<abi::WlanDhcp>() as u32 {
            return 87;
        }
    } else if (abi::WIFI_LIST..=abi::WIFI_AUTO).contains(&action) {
        let expected = match action {
            abi::WIFI_LIST => size_of::<abi::WifiList>(),
            abi::WIFI_IMPORT | abi::WIFI_EXPORT => abi::WIFI_FILE_BYTES,
            abi::WIFI_REMEMBER => size_of::<abi::WifiJoin>(),
            abi::WIFI_REJOIN | abi::WIFI_FORGET => size_of::<abi::WlanName>(),
            abi::WIFI_AUTO => 0,
            _ => return 87,
        };
        if bytes as usize != expected || report.is_null() != (expected == 0)
            || (action == abi::WIFI_REMEMBER && !report.is_aligned()) {
            return 87;
        }
    } else if action == abi::WIFI_JOIN {
        if report.is_null() || !report.is_aligned() || bytes != size_of::<abi::WifiJoin>() as u32 {
            return 87;
        }
    } else if matches!(action, abi::WLAN_LAB_LINK_STATUS | abi::WIFI_STATUS) {
        if report.is_null() || !report.is_aligned() || bytes != size_of::<abi::WlanLink>() as u32 {
            return 87;
        }
    } else if matches!(action, abi::WLAN_LAB_DISCONNECT | abi::WIFI_SCAN | abi::WIFI_LEAVE) {
        if !report.is_null() || bytes != 0 { return 87; }
    } else if matches!(action, abi::WLAN_LAB_WPA2_2G | abi::WLAN_LAB_CONNECT_2G) {
        if report.is_null() || !report.is_aligned() || bytes != size_of::<abi::WlanHandshake>() as u32 {
            return 87;
        }
    } else if (abi::WLAN_LAB_FIND_2G..=abi::WLAN_LAB_EAPOL_2G).contains(&action) {
        if report.is_null() || !report.is_aligned() || bytes != size_of::<abi::WlanLookup>() as u32 {
            return 87;
        }
    } else if action > abi::WLAN_LAB_LISTEN_5G || !report.is_null() || bytes != 0 {
        return 87;
    }
    unsafe {
        crate::arch::service(abi::WLAN_LAB_SERVICE, &[u64::from(action), report as u64, u64::from(bytes)]) as u32
    }
}

/// One-based inventory slot. Only the diagnostic already authorized by
/// the boot entry may be resumed. Inventory reads never invoke this path.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn DeadosResumeWlan(slot: u32) -> u32 {
    if slot == 0 || slot as usize > abi::WLAN_LIMIT {
        return 87;
    }
    unsafe { crate::arch::service(abi::WLAN_RESUME_SERVICE, &[u64::from(slot)]) as u32 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeadosQueryWlanInventory(
    data: *mut abi::WlanInventory,
    bytes: u32,
) -> u32 {
    if data.is_null() || !data.is_aligned() || (bytes != size_of::<abi::WlanInventory>() as u32
        && bytes != size_of::<abi::WlanInventoryV2>() as u32
        && bytes != size_of::<abi::WlanInventoryV3>() as u32
        && bytes != size_of::<abi::WlanInventoryV4>() as u32
        && bytes != size_of::<abi::WlanInventoryV5>() as u32
        && bytes != size_of::<abi::WlanInventoryV6>() as u32)
    {
        return 87;
    }
    let result = unsafe {
        crate::arch::service(
            abi::WLAN_INVENTORY_SERVICE,
            &[data as u64, u64::from(bytes)],
        )
    };
    if result == 1 { 0 } else { 13 }
}

/// Native DeadOS diagnostics, intentionally not a Windows IP Helper API.
/// Sized separately from NetworkInfo so existing snapshots remain ABI-compatible.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeadosQueryNetworkDiagnostics(
    data: *mut abi::NetworkDiagnostics,
    bytes: u32,
) -> u32 {
    unsafe { query_diagnostics(abi::NETWORK_DIAGNOSTICS_SERVICE, 0, data, bytes) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeadosQueryAdapterDiagnostics(
    index: u32,
    data: *mut abi::NetworkDiagnostics,
    bytes: u32,
) -> u32 {
    if !(1..=abi::NETWORK_LIMIT as u32).contains(&index) {
        return 87;
    }
    unsafe { query_diagnostics(abi::ADAPTER_DIAGNOSTICS_SERVICE, index, data, bytes) }
}

unsafe fn query_diagnostics(
    service: u64,
    index: u32,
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
        crate::arch::service(service, &[data as u64, u64::from(bytes), u64::from(index)])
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

// GetInterfaceInfo still requires the separate IP_INTERFACE_INFO layout.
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
    flags: u32,
    reserved: *mut core::ffi::c_void,
    adapters: *mut deados_bindings::iphlpapi::IpAdapterAddresses,
    bytes: *mut u32,
) -> u32 {
    if !matches!(family, 0 | 2 | 23) || !reserved.is_null() || bytes.is_null() {
        return 87;
    }
    let list = match snapshot() {
        Ok(Some(list)) if family != 23 => list,
        Ok(_) => return 232,
        Err(error) => return error,
    };
    unsafe { addresses::write(&list, flags, adapters, bytes) }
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn if_nametoindex(name: *const u8) -> u32 {
    if name.is_null() {
        return 0;
    }
    let Ok(Some(list)) = snapshot() else {
        return 0;
    };
    for (i, data) in list.slots.iter().enumerate() {
        if list.active & (1 << i) != 0 {
            let entry = adapter(data, (i + 1) as u32);
            for (j, &expected) in entry.name.iter().enumerate() {
                if unsafe { name.add(j).read() } != expected {
                    break;
                }
                if expected == 0 {
                    return entry.index;
                }
            }
        }
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsNetworkAlive(flags: *mut u32) -> i32 {
    if flags.is_null() {
        unsafe { crate::SetLastError(87) };
        return 0;
    }
    let list = match snapshot() {
        Ok(v) => v.unwrap_or_default(),
        Err(e) => {
            unsafe { crate::SetLastError(e) };
            return 0;
        }
    };
    let connected = list
        .slots
        .iter()
        .enumerate()
        .any(|(i, a)| list.active & (1 << i) != 0 && a.link_up != 0);
    unsafe {
        flags.write(u32::from(connected));
        crate::SetLastError(0)
    }
    i32::from(connected)
}

#[repr(C)]
pub struct DhcpParams {
    count: u32,
    params: *mut core::ffi::c_void,
}
const _: () = {
    assert!(size_of::<DhcpParams>() == 2 * size_of::<usize>());
    assert!(core::mem::offset_of!(DhcpParams, params) == size_of::<usize>());
};
// Kernel leases do not expose DHCP option requests to user mode.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DhcpCApiInitialize(version: *mut u32) -> u32 {
    if version.is_null() { 87 } else { 50 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DhcpRequestParams(
    _flags: u32,
    _reserved: usize,
    _adapter: *mut u16,
    _class: usize,
    _send: DhcpParams,
    _receive: DhcpParams,
    _buffer: *mut u8,
    _size: *mut u32,
    _request: *mut u16,
) -> u32 {
    50
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetExtendedTcpTable(
    table: *mut core::ffi::c_void,
    size: *mut u32,
    order: i32,
    family: u32,
    class: u32,
    reserved: u32,
) -> u32 {
    if size.is_null() || !matches!(family, 2 | 23) || class > 8 || reserved != 0 {
        return 87;
    }
    if family != 2 || !(3..=5).contains(&class) {
        return 50;
    }
    use deados_bindings::iphlpapi::TcpRowOwnerPid;
    let mut rows = [abi::TcpEndpoint::default(); abi::TCP_ENDPOINTS];
    let count = unsafe {
        crate::arch::service(
            abi::TCP_SERVICE,
            &[
                abi::TCP_SNAPSHOT,
                rows.as_mut_ptr() as u64,
                core::mem::size_of_val(&rows) as u64,
            ],
        )
    };
    if count > rows.len() as u64 {
        return 13;
    }
    let mut used = 0;
    for i in 0..count as usize {
        let listener = rows[i].state == 2;
        if class == 5 || (class == 3) == listener {
            rows[used] = rows[i];
            used += 1;
        }
    }
    // SIZEOF_TCPTABLE_OWNER_PID includes alignment space after the
    // rows. On build 26100 both ABIs report eight extra bytes.
    let needed = (4 + used * size_of::<TcpRowOwnerPid>() + 8) as u32;
    let available = unsafe { size.read_unaligned() };
    unsafe { size.write_unaligned(needed) };
    if table.is_null() || available < needed {
        return 122;
    }
    let rows = &mut rows[..used];
    if order != 0 {
        rows.sort_unstable_by_key(|r| (r.local, r.local_port, r.remote, r.remote_port));
    }
    let header = table.cast::<u32>();
    unsafe { header.write_unaligned(used as u32) };
    let dst = unsafe { header.add(1).cast::<TcpRowOwnerPid>() };
    for (i, row) in rows.iter().enumerate() {
        let output = TcpRowOwnerPid {
            state: row.state,
            local_addr: u32::from_ne_bytes(row.local),
            local_port: u32::from(row.local_port.to_be()),
            remote_addr: u32::from_ne_bytes(row.remote),
            remote_port: u32::from(row.remote_port.to_be()),
            owning_pid: row.owner,
        };
        unsafe { dst.add(i).write_unaligned(output) };
    }
    0
}

// Like NotifyAddrChange, snapshots have no asynchronous change stream.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NotifyIpInterfaceChange(
    family: u16,
    callback: *const core::ffi::c_void,
    _: *mut core::ffi::c_void,
    _: u8,
    handle: *mut crate::Handle,
) -> u32 {
    if !matches!(family, 0 | 2 | 23) || callback.is_null() || handle.is_null() {
        return 87;
    }
    50
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CancelMibChangeNotify2(handle: crate::Handle) -> u32 {
    if handle == 0 { 87 } else { 6 }
}

pub(crate) fn has_default_route() -> Result<bool, u32> {
    Ok(snapshot()?.is_some_and(|list| {
        list.slots.iter().enumerate().any(|(i, a)| {
            list.active & (1 << i) != 0
                && a.link_up != 0
                && a.address != [0; 4]
                && a.router != [0; 4]
        })
    }))
}
