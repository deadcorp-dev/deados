//! Check named pipe isolation, independent completion queues and reuse.
//! Exit codes identify the operation (hundreds) and the zero-based slot.
#![no_std]
#![no_main]
use core::ffi::c_void;

type Handle = usize;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn CloseHandle(h: Handle) -> i32;
    fn DuplicateHandle(
        source: Handle,
        h: Handle,
        target: Handle,
        out: *mut Handle,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn CreateIoCompletionPort(file: Handle, existing: Handle, key: Handle, workers: u32) -> Handle;
    fn PostQueuedCompletionStatus(port: Handle, bytes: u32, key: Handle, ov: Handle) -> i32;
    fn GetQueuedCompletionStatus(
        port: Handle,
        bytes: *mut u32,
        key: *mut Handle,
        ov: *mut Handle,
        ms: u32,
    ) -> i32;
    fn GetLastError() -> u32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        flags: u32,
        mode: u32,
        max: u32,
        out: u32,
        input: u32,
        timeout: u32,
        security: Handle,
    ) -> Handle;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: Handle,
        creation: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn WriteFile(h: Handle, buffer: *const u8, n: u32, written: *mut u32, ov: Handle) -> i32;
    fn ReadFile(h: Handle, buffer: *mut u8, n: u32, read: *mut u32, ov: Handle) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryObject(h: Handle, class: u32, out: *mut c_void, size: u32, used: *mut u32) -> u32;
}

fn count(h: Handle, expected: u32, code: u32) {
    // PUBLIC_OBJECT_BASIC_INFORMATION starts with attributes, access and counts.
    let mut basic = [0u32; 14];
    let mut used = 0;
    let status = unsafe { NtQueryObject(h, 0, basic.as_mut_ptr().cast(), 56, &mut used) };
    check(
        status == 0 && used == 56 && basic[2] == expected && basic[3] >= expected,
        code,
    );
}

fn object_text(h: Handle, class: u32, expected: &[u8], code: u32) {
    let mut data = [0usize; 32];
    let mut used = 0;
    let size = size_of_val(&data);
    unsafe {
        check(
            NtQueryObject(h, class, data.as_mut_ptr().cast(), size as u32, &mut used) == 0,
            code,
        );
        // Both replies start with a UNICODE_STRING pointing into the reply.
        let len = data[0] & 0xffff;
        let start = data.as_ptr() as usize;
        check(
            len == expected.len() * 2
                && data[1] >= start
                && data[1] <= start + size - len
                && data[1] % 2 == 0,
            code,
        );
        for (i, &byte) in expected.iter().enumerate() {
            check(
                (data[1] as *const u16).add(i).read() == u16::from(byte),
                code,
            );
        }
    }
}

fn endpoint_counts(server: Handle, client: Handle) {
    count(server, 1, 1200);
    count(client, 1, 1201);
    let mut copy = 0;
    unsafe {
        check(
            DuplicateHandle(usize::MAX, client, usize::MAX, &mut copy, 0, 0, 2) != 0,
            1202,
        );
        count(client, 2, 1203);
        count(copy, 2, 1204);
        count(server, 1, 1205);
        check(CloseHandle(copy) != 0, 1206);
        count(client, 1, 1207);
        let mut basic = [0u32; 14];
        let mut used = 0;
        check(
            NtQueryObject(copy, 0, basic.as_mut_ptr().cast(), 56, &mut used) == 0xc0000008,
            1208,
        );
    }
    for h in [server, client] {
        object_text(h, 2, b"File", 1209);
        object_text(h, 1, br"\Device\NamedPipe\DeadOS-Test-Queue-Capacity", 1210);
    }
}

fn pipes() {
    // Only connect after creating our own first instance of this local name.
    let mut name = [0u16; 64];
    for (out, &b) in name.iter_mut().zip(br"\\.\pipe\DeadOS-Test-Queue-Capacity") {
        *out = u16::from(b);
    }
    unsafe {
        let mut pairs = [(0usize, 0usize); 40];
        for (i, pair) in pairs.iter_mut().enumerate() {
            let first = if i == 0 { 0x80000 } else { 0 };
            let server = CreateNamedPipeW(name.as_ptr(), 3 | first, 0, 40, 4096, 4096, 0, 0);
            check(server != usize::MAX, 700 + i as u32);
            let client = CreateFileW(name.as_ptr(), 0xc0000000, 0, 0, 3, 0, 0);
            check(client != usize::MAX, 800 + i as u32);
            if i == 0 {
                endpoint_counts(server, client);
            }
            let mut n = 0;
            check(
                WriteFile(client, &(i as u8), 1, &mut n, 0) != 0 && n == 1,
                900 + i as u32,
            );
            *pair = (server, client);
        }
        for (i, &(server, client)) in pairs.iter().enumerate().rev() {
            let (mut value, mut n) = (0u8, 0);
            check(
                ReadFile(server, &mut value, 1, &mut n, 0) != 0 && n == 1 && value == i as u8,
                1000 + i as u32,
            );
            check(
                CloseHandle(client) != 0 && CloseHandle(server) != 0,
                1100 + i as u32,
            );
        }
    }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        // Reuse the pool after the last handle to every port is closed.
        for _ in 0..3 {
            pipes();
            let mut ports = [0usize; 64];
            for (i, slot) in ports.iter_mut().enumerate() {
                let p = CreateIoCompletionPort(usize::MAX, 0, 0, 1);
                check(p != 0, 100 + i as u32);
                *slot = p;
                check(
                    PostQueuedCompletionStatus(p, 90 + i as u32, i + 150, 0) != 0,
                    200 + i as u32,
                );
            }
            // Reverse the order to catch packets delivered to the wrong queue.
            for (i, &p) in ports.iter().enumerate().rev() {
                let (mut n, mut k, mut ov) = (0u32, 0usize, 1usize);
                check(
                    GetQueuedCompletionStatus(p, &mut n, &mut k, &mut ov, 0) != 0,
                    300 + i as u32,
                );
                check(
                    k == i + 150 && n == 90 + i as u32 && ov == 0,
                    400 + i as u32,
                );
                ov = 42;
                check(
                    GetQueuedCompletionStatus(p, &mut n, &mut k, &mut ov, 0) == 0
                        && GetLastError() == 258
                        && ov == 0,
                    500 + i as u32,
                );
                check(CloseHandle(p) != 0, 600 + i as u32);
            }
        }
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut c_void, v: i32, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe {
            p.cast::<u8>().add(i).write_volatile(v as u8);
        }
    }
    p
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
