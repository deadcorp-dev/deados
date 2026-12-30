//! Compare the creator's executable open with the restricted child's file access.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use win32::*;

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "advapi32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "advapi32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn OpenProcessToken(h: Handle, access: u32, out: *mut Handle) -> i32;
    fn CreateRestrictedToken(
        token: Handle,
        flags: u32,
        disable: u32,
        disabled: usize,
        delete: u32,
        privileges: usize,
        restrict: u32,
        restricting: usize,
        result: *mut Handle,
    ) -> i32;
    fn CreateProcessAsUserW(
        token: Handle,
        name: *const u16,
        cmd: *mut u16,
        process_attrs: usize,
        thread_attrs: usize,
        inherit: i32,
        flags: u32,
        env: usize,
        dir: usize,
        start: *const StartupInfo,
        out: *mut ProcessInformation,
    ) -> i32;
    fn DuplicateTokenEx(
        token: Handle,
        access: u32,
        attrs: usize,
        level: u32,
        kind: u32,
        out: *mut Handle,
    ) -> i32;
    fn SetThreadToken(thread: *const Handle, token: Handle) -> i32;
    fn RevertToSelf() -> i32;
}

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn check_open(path: *const u16, allowed: bool) {
    unsafe {
        let file = CreateFileW(path, 0x21, 5, null(), 3, 0, null_mut());
        if file == usize::MAX as Handle {
            let code = GetLastError();
            require(!allowed && code == 5, 2000 + code);
        } else {
            require(CloseHandle(file) != 0 && allowed, 33);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut path = [0u16; 512];
        let n = GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512);
        require(n > 0 && n < 512, 1);
        let image = path.as_ptr();
        if *GetCommandLineW() == '#' as u16 {
            check_open(image, true);
            ExitProcess(0)
        }
        check_open(image, true);
        let mut primary = null_mut();
        let mut filtered = null_mut();
        let mut impersonation = null_mut();
        require(
            OpenProcessToken(usize::MAX as Handle, 0xf01ff, &mut primary) != 0,
            2,
        );
        // S-1-0-0 has no grant on the test executable.
        let sid = [0x101u32, 0, 0];
        let restricting = [sid.as_ptr() as usize, 0];
        require(
            CreateRestrictedToken(
                primary,
                1,
                0,
                0,
                0,
                0,
                1,
                restricting.as_ptr() as usize,
                &mut filtered,
            ) != 0,
            3,
        );
        require(
            DuplicateTokenEx(filtered, 0, 0, 2, 2, &mut impersonation) != 0,
            4,
        );
        let mut limited = null_mut();
        require(
            CreateRestrictedToken(primary, 1, 0, 0, 0, 0, 0, 0, &mut limited) != 0,
            16,
        );
        require(CloseHandle(primary) != 0, 5);
        #[derive(PartialEq)]
        enum Restrict {
            Neither,
            Primary,
            InitialThread,
            Caller,
        }
        use Restrict::*;
        const CREATE_SUSPENDED: u32 = 4;
        for (restriction, flags) in [
            (Neither, CREATE_SUSPENDED),
            (Primary, CREATE_SUSPENDED),
            (Primary, 0),
            (InitialThread, CREATE_SUSPENDED),
            (Caller, CREATE_SUSPENDED),
        ] {
            let subject = if restriction == Primary {
                filtered
            } else {
                limited
            };
            if restriction == Caller {
                require(SetThreadToken(null(), impersonation) != 0, 6);
                check_open(image, false);
            }
            let mut info = ProcessInformation::new();
            let mut cmd = b"#child\0".map(u16::from);
            let result = CreateProcessAsUserW(
                subject,
                image,
                cmd.as_mut_ptr(),
                0,
                0,
                0,
                flags,
                0,
                0,
                &StartupInfo::new(),
                &mut info,
            );
            let error = GetLastError();
            if restriction == Caller {
                require(RevertToSelf() != 0, 7);
                check_open(image, true);
            }
            if result == 0 {
                require(restriction == Caller && error == 5, 1000 + error);
                require(info.process.is_null() && info.thread.is_null(), 8);
                continue;
            }
            if restriction == Caller {
                require(TerminateProcess(info.process, 1) != 0, 9);
            } else if flags == CREATE_SUSPENDED {
                if restriction == InitialThread {
                    require(SetThreadToken(&info.thread, impersonation) != 0, 18);
                }
                require(ResumeThread(info.thread) == 1, 10);
            }
            require(WaitForSingleObject(info.process, 15000) == 0, 11);
            let mut status = 0;
            require(GetExitCodeProcess(info.process, &mut status) != 0, 12);
            require(
                CloseHandle(info.thread) != 0 && CloseHandle(info.process) != 0,
                13,
            );
            require(restriction != Caller, 14);
            if restriction == Neither {
                require(status == 0, status);
            } else {
                require(status == 0xc0000022, if status != 0 { status } else { 21 });
            }
        }
        require(
            CloseHandle(impersonation) != 0
                && CloseHandle(filtered) != 0
                && CloseHandle(limited) != 0,
            15,
        );
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
