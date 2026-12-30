//! IP Helper adapter records on an IPv4-connected system.
#![no_std]
#![no_main]

use core::ptr::null_mut;
use win32::{
    ExitProcess, GetProcessHeap, HeapAlloc, HeapFree,
    iphlpapi::{GetAdaptersAddresses, IpAdapterAddresses},
    ws2_32::SockAddrIn,
};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let heap = GetProcessHeap();
        let mut bytes = 0;
        check(
            GetAdaptersAddresses(9999, 0, null_mut(), null_mut(), &mut bytes) == 87,
            1,
        );
        for (family, flags) in [
            (0, 0x10),
            (0, 0x27),
            (0, 0x2e),
            (0, 0xf),
            (0, 0),
            (2, 0x9e),
            (2, 0),
        ] {
            bytes = 0;
            check(
                GetAdaptersAddresses(family, flags, null_mut(), null_mut(), &mut bytes) == 111,
                2,
            );
            let length = bytes as usize;
            check(length >= size_of::<IpAdapterAddresses>(), 3);
            let out = HeapAlloc(heap, 0, length + 8);
            check(!out.is_null(), 4);
            out.cast::<u8>().write_bytes(0xa5, length + 8);
            bytes = 1;
            check(
                GetAdaptersAddresses(family, flags, null_mut(), out.cast(), &mut bytes) == 111,
                5,
            );
            check(
                bytes as usize == length && out.cast::<u8>().read() == 0xa5,
                6,
            );
            check(
                GetAdaptersAddresses(family, flags, null_mut(), out.cast(), &mut bytes) == 0,
                7,
            );
            let inside = |p: usize, n: usize| p >= out as usize && p <= out as usize + length - n;
            let mut item = out.cast::<IpAdapterAddresses>();
            let mut found = false;
            let mut count = 0;
            while !item.is_null() {
                count += 1;
                check(
                    count <= length / size_of::<IpAdapterAddresses>()
                        && inside(item as usize, size_of::<IpAdapterAddresses>()),
                    8,
                );
                let a = &*item;
                check(a.length as usize == size_of::<IpAdapterAddresses>(), 9);
                check(
                    inside(a.name as usize, 1) && inside(a.description as usize, 2),
                    10,
                );
                check(flags & 0x20 != 0 || inside(a.friendly_name as usize, 2), 11);
                check(flags & 8 == 0 || a.dns_server.is_null(), 12);
                check(flags & 1 == 0 || a.unicast.is_null(), 13);
                check(flags & 0x10 != 0 || a.prefix.is_null(), 14);
                check(flags & 0x80 != 0 || a.gateway.is_null(), 15);
                for mut node in [a.dns_server, a.gateway] {
                    let mut nodes = 0;
                    while !node.is_null() {
                        nodes += 1;
                        check(
                            nodes <= length / 24
                                && inside(
                                    node as usize,
                                    size_of::<win32::iphlpapi::AdapterAddress>(),
                                ),
                            23,
                        );
                        let addr = &(*node).socket;
                        check(
                            matches!(addr.length, 16 | 28)
                                && inside(addr.address as usize, addr.length as usize),
                            24,
                        );
                        node = (*node).next;
                    }
                }
                let mut prefix = a.prefix;
                let mut prefixes = 0;
                while !prefix.is_null() {
                    prefixes += 1;
                    check(
                        prefixes <= length / 24
                            && inside(prefix as usize, size_of::<win32::iphlpapi::AdapterPrefix>()),
                        25,
                    );
                    let entry = &*prefix;
                    check(
                        matches!(entry.socket.length, 16 | 28)
                            && inside(entry.socket.address as usize, entry.socket.length as usize),
                        26,
                    );
                    check(
                        entry.prefix_length <= if entry.socket.length == 16 { 32 } else { 128 },
                        27,
                    );
                    prefix = entry.next;
                }
                if family == 2 && !a.unicast.is_null() {
                    check(
                        inside(
                            a.unicast as usize,
                            size_of::<win32::iphlpapi::UnicastAddress>(),
                        ),
                        16,
                    );
                    let u = &*a.unicast;
                    check(
                        u.socket.length == 16 && inside(u.socket.address as usize, 16),
                        17,
                    );
                    check(
                        (*u.socket.address.cast::<SockAddrIn>()).family == 2
                            && u.prefix_length <= 32,
                        18,
                    );
                    if a.kind != 24 && a.status == 1 {
                        check(a.index != 0 && a.luid != 0 && a.flags & 0x80 != 0, 19);
                        check(flags & 0x10 == 0 || prefixes != 0, 28);
                        found = true;
                    }
                }
                item = a.next;
            }
            check(count != 0 && (family != 2 || found), 20);
            check(
                out.byte_add(length).cast::<u64>().read_unaligned() == 0xa5a5a5a5a5a5a5a5,
                21,
            );
            check(HeapFree(heap, 0, out) != 0, 22);
        }
        ExitProcess(0)
    }
}
