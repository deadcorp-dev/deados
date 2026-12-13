//! Windows gets only invalid-handle tests and a temporary file query.
//! Virtual port operations run only inside the disposable guest.
use super::{CloseHandle, GetLastError, H, WaitForSingleObject, WriteFile, record, w};
use core::ptr::null_mut;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: H,
        creation: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn GetCommState(h: H, dcb: *mut u32) -> i32;
    fn SetCommState(h: H, dcb: *const u32) -> i32;
    fn SetCommTimeouts(h: H, t: *const u32) -> i32;
    fn PurgeComm(h: H, flags: u32) -> i32;
    fn GetCommModemStatus(h: H, status: *mut u32) -> i32;
    fn ClearCommError(h: H, errors: *mut u32, state: *mut u32) -> i32;
    fn EscapeCommFunction(h: H, code: u32) -> i32;
    pub(super) fn DeviceIoControl(
        h: H,
        code: u32,
        input: H,
        len: u32,
        out: *mut u8,
        cap: u32,
        n: *mut u32,
        ov: H,
    ) -> i32;
    fn GetOverlappedResult(file: H, ov: H, n: *mut u32, wait: i32) -> i32;
    fn CreateEventW(sa: H, manual: i32, initial: i32, name: H) -> H;
    fn ReadFile(h: H, p: *mut u8, n: u32, done: *mut u32, ov: H) -> i32;
}
pub unsafe fn test(guest: bool) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let mut dcb = [28, 9600, 1, 0, 8 << 16, 0x131100, 0];
        let mut status = 0;
        let mut state = [0u32; 3];
        let now = [u32::MAX, 0, 0, 0, 0];
        check!(
            "comm-invalid",
            GetCommState(0, dcb.as_mut_ptr()) == 0
                && SetCommState(0, dcb.as_ptr()) == 0
                && SetCommTimeouts(0, now.as_ptr()) == 0
                && GetCommModemStatus(0, &mut status) == 0
                && ClearCommError(0, &mut status, state.as_mut_ptr()) == 0
                && EscapeCommFunction(0, 3) == 0
                && PurgeComm(0, 15) == 0
        );
        if !guest {
            return failures;
        }
        let a = w(b"\\\\.\\COM10\0");
        let b = w(b"\\\\.\\COM11\0");
        let tx = CreateFileW(a.as_ptr(), 0xc0000000, 0, 0, 3, 0, 0);
        let rx = CreateFileW(b.as_ptr(), 0xc0000000, 0, 0, 3, 0x40000000, 0);
        check!(
            "serial-open",
            tx != usize::MAX
                && rx != usize::MAX
                && CreateFileW(b.as_ptr(), 0xc0000000, 0, 0, 3, 0, 0) == usize::MAX
                && GetLastError() == 5
        );
        check!(
            "serial-default",
            GetCommState(tx, dcb.as_mut_ptr()) != 0
                && dcb[0] == 28
                && dcb[1] == 9600
                && dcb[4] >> 16 == 8
        );
        dcb[1] = 115200;
        check!(
            "serial-rate",
            SetCommState(tx, dcb.as_ptr()) != 0 && SetCommState(rx, dcb.as_ptr()) != 0
        );
        let mut n = 0;
        let mut rate = 0u32;
        check!(
            "serial-ioctl",
            DeviceIoControl(tx, 0x1b0050, 0, 0, (&raw mut rate).cast(), 4, &mut n, 0) != 0
                && n == 4
                && rate == 115200
        );
        dcb[5] = 0;
        check!(
            "serial-invalid",
            SetCommState(tx, dcb.as_ptr()) == 0
                && GetLastError() == 87
                && GetCommState(tx, dcb.as_mut_ptr()) != 0
                && dcb[1] == 115200
        );
        check!(
            "serial-lines",
            EscapeCommFunction(tx, 3) != 0
                && EscapeCommFunction(tx, 5) != 0
                && GetCommModemStatus(rx, &mut status) != 0
                && status == 0xb0
        );
        check!(
            "serial-break",
            EscapeCommFunction(tx, 8) != 0
                && ClearCommError(rx, &mut status, state.as_mut_ptr()) != 0
                && status == 16
                && EscapeCommFunction(tx, 9) != 0
                && ClearCommError(rx, &mut status, null_mut()) != 0
                && status == 0
        );
        let event = CreateEventW(0, 1, 0, 0);
        let mut overlapped = [0usize, 0, 0, event];
        let ov = overlapped.as_mut_ptr() as H;
        let mut data = [0u8; 4];
        check!(
            "serial-queue",
            WriteFile(tx, b"test".as_ptr(), 4, &mut n, 0) != 0
                && n == 4
                && ClearCommError(rx, &mut status, state.as_mut_ptr()) != 0
                && state[1] == 4
        );
        check!(
            "serial-read",
            ReadFile(rx, data.as_mut_ptr(), 4, &mut n, ov) != 0 && n == 4 && data == *b"test"
        );
        check!(
            "serial-abort",
            ReadFile(rx, data.as_mut_ptr(), 4, &mut n, ov) == 0
                && GetLastError() == 997
                && PurgeComm(rx, 2) != 0
                && WaitForSingleObject(event, 1000) == 0
                && GetOverlappedResult(rx, ov, &mut n, 0) == 0
                && GetLastError() == 995
        );
        check!(
            "serial-clear",
            WriteFile(tx, b"xx".as_ptr(), 2, &mut n, 0) != 0
                && PurgeComm(rx, 8) != 0
                && SetCommTimeouts(rx, now.as_ptr()) != 0
                && ReadFile(rx, data.as_mut_ptr(), 4, &mut n, ov) != 0
                && n == 0
        );
        let timeout = [0, 0, 100, 0, 0];
        check!(
            "serial-timeout",
            SetCommTimeouts(rx, timeout.as_ptr()) != 0
                && ReadFile(rx, data.as_mut_ptr(), 4, &mut n, ov) == 0
                && GetLastError() == 997
                && WaitForSingleObject(event, 1500) == 0
                && GetOverlappedResult(rx, ov, &mut n, 0) != 0
                && n == 0
        );
        CloseHandle(event);
        CloseHandle(tx);
        CloseHandle(rx);
    }
    failures
}
