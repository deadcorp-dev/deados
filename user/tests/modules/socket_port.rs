//! Loopback UDP port association, packet delivery, suppression and cancellation.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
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
    fn WSARecv(
        socket: usize,
        buffers: *const Buffer,
        count: u32,
        bytes: *mut u32,
        flags: *mut u32,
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
fn receive(s: usize, buf: &Buffer, ov: &mut Overlapped, pending: bool) -> bool {
    unsafe {
        let mut flags = 0;
        let mut done = 0;
        let result = WSARecv(s, buf, 1, &mut done, &mut flags, ov, 0);
        if result != 0 {
            let code = WSAGetLastError() as u32;
            require(code == 997, 2000 + code);
        } else {
            require(!pending && done == 3, 15);
        }
        result == 0
    }
}
fn expect(port: Handle, ov: *mut Overlapped, error: u32) {
    unsafe {
        let mut bytes = 0;
        let mut key = 0;
        let mut got = null_mut();
        let ok = GetQueuedCompletionStatus(
            port,
            &mut bytes,
            &mut key,
            &mut got,
            if ov.is_null() { 0 } else { 3000 },
        );
        let status = if ok == 0 { GetLastError() } else { 0 };
        require(error == status, 3000 + status);
        require(got == ov, 16);
        if !got.is_null() {
            require(key == KEY, 17);
            require(bytes == if error == 0 { 3 } else { 0 }, 18);
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut data = core::mem::zeroed();
        require(WSAStartup(0x202, &mut data) == 0, 1);
        let rx = socket(2, 2, 17);
        let tx = socket(2, 2, 17);
        require(rx != usize::MAX && tx != usize::MAX, 2);
        let mut addr = SockAddrIn {
            family: 2,
            ip: u32::from_ne_bytes([127, 0, 0, 1]),
            ..Default::default()
        };
        let mut len = 16;
        require(
            bind(rx, &addr, 16) == 0 && getsockname(rx, &mut addr, &mut len) == 0,
            3,
        );
        let port = CreateIoCompletionPort(usize::MAX, null_mut(), 0, 1);
        require(!port.is_null(), 4);
        require(
            CreateIoCompletionPort(rx, port, KEY, 0) == port,
            1000 + GetLastError(),
        );
        require(
            CreateIoCompletionPort(rx, port, 0, 0).is_null() && GetLastError() == 87,
            5,
        );
        let mut duplicate = null_mut();
        let process = usize::MAX as Handle;
        require(
            DuplicateHandle(process, port, process, &mut duplicate, 0, 0, 2) != 0,
            19,
        );
        require(CloseHandle(port) != 0, 20);
        let port = duplicate;
        // Skipping the file object's event must preserve explicit events
        // and completion packets, including for synchronous success.
        require(SetFileCompletionNotificationModes(rx, 2) != 0, 26);
        let send = || require(sendto(tx, b"abc".as_ptr(), 3, 0, &addr, 16) == 3, 6);
        let mut dest = [0; 3];
        let buf = Buffer {
            size: 3,
            data: dest.as_mut_ptr(),
        };
        let mut ov = Overlapped::default();
        receive(rx, &buf, &mut ov, true);
        expect(port, null_mut(), 258);
        send();
        expect(port, &mut ov, 0);
        require(&dest == b"abc", 7);
        let event = CreateEventW(null(), 1, 0, null());
        require(!event.is_null(), 8);
        for suppress in [false, true] {
            dest.fill(0);
            ov = Overlapped::default();
            ov.event = (event as usize | usize::from(suppress)) as Handle;
            send();
            receive(rx, &buf, &mut ov, false);
            require(WaitForSingleObject(event, 3000) == 0 && &dest == b"abc", 9);
            if !suppress {
                expect(port, &mut ov, 0);
            }
            expect(port, null_mut(), 258);
            require(ResetEvent(event) != 0, 10);
        }
        require(SetFileCompletionNotificationModes(rx, 1) != 0, 27);
        require(SetFileCompletionNotificationModes(rx, 2) != 0, 28);
        for pending in [false, true] {
            dest.fill(0);
            ov = Overlapped::default();
            ov.event = event;
            if !pending {
                send();
            }
            let inline = receive(rx, &buf, &mut ov, pending);
            if pending {
                send();
            }
            require(WaitForSingleObject(event, 3000) == 0 && &dest == b"abc", 29);
            if !inline {
                expect(port, &mut ov, 0);
            }
            expect(port, null_mut(), 258);
            require(ResetEvent(event) != 0, 30);
        }
        require(CloseHandle(event) != 0, 11);
        ov = Overlapped::default();
        receive(rx, &buf, &mut ov, true);
        require(closesocket(rx) == 0, 12);
        expect(port, &mut ov, 995);
        expect(port, null_mut(), 258);
        require(closesocket(tx) == 0 && CloseHandle(port) != 0, 13);
        // An association owns the port even after the caller drops the
        // original handle. Closing the socket must free that last reference.
        for _ in 0..132 {
            let temporary = socket(2, 2, 17);
            require(temporary != usize::MAX, 21);
            let attached = CreateIoCompletionPort(temporary, null_mut(), KEY, 0);
            require(!attached.is_null(), 22);
            require(
                CloseHandle(attached) != 0 && closesocket(temporary) == 0,
                23,
            );
        }
        let last = socket(2, 2, 17);
        require(SetFileCompletionNotificationModes(last, 2) != 0, 31);
        addr.port = 0;
        require(bind(last, &addr, 16) == 0, 24);
        let port = CreateIoCompletionPort(last, null_mut(), KEY, 0);
        require(!port.is_null(), 25);
        ov = Overlapped::default();
        receive(last, &buf, &mut ov, true);
        require(WSACleanup() == 0, 14);
        expect(port, &mut ov, 995);
        require(CloseHandle(port) != 0, 26);
        ExitProcess(0)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
