//! TCP keep-alive state before and after connect, listener inheritance and UDP rejection.
#![no_std]
#![no_main]

use core::ptr::null_mut;
use win32::{ws2_32::*, *};

const SOL_SOCKET: i32 = 0xffff;
const SO_KEEPALIVE: i32 = 8;
const SIO_KEEPALIVE_VALS: u32 = 0x9800_0004;
const TCP_KEEPIDLE: i32 = 3;
const TCP_KEEPINTVL: i32 = 17;

#[cfg_attr(
    target_arch = "x86",
    link(name = "ws2_32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(target_arch = "x86_64", link(name = "ws2_32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn WSAIoctl(
        s: usize,
        code: u32,
        input: *const u32,
        length: u32,
        out: *mut u32,
        capacity: u32,
        done: *mut u32,
        ov: usize,
        cb: usize,
    ) -> i32;
}

fn configure(id: usize, values: [u32; 3], length: u32) -> i32 {
    let mut done = 13;
    unsafe {
        let rc = WSAIoctl(
            id,
            SIO_KEEPALIVE_VALS,
            values.as_ptr(),
            length,
            null_mut(),
            0,
            &mut done,
            0,
            0,
        );
        let error = if rc == 0 { 0 } else { WSAGetLastError() };
        require(done == 0, 27);
        error
    }
}

fn timing(id: usize, option: i32) -> u32 {
    let mut value = 0u32;
    let mut size = 4;
    unsafe {
        require(
            getsockopt(id, 6, option, (&raw mut value).cast(), &mut size) == 0 && size == 4,
            28,
        );
    }
    value
}

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn set(id: usize, value: i32) -> i32 {
    unsafe { setsockopt(id, SOL_SOCKET, SO_KEEPALIVE, (&raw const value).cast(), 4) }
}

fn get(id: usize) -> Result<i32, i32> {
    let mut value = [0xcdu8; 4];
    let mut size = 4;
    unsafe {
        if getsockopt(id, SOL_SOCKET, SO_KEEPALIVE, value.as_mut_ptr(), &mut size) != 0 {
            return Err(WSAGetLastError());
        }
    }
    require(size == 1 && value[1..] == [0xcd; 3], 20);
    Ok(i32::from(value[0]))
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut data = core::mem::zeroed();
        require(WSAStartup(0x202, &mut data) == 0, 1);
        let listener = socket(2, 1, 6);
        let client = socket(2, 1, 6);
        require(listener != usize::MAX && client != usize::MAX, 2);
        require(get(listener) == Ok(0), 3);
        require(set(listener, -1) == 0 && get(listener) == Ok(1), 4);
        require(configure(listener, [1, 12345, 4567], 12) == 0, 29);
        require(
            timing(listener, TCP_KEEPIDLE) == 12 && timing(listener, TCP_KEEPINTVL) == 4,
            30,
        );
        let mut addr = SockAddrIn {
            family: 2,
            ip: u32::from_ne_bytes([127, 0, 0, 1]),
            ..Default::default()
        };
        let mut len = 16;
        require(bind(listener, &addr, len) == 0, 5);
        require(getsockname(listener, &mut addr, &mut len) == 0, 6);
        require(listen(listener, 1) == 0 && get(listener) == Ok(1), 7);
        require(connect(client, &addr, len) == 0, 8);
        let peer = accept(listener, null_mut(), null_mut());
        require(peer != usize::MAX, 9);
        require(get(peer) == Ok(1) && get(client) == Ok(0), 10);
        require(
            timing(peer, TCP_KEEPIDLE) == 12 && timing(peer, TCP_KEEPINTVL) == 4,
            31,
        );
        require(set(peer, 0) == 0 && get(peer) == Ok(0), 11);
        require(get(listener) == Ok(1), 12);
        require(set(client, 1) == 0 && get(client) == Ok(1), 13);
        // NT 10 build 26100 consumes only the first byte even with optlen 4.
        require(set(client, 256) == 0 && get(client) == Ok(0), 21);
        let mut flag = 1u8;
        let mut size = 1;
        require(
            setsockopt(client, SOL_SOCKET, SO_KEEPALIVE, &flag, 1) == 0,
            22,
        );
        flag = 0;
        require(
            getsockopt(client, SOL_SOCKET, SO_KEEPALIVE, &mut flag, &mut size) == 0,
            23,
        );
        require(size == 1 && flag == 1, 24);
        size = 0;
        require(
            getsockopt(client, SOL_SOCKET, SO_KEEPALIVE, &mut flag, &mut size) == -1
                && WSAGetLastError() == 10014,
            25,
        );
        require(
            setsockopt(client, SOL_SOCKET, SO_KEEPALIVE, &flag, 0) == -1
                && WSAGetLastError() == 10014,
            26,
        );
        require(
            configure(client, [1, 25000, 3000], 12) == 0 && get(client) == Ok(1),
            32,
        );
        require(
            configure(client, [0, 0, 0], 11) == 10014 && get(client) == Ok(1),
            33,
        );
        require(
            configure(client, [0, 0, 0], 12) == 0 && get(client) == Ok(0),
            34,
        );
        require(
            set(client, 1) == 0
                && timing(client, TCP_KEEPIDLE) == 25
                && timing(client, TCP_KEEPINTVL) == 3,
            35,
        );
        require(
            configure(client, [2, 0, 0], 12) == 0 && get(client) == Ok(0),
            36,
        );
        for id in [client, peer, listener] {
            require(closesocket(id) == 0, 14);
        }
        let udp = socket(2, 2, 17);
        require(udp != usize::MAX, 15);
        require(set(udp, 1) == -1 && WSAGetLastError() == 10042, 16);
        require(get(udp) == Err(10042), 17);
        require(configure(udp, [1, 1000, 1000], 12) == 10045, 37);
        require(closesocket(udp) == 0, 18);
        require(WSACleanup() == 0, 19);
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
