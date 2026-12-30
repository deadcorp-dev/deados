//! Queued TCP sends span multiple receive windows and retain stream order.
#![no_std]
#![no_main]

use core::ptr::null_mut;
use win32::{ws2_32::*, *};

#[repr(C)]
struct Buffer {
    size: u32,
    data: *mut u8,
}
const _: () = {
    assert!(size_of::<Buffer>() == 2 * size_of::<usize>());
    assert!(core::mem::offset_of!(Buffer, data) == size_of::<usize>());
};
#[cfg_attr(
    target_arch = "x86",
    link(name = "ws2_32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(target_arch = "x86_64", link(name = "ws2_32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn WSASend(
        socket: usize,
        buffers: *const Buffer,
        count: u32,
        bytes: *mut u32,
        flags: u32,
        ov: *mut Overlapped,
        callback: usize,
    ) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CreateIoCompletionPort(file: usize, existing: Handle, key: usize, workers: u32) -> Handle;
    fn SetFileCompletionNotificationModes(file: usize, modes: u8) -> i32;
    fn GetQueuedCompletionStatus(
        port: Handle,
        bytes: *mut u32,
        key: *mut usize,
        ov: *mut *mut Overlapped,
        wait: u32,
    ) -> i32;
}

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
const KEY: usize = 0x11223344aabbccddu64 as usize;
const FIRST: usize = 28852;
const SECOND: usize = 32779;
static HEAD: [u8; 317] = [1; 317];
static BODY: [u8; FIRST - 317] = [2; FIRST - 317];
static TAIL: [u8; SECOND] = [3; SECOND];

fn option(id: usize, name: i32, value: i32) {
    require(
        unsafe { setsockopt(id, 65535, name, (&raw const value).cast(), 4) } == 0,
        4,
    )
}

fn post(id: usize, buffers: &[Buffer], expected: usize, ov: *mut Overlapped) {
    let mut done = 0;
    unsafe {
        let rc = WSASend(
            id,
            buffers.as_ptr(),
            buffers.len() as u32,
            &mut done,
            0,
            ov,
            0,
        );
        if rc == 0 {
            require(done as usize == expected, 10);
        } else {
            require(rc == -1 && WSAGetLastError() == 997, 11);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut data = core::mem::zeroed();
        require(WSAStartup(0x202, &mut data) == 0, 1);
        let listener = socket(2, 1, 6);
        let client = socket(2, 1, 6);
        option(client, 0x1002, 8192);
        let mut addr = SockAddrIn {
            family: 2,
            ip: u32::from_ne_bytes([127, 0, 0, 1]),
            ..Default::default()
        };
        let mut len = 16;
        require(
            bind(listener, &addr, len) == 0 && getsockname(listener, &mut addr, &mut len) == 0,
            2,
        );
        require(
            listen(listener, 1) == 0 && connect(client, &addr, len) == 0,
            3,
        );
        let tx = accept(listener, null_mut(), null_mut());
        require(tx != usize::MAX, 5);
        option(tx, 0x1001, 0);
        option(client, 0x1006, 5000);
        let port = CreateIoCompletionPort(tx, null_mut(), KEY, 1);
        require(
            !port.is_null() && SetFileCompletionNotificationModes(tx, 2) != 0,
            6,
        );
        let buf = |b: &[u8]| Buffer {
            size: b.len() as u32,
            data: b.as_ptr().cast_mut(),
        };
        let mut first = Overlapped::default();
        let mut second = Overlapped::default();
        post(tx, &[buf(&HEAD), buf(&BODY)], FIRST, &raw mut first);
        post(tx, &[buf(&TAIL)], SECOND, &raw mut second);

        let mut offset = 0;
        let mut bytes = [0u8; 1000];
        while offset < FIRST + SECOND {
            let n = recv(client, bytes.as_mut_ptr(), bytes.len() as i32, 0);
            require(n > 0, 12);
            for b in &bytes[..n as usize] {
                require(
                    *b == if offset < HEAD.len() {
                        1
                    } else if offset < FIRST {
                        2
                    } else {
                        3
                    },
                    13,
                );
                offset += 1;
            }
        }
        require(offset == FIRST + SECOND, 14);
        let mut seen = 0;
        let mut key = 0;
        let mut count = 0;
        let mut ov = null_mut();
        for _ in 0..2 {
            require(
                GetQueuedCompletionStatus(port, &mut count, &mut key, &mut ov, 5000) != 0
                    && key == KEY,
                15,
            );
            if ov == &raw mut first {
                require(count as usize == FIRST, 16);
                seen |= 1;
            }
            if ov == &raw mut second {
                require(count as usize == SECOND, 17);
                seen |= 2;
            }
        }
        require(seen == 3, 18);
        // Use a clean, empty receive window, then stop reading. Close while
        // a transmit larger than that window is pending.
        static PAYLOAD: [u8; 512 * 1024] = [70; 512 * 1024];
        let mut outstanding = Overlapped::default();
        let blob = buf(&PAYLOAD);
        let rc = WSASend(tx, &blob, 1, &mut count, 0, &raw mut outstanding, 0);
        require(rc == -1 && WSAGetLastError() == 997, 22);
        require(closesocket(tx) == 0, 23);
        require(
            GetQueuedCompletionStatus(port, &mut count, &mut key, &mut ov, 5000) == 0
                && GetLastError() == 1236,
            24,
        );
        require(outstanding.internal as u32 == 0xc0000241, 26);
        require(
            count > 0 && count < blob.size && outstanding.internal_high == count as usize,
            27,
        );
        require(ov == &raw mut outstanding && key == KEY, 25);
        for id in [client, listener] {
            require(closesocket(id) == 0, 19);
        }
        require(
            GetQueuedCompletionStatus(port, &mut count, &mut key, &mut ov, 0) == 0
                && GetLastError() == 258
                && ov.is_null(),
            20,
        );
        require(CloseHandle(port) != 0 && WSACleanup() == 0, 21);
        ExitProcess(0)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
