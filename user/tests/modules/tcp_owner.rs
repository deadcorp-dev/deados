//! Query only the test's own loopback pair and listener.
#![no_std]
#![no_main]
use core::ptr::null_mut;
use win32::{ws2_32::*, *};

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "iphlpapi",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "iphlpapi", kind = "raw-dylib"))]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        table: *mut u32,
        bytes: *mut u32,
        order: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
}
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn check(class: u32, local: SockAddrIn, remote: SockAddrIn, expected: u8) {
    unsafe {
        let mut size = 0;
        require(
            GetExtendedTcpTable(null_mut(), &mut size, 1, 2, class, 0) == 122 && size >= 4,
            10,
        );
        static mut BUFFER: [u32; 16384] = [0xabab_abab; 16384];
        let words = &mut *(&raw mut BUFFER);
        words[0] = 0xabab_abab;
        let capacity = size_of_val(words) as u32;
        let mut n = 2;
        require(
            GetExtendedTcpTable(words.as_mut_ptr(), &mut n, 1, 2, class, 0) == 122
                && n >= 4
                && words[0] == 0xabab_abab,
            11,
        );
        n = capacity;
        require(
            GetExtendedTcpTable(words.as_mut_ptr(), &mut n, 1, 2, class, 0) == 0,
            12,
        );
        let end = 1 + words[0] as usize * 6;
        require(end < words.len(), 13);
        let mut prior = (0, 0, 0, 0);
        let mut seen = 0;
        for row in words[1..end].chunks_exact(6) {
            let key = (
                u32::from_be(row[1]),
                u16::from_be(row[2] as u16),
                u32::from_be(row[3]),
                u16::from_be(row[4] as u16),
            );
            require(prior <= key, 14);
            prior = key;
            if row[5] != GetCurrentProcessId() || row[1] != local.ip {
                continue;
            }
            if row[2] == u32::from(local.port) {
                if row[0] == 2 {
                    seen |= 1;
                }
                if row[0] == 5 && row[3] == remote.ip && row[4] == u32::from(remote.port) {
                    seen |= 2;
                }
            }
            if row[0] == 5
                && row[2] == u32::from(remote.port)
                && row[3] == local.ip
                && row[4] == u32::from(local.port)
            {
                seen |= 4;
            }
        }
        require(seen == expected, 20 + class);
        require(n == end as u32 * 4 + 8, 30 + class);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut data = core::mem::zeroed();
        require(WSAStartup(0x202, &mut data) == 0, 1);
        let listener = socket(2, 1, 6);
        let client = socket(2, 1, 6);
        require(listener != usize::MAX && client != usize::MAX, 2);
        let mut local = SockAddrIn {
            family: 2,
            ip: u32::from_ne_bytes([127, 0, 0, 1]),
            ..Default::default()
        };
        let mut len = 16;
        require(bind(listener, &local, len) == 0, 3);
        require(getsockname(listener, &mut local, &mut len) == 0, 4);
        require(listen(listener, 1) == 0, 5);
        require(connect(client, &local, len) == 0, 6);
        let server = accept(listener, null_mut(), null_mut());
        require(server != usize::MAX, 7);
        let mut remote = SockAddrIn::default();
        require(getsockname(client, &mut remote, &mut len) == 0, 8);
        check(3, local, remote, 1);
        check(4, local, remote, 6);
        check(5, local, remote, 7);
        require(closesocket(listener) == 0, 40);
        check(5, local, remote, 6);
        require(closesocket(client) == 0 && closesocket(server) == 0, 41);
        require(WSACleanup() == 0, 42);
        ExitProcess(0)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
