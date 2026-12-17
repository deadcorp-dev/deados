//! Only connect to a first-instance pipe successfully created by this probe.
use super::{
    CloseHandle, GetCurrentProcessId, GetLastError, H, WaitForSingleObject, WriteFile, record, w,
};
use core::ptr::null_mut;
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
        security: H,
    ) -> H;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: H,
        creation: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn WaitNamedPipeW(name: *const u16, timeout: u32) -> i32;
    fn ConnectNamedPipe(h: H, ov: H) -> i32;
    fn DisconnectNamedPipe(h: H) -> i32;
    fn GetNamedPipeClientProcessId(h: H, pid: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(h: H, pid: *mut u32) -> i32;
    fn GetNamedPipeInfo(
        h: H,
        flags: *mut u32,
        out: *mut u32,
        input: *mut u32,
        max: *mut u32,
    ) -> i32;
    fn SetNamedPipeHandleState(h: H, mode: *const u32, count: H, timeout: H) -> i32;
    fn PeekNamedPipe(
        h: H,
        buf: *mut u8,
        len: u32,
        n: *mut u32,
        avail: *mut u32,
        remaining: *mut u32,
    ) -> i32;
    fn TransactNamedPipe(
        h: H,
        input: *const u8,
        len: u32,
        out: *mut u8,
        cap: u32,
        n: *mut u32,
        ov: H,
    ) -> i32;
    fn GetOverlappedResult(file: H, ov: H, n: *mut u32, wait: i32) -> i32;
    fn ReadFileEx(h: H, data: *mut u8, len: u32, ov: H, callback: Completion) -> i32;
    fn WriteFileEx(h: H, data: *const u8, len: u32, ov: H, callback: Completion) -> i32;
    fn CancelIo(file: H) -> i32;
    fn CancelIoEx(file: H, ov: H) -> i32;
    fn CreateEventW(sa: H, manual: i32, initial: i32, name: H) -> H;
    fn ReadFile(h: H, p: *mut u8, n: u32, done: *mut u32, ov: H) -> i32;
    fn CreateIoCompletionPort(file: H, existing: H, key: H, n: u32) -> H;
    fn GetQueuedCompletionStatus(port: H, bytes: *mut u32, key: *mut H, ov: *mut H, ms: u32)
    -> i32;
}
type Completion = unsafe extern "system" fn(u32, u32, H);

unsafe extern "system" fn completed(error: u32, bytes: u32, ov: H) {
    // All OVERLAPPEDs submitted below have three extra caller-owned slots.
    let results = unsafe { (ov as *mut H).add(4) };
    unsafe {
        results.write_volatile(error as H);
        results.add(1).write_volatile(bytes as H);
        results
            .add(2)
            .write_volatile(results.add(2).read_volatile() + 1);
    }
}

pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let me = GetCurrentProcessId();
        let mut name = w(b"\\\\.\\pipe\\DeadOS.probe.00000000\0");
        let offset = name.len() - 9;
        for i in 0..8 {
            name[offset + i] = b"0123456789abcdef"[((me >> (4 * i)) & 15) as usize] as u16
        }
        let p = name.as_ptr();
        let server = CreateNamedPipeW(p, 0x40080003, 6, 1, 4096, 4096, 50, 0);
        check!("pipe-create", server != usize::MAX);
        if server == usize::MAX {
            return failures;
        }
        let (mut flags, mut max, mut pid) = (0, 0, 0);
        check!(
            "pipe-info",
            GetNamedPipeInfo(server, &mut flags, null_mut(), null_mut(), &mut max) != 0
                && flags == 5
                && max == 1
        );
        let e = CreateEventW(0, 1, 0, 0);
        let mut o = [0usize, 0, 0, e];
        let ov = o.as_mut_ptr() as H;
        let e2 = CreateEventW(0, 1, 0, 0);
        let mut o2 = [0usize, 0, 0, e2];
        let ov2 = o2.as_mut_ptr() as H;
        let (mut n, mut avail, mut left) = (0, 0, 0);
        check!(
            "pipe-pending",
            ConnectNamedPipe(server, ov) == 0
                && GetLastError() == 997
                && GetOverlappedResult(server, ov, &mut n, 0) == 0
                && GetLastError() == 996
        );
        check!("pipe-wait", WaitNamedPipeW(p, 200) != 0);
        let client = CreateFileW(p, 0xc0000000, 0, 0, 3, 0x40000000, 0);
        check!(
            "pipe-client",
            client != usize::MAX
                && WaitForSingleObject(e, 1500) == 0
                && GetOverlappedResult(server, ov, &mut n, 0) != 0
        );
        check!(
            "pipe-pids",
            GetNamedPipeClientProcessId(server, &mut pid) != 0
                && pid == me
                && GetNamedPipeServerProcessId(client, &mut pid) != 0
                && pid == me
        );
        check!("pipe-mode", SetNamedPipeHandleState(client, &2, 0, 0) != 0);
        let mut answer = [0u8; 8];
        let mut msg = [0u8; 8];
        let buf = msg.as_mut_ptr();
        check!(
            "pipe-transact",
            TransactNamedPipe(
                client,
                b"hello".as_ptr(),
                5,
                answer.as_mut_ptr(),
                8,
                &mut n,
                ov2
            ) == 0
                && GetLastError() == 997
        );
        check!(
            "pipe-peek",
            PeekNamedPipe(server, buf, 2, &mut n, &mut avail, &mut left) != 0
                && (n, avail, left) == (2, 5, 3)
                && msg[0] == 104
        );
        check!(
            "pipe-partial",
            ReadFile(server, buf, 2, &mut n, ov) == 0 && GetLastError() == 234 && msg[1] == 101
        );
        check!(
            "pipe-remainder",
            ReadFile(server, buf, 8, &mut n, ov) != 0 && n == 3 && msg[0] == 108 && msg[2] == 111
        );
        check!(
            "pipe-write",
            WriteFile(server, b"OK".as_ptr(), 2, &mut n, ov) != 0 && n == 2
        );
        check!(
            "pipe-response",
            WaitForSingleObject(e2, 1500) == 0
                && GetOverlappedResult(client, ov2, &mut n, 0) != 0
                && n == 2
                && answer[0] == 79
                && answer[1] == 75
        );
        let mut read = [0usize, 0, 0, 0x5555, 0, 0, 0];
        let mut write = [0usize, 0, 0, 0x5556, 0, 0, 0];
        let r = read.as_mut_ptr() as H;
        let t = write.as_mut_ptr() as H;
        check!(
            "pipe-apc-submit",
            ReadFileEx(server, buf, 8, r, completed) != 0
                && WriteFileEx(client, b"apc".as_ptr(), 3, t, completed) != 0
                && super::SleepEx(0, 0) == 0
                && read[6] == 0
                && write[6] == 0
        );
        let first = super::SleepEx(1500, 1);
        if read[6] == 0 || write[6] == 0 {
            super::SleepEx(1500, 1);
        }
        check!(
            "pipe-apc-result",
            first == 192
                && read[3..] == [0x5555, 0, 3, 1]
                && write[3..] == [0x5556, 0, 3, 1]
                && &msg[..3] == b"apc"
        );
        check!(
            "pipe-apc-cancel",
            ReadFileEx(server, buf, 8, r, completed) != 0
                && CancelIoEx(server, r) != 0
                && super::SleepEx(1500, 1) == 192
                && read[3..] == [0x5555, 995, 0, 2]
                && super::SleepEx(0, 1) == 0
        );
        let port = CreateIoCompletionPort(server, 0, 4321, 1);
        let (mut key, mut address) = (0, 0);
        check!(
            "pipe-cancel",
            port != 0
                && ReadFile(server, buf, 8, &mut n, ov) == 0
                && GetLastError() == 997
                && CancelIoEx(server, ov) != 0
                && WaitForSingleObject(e, 1500) == 0
                && GetOverlappedResult(server, ov, &mut n, 0) == 0
                && GetLastError() == 995
        );
        check!(
            "pipe-cancel-packet",
            GetQueuedCompletionStatus(port, &mut n, &mut key, &mut address, 1500) == 0
                && GetLastError() == 995
                && (n, key, address) == (0, 4321, ov)
        );
        check!(
            "pipe-cancel-thread",
            ReadFile(client, buf, 8, &mut n, ov2) == 0
                && GetLastError() == 997
                && CancelIo(client) != 0
                && WaitForSingleObject(e2, 1500) == 0
                && GetOverlappedResult(client, ov2, &mut n, 0) == 0
                && GetLastError() == 995
        );
        check!("pipe-disconnect", DisconnectNamedPipe(server) != 0);
        check!(
            "pipe-relisten",
            ConnectNamedPipe(server, ov) == 0 && GetLastError() == 997
        );
        let second = CreateFileW(p, 0xc0000000, 0, 0, 3, 0, 0);
        check!(
            "pipe-reconnect",
            second != usize::MAX
                && WaitForSingleObject(e, 1500) == 0
                && WriteFile(client, b"old".as_ptr(), 3, &mut n, ov2) == 0
                && PeekNamedPipe(server, null_mut(), 0, &mut n, &mut avail, &mut left) != 0
                && avail == 0
        );
        CloseHandle(second);
        check!(
            "pipe-broken",
            ReadFile(server, buf, 8, &mut n, ov) == 0 && GetLastError() == 109
        );
        CloseHandle(client);
        CloseHandle(server);
        CloseHandle(port);
        let early = CreateNamedPipeW(p, 0x80003, 0, 1, 4096, 4096, 50, 0);
        if early != usize::MAX {
            let h = CreateFileW(p, 0xc0000000, 0, 0, 3, 0, 0);
            check!(
                "pipe-early",
                h != usize::MAX && ConnectNamedPipe(early, 0) == 0 && GetLastError() == 535
            );
            CloseHandle(h);
            CloseHandle(early);
        } else {
            failures += 1
        }
        CloseHandle(e);
        CloseHandle(e2);
    }
    failures
}
