//! A zero TCP send buffer still permits a nonempty transfer.
#![no_std]
#![no_main]

use core::ptr::null_mut;
use win32::{ws2_32::*, *};

const SOL_SOCKET: i32 = 0xffff;
const SO_SNDBUF: i32 = 0x1001;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn set(id: usize, n: i32) -> bool {
    unsafe { setsockopt(id, SOL_SOCKET, SO_SNDBUF, (&raw const n).cast(), 4) == 0 }
}

fn get(id: usize) -> i32 {
    let mut value = -1i32;
    let mut len = 4;
    unsafe {
        require(
            getsockopt(id, SOL_SOCKET, SO_SNDBUF, (&raw mut value).cast(), &mut len) == 0
                && len == 4,
            20,
        );
    }
    value
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut data = core::mem::zeroed();
        require(WSAStartup(0x202, &mut data) == 0, 1);
        let listener = socket(2, 1, 6);
        let client = socket(2, 1, 6);
        require(listener != usize::MAX && client != usize::MAX, 2);
        require(set(client, 0) && get(client) == 0, 3);
        require(get(listener) > 0 && set(listener, 0), 4);
        let mut addr = SockAddrIn {
            family: 2,
            ip: u32::from_ne_bytes([127, 0, 0, 1]),
            ..Default::default()
        };
        let mut len = 16;
        require(bind(listener, &addr, len) == 0, 5);
        require(getsockname(listener, &mut addr, &mut len) == 0, 6);
        require(listen(listener, 1) == 0, 7);
        require(connect(client, &addr, len) == 0, 8);
        let peer = accept(listener, null_mut(), null_mut());
        require(peer != usize::MAX, 9);
        require(get(client) == 0 && get(peer) == 0, 10);
        require(send(client, b"abc".as_ptr(), 3, 0) == 3, 11);
        let mut bytes = [0; 3];
        require(
            recv(peer, bytes.as_mut_ptr(), 3, 0) == 3 && &bytes == b"abc",
            12,
        );
        require(set(client, 8192) && get(client) == 8192, 13);
        require(set(client, 0) && get(client) == 0, 14);
        for id in [client, peer, listener] {
            require(closesocket(id) == 0, 15);
        }
        require(WSACleanup() == 0, 16);
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
