//! CRT termination must preserve observable callback/DLL detach ordering.
use super::{init_mode, require};
use core::ptr;
use win32::*;
#[path = "exit_cases.rs"]
mod cases;
pub unsafe fn check() {
    unsafe {
        let key = runtime::wide("DEADOS_EXIT_MODE");
        for (i, events) in cases::CASES.iter().enumerate() {
            let value = [48 + i as u16, 0];
            require(
                SetEnvironmentVariableW(key.as_ptr(), value.as_ptr()) != 0,
                1660,
            );
            init_mode::child(
                "C:\\Windows\\System32\\exit-process.exe",
                "C:\\Users\\Default\\AppData\\Local\\DeadOS\\exit.trace",
                37 + i as u32,
                events,
            );
        }
        require(
            SetEnvironmentVariableW(key.as_ptr(), ptr::null()) != 0,
            1661,
        );
    }
}
