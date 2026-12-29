//! Real file I/O and application packets share a completion queue.
use super::{
    CloseHandle, DeleteFileA, GetLastError, GetTempFileNameA, GetTempPathA, H, WaitForSingleObject,
    WriteFile, record,
};
use core::ptr::null_mut;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateIoCompletionPort(file: H, existing: H, key: H, n: u32) -> H;
    fn PostQueuedCompletionStatus(port: H, bytes: u32, key: H, ov: H) -> i32;
    fn GetQueuedCompletionStatusEx(
        port: H,
        entries: *mut H,
        count: u32,
        removed: *mut u32,
        ms: u32,
        alertable: i32,
    ) -> i32;
    fn GetQueuedCompletionStatus(port: H, bytes: *mut u32, key: *mut H, ov: *mut H, ms: u32)
    -> i32;
    fn SetFileCompletionNotificationModes(file: H, m: u8) -> i32;
    fn GetOverlappedResult(file: H, ov: H, n: *mut u32, wait: i32) -> i32;
    fn LockFileEx(file: H, flags: u32, reserved: u32, lo: u32, hi: u32, ov: H) -> i32;
    fn UnlockFileEx(file: H, reserved: u32, lo: u32, hi: u32, ov: H) -> i32;
    fn CancelIo(file: H) -> i32;
    fn CancelIoEx(file: H, ov: H) -> i32;
    fn CreateFileA(
        name: *const u8,
        access: u32,
        share: u32,
        sa: H,
        creation: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn CreateEventW(sa: H, manual: i32, initial: i32, name: H) -> H;
    fn ReadFile(h: H, p: *mut u8, n: u32, done: *mut u32, ov: H) -> i32;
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
        let null = CreateFileA(c"NUL".as_ptr().cast(), 0xc0000000, 3, 0, 3, 0x42000000, 0);
        let event = CreateEventW(0, 1, 0, 0);
        let mut request = [0usize, 0, 0, event];
        let ov = request.as_mut_ptr() as H;
        let mut done = 0;
        check!(
            "null-write-event",
            null != H::MAX && event != 0
                && (WriteFile(null, b"abc".as_ptr(), 3, &mut done, ov) != 0
                    || GetLastError() == 997)
                && WaitForSingleObject(event, 1000) == 0
                && GetOverlappedResult(null, ov, &mut done, 0) != 0
                && done == 3
        );
        if event != 0 {
            CloseHandle(event);
        }
        if null != H::MAX {
            CloseHandle(null);
        }
        let port = CreateIoCompletionPort(usize::MAX, 0, 0, 1);
        let (mut bytes, mut key, mut address) = (0, 0, 0);
        check!(
            "iocp-post",
            port != 0
                && PostQueuedCompletionStatus(port, 7, 0xdeadbeefaba, 12) != 0
                && PostQueuedCompletionStatus(port, 3, 41, 0) != 0
        );
        check!(
            "iocp-first",
            GetQueuedCompletionStatus(port, &mut bytes, &mut key, &mut address, 0) != 0
                && (bytes, key, address) == (7, 0xdeadbeefaba, 12)
        );
        check!(
            "iocp-second",
            GetQueuedCompletionStatus(port, &mut bytes, &mut key, &mut address, 0) != 0
                && (bytes, key, address) == (3, 41, 0)
        );
        address = 9;
        check!(
            "iocp-timeout",
            GetQueuedCompletionStatus(port, &mut bytes, &mut key, &mut address, 2) == 0
                && GetLastError() == 258
                && address == 0
        );
        let mut entries = [0usize; 8];
        let mut removed = 99;
        check!(
            "iocp-batch-empty",
            GetQueuedCompletionStatusEx(port, entries.as_mut_ptr(), 2, &mut removed, 0, 0) == 0
                && GetLastError() == 258
                && removed == 0
        );
        check!(
            "iocp-batch-invalid",
            GetQueuedCompletionStatusEx(port, entries.as_mut_ptr(), 0, &mut removed, 0, 0) == 0
                && GetLastError() == 87
        );
        check!(
            "iocp-batch-order",
            PostQueuedCompletionStatus(port, 35, 43, 57) != 0
                && PostQueuedCompletionStatus(port, 36, 44, 58) != 0
                && GetQueuedCompletionStatusEx(port, entries.as_mut_ptr(), 2, &mut removed, 0, 1)
                    != 0
                && removed == 2
                && entries == [43, 57, 0, 35, 44, 58, 0, 36]
        );
        let mut dir = [0u8; 520];
        let mut path = [0u8; 520];
        if GetTempPathA(520, dir.as_mut_ptr()) == 0
            || GetTempFileNameA(dir.as_ptr(), c"io".as_ptr().cast(), 0, path.as_mut_ptr()) == 0
        {
            CloseHandle(port);
            return failures + 1;
        }
        let ordinary = CreateFileA(path.as_ptr(), 0x80000000, 7, 0, 3, 0, 0);
        let mut format = 0xffffu16;
        check!(
            "ioctl-compression",
            super::provider_serial::DeviceIoControl(
                ordinary,
                0x9003c,
                0,
                0,
                (&raw mut format).cast(),
                2,
                &mut bytes,
                0
            ) != 0
                && bytes == 2
                && format == 0
        );
        let other = CreateFileA(path.as_ptr(), 0xc0000000, 7, 0, 3, 0, 0);
        let mut range = [0usize; 4];
        let pos = range.as_mut_ptr() as H;
        check!(
            "lock-whole-shared",
            LockFileEx(ordinary, 1, 0, u32::MAX, u32::MAX, pos) != 0
                && LockFileEx(other, 3, 0, 1, 0, pos) == 0
                && GetLastError() == 33
                && UnlockFileEx(ordinary, 0, u32::MAX, u32::MAX, pos) != 0
        );
        check!(
            "lock-whole-exclusive",
            LockFileEx(other, 3, 0, u32::MAX, u32::MAX, pos) != 0
                && LockFileEx(ordinary, 1, 0, 1, 0, pos) == 0
                && GetLastError() == 33
                && CloseHandle(other) != 0
                && LockFileEx(ordinary, 1, 0, 1, 0, pos) != 0
                && UnlockFileEx(ordinary, 0, 1, 0, pos) != 0
        );
        CloseHandle(ordinary);
        let file = CreateFileA(path.as_ptr(), 0xc0000000, 7, 0, 3, 0x40000000, 0);
        let event = CreateEventW(0, 1, 0, 0);
        let mut overlapped = [0usize, 0, 3, event];
        let ov = overlapped.as_mut_ptr() as H;
        check!(
            "iocp-bind",
            file != usize::MAX && event != 0 && CreateIoCompletionPort(file, port, 1234, 0) == port
        );
        check!(
            "iocp-write",
            WriteFile(file, b"IO".as_ptr(), 2, null_mut(), ov) != 0 || GetLastError() == 997
        );
        check!(
            "iocp-packet",
            GetQueuedCompletionStatus(port, &mut bytes, &mut key, &mut address, 3000) != 0
                && (bytes, key, address) == (2, 1234, ov)
        );
        check!(
            "iocp-result",
            WaitForSingleObject(event, 0) == 0
                && GetOverlappedResult(file, ov, &mut bytes, 0) != 0
                && bytes == 2
        );
        check!(
            "iocp-cancel-empty",
            CancelIo(file) != 0 && CancelIoEx(file, ov) == 0 && GetLastError() == 1168
        );
        check!(
            "iocp-modes",
            SetFileCompletionNotificationModes(file, 3) != 0
        );
        let mut buf = [0u8; 2];
        (&raw mut overlapped[3]).write_volatile(event | 1);
        let immediate = ReadFile(file, buf.as_mut_ptr(), 2, null_mut(), ov) != 0;
        check!(
            "iocp-read",
            (immediate || GetLastError() == 997)
                && WaitForSingleObject(event, 3000) == 0
                && GetOverlappedResult(file, ov, &mut bytes, 0) != 0
                && bytes == 2
                && buf == *b"IO"
        );
        check!(
            "iocp-skip",
            GetQueuedCompletionStatus(port, &mut bytes, &mut key, &mut address, 0) == 0
                && GetLastError() == 258
                && address == 0
        );
        CloseHandle(file);
        CloseHandle(event);
        check!(
            "iocp-release",
            CloseHandle(port) != 0 && DeleteFileA(path.as_ptr()) != 0
        );
    }
    failures
}
