//! Thread exit codes through independent query grants, before and after exit.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::*;

const THREAD_QUERY_INFORMATION: u32 = 0x40;
const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x800;
const SYNCHRONIZE: u32 = 0x10_0000;
const STILL_ACTIVE: u32 = 259;
const RESULT: u32 = 0x1234_5678;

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
    fn OpenThread(access: u32, inherit: i32, id: u32) -> Handle;
}

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    RESULT
}

fn check(query: Handle, limited: Handle, wait: Handle, expected: u32, base: u32) {
    unsafe {
        let mut status = 0;
        require(
            GetExitCodeThread(query, &mut status) != 0 && status == expected,
            base,
        );
        status = 0;
        require(
            GetExitCodeThread(limited, &mut status) != 0 && status == expected,
            base + 1,
        );
        status = u32::MAX;
        require(
            GetExitCodeThread(wait, &mut status) == 0 && GetLastError() == 5 && status == u32::MAX,
            base + 2,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut id = 0;
        let worker = CreateThread(null(), 0, Some(worker), null_mut(), 4, &mut id);
        require(!worker.is_null() && id != 0, 1);
        let query = OpenThread(THREAD_QUERY_INFORMATION, 0, id);
        let limited = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id);
        let wait = OpenThread(SYNCHRONIZE, 0, id);
        require(!query.is_null() && !limited.is_null() && !wait.is_null(), 2);
        require(WaitForSingleObject(wait, 0) == 258, 3);
        check(query, limited, wait, STILL_ACTIVE, 4);
        require(ResumeThread(worker) == 1 && CloseHandle(worker) != 0, 7);
        require(WaitForSingleObject(wait, 5000) == 0, 8);
        check(query, limited, wait, RESULT, 9);
        for handle in [query, limited, wait] {
            require(CloseHandle(handle) != 0, 12);
        }
        let mut status = 0;
        require(
            GetExitCodeThread(query, &mut status) == 0 && GetLastError() == 6,
            13,
        );
        require(
            GetExitCodeThread(GetCurrentThread(), &mut status) != 0 && status == STILL_ACTIVE,
            14,
        );
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
