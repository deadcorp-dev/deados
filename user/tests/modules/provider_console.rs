//! Use the probe's private console. Its child detaches first, attaches to
//! the parent explicitly, and writes a marker for the parent to read back.
use super::{
    CloseHandle, GetLastError, GetModuleFileNameW, GetStdHandle, H, WaitForSingleObject, record, w,
};
#[repr(C)]
#[derive(Default)]
struct Process {
    process: H,
    thread: H,
    pid: u32,
    tid: u32,
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AllocConsole() -> i32;
    fn AttachConsole(pid: u32) -> i32;
    fn FreeConsole() -> i32;
    fn GetConsoleDisplayMode(mode: *mut u32) -> i32;
    fn WriteConsoleW(h: H, text: *const u16, n: u32, written: *mut u32, reserved: H) -> i32;
    fn ReadConsoleOutputCharacterW(
        h: H,
        buf: *mut u16,
        n: u32,
        position: u32,
        read: *mut u32,
    ) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: H,
        creation: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn CreateProcessW(
        path: *const u16,
        cmd: *mut u16,
        pa: H,
        ta: H,
        inherit: i32,
        flags: u32,
        env: H,
        dir: H,
        start: *const H,
        child: *mut Process,
    ) -> i32;
    fn GetExitCodeProcess(h: H, code: *mut u32) -> i32;
}
pub unsafe fn child() -> u32 {
    unsafe {
        FreeConsole();
        if AttachConsole(u32::MAX) == 0 {
            return 1;
        }
        let mut mode = 42;
        if GetConsoleDisplayMode(&mut mode) == 0 || mode != 0 {
            return 2;
        }
        if AttachConsole(u32::MAX) != 0 || GetLastError() != 5 {
            return 3;
        }
        let mut n = 0;
        if WriteConsoleW(GetStdHandle(-11i32 as u32), &88, 1, &mut n, 0) == 0 || n != 1 {
            return 4;
        }
        if FreeConsole() == 0 {
            return 5;
        }
        0
    }
}
pub unsafe fn test(guest: bool) -> u32 {
    unsafe {
        let mut path = [0u16; 520];
        if GetModuleFileNameW(0, path.as_mut_ptr(), 520) == 0 {
            return 1;
        }
        if guest && AllocConsole() == 0 {
            return 1;
        }
        let output = if guest {
            GetStdHandle(-11i32 as u32)
        } else {
            CreateFileW(w(b"CONOUT$\0").as_ptr(), 0xc0000000, 3, 0, 3, 0, 0)
        };
        let mut start = [0usize; 13];
        start[0] = 104;
        let mut worker = Process::default();
        let mut cmd = w(b"ct.exe c\0");
        let mut code = 0xffff;
        let mut mode = 99;
        let display = GetConsoleDisplayMode(&mut mode) != 0 && mode == 0;
        let started = CreateProcessW(
            path.as_ptr(),
            cmd.as_mut_ptr(),
            0,
            0,
            0,
            0,
            0,
            0,
            start.as_ptr(),
            &mut worker,
        ) != 0;
        let exited = started
            && WaitForSingleObject(worker.process, 5000) == 0
            && GetExitCodeProcess(worker.process, &mut code) != 0;
        let mut ch = 0;
        let mut n = 0;
        let shared =
            ReadConsoleOutputCharacterW(output, &mut ch, 1, 0, &mut n) != 0 && n == 1 && ch == 88;
        if started {
            CloseHandle(worker.process);
            CloseHandle(worker.thread);
        }
        if guest {
            FreeConsole();
        } else {
            CloseHandle(output);
        }
        let mut failures = 0;
        macro_rules! check {
            ($label:expr,$value:expr) => {{
                let ok = $value;
                record($label, ok as u32);
                failures += u32::from(!ok);
            }};
        }
        check!("console-display", display);
        check!("console-child", exited && code == 0);
        check!("console-shared", shared);
        if !exited || code != 0 {
            record("console-exit", code)
        }
        failures
    }
}
