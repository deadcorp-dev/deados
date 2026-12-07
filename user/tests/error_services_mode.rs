//! Ordinary imported PE checks process error state and actual callback actions.
use super::require;
use core::ptr;
use win32::*;
pub unsafe fn check() {
    unsafe {
        let original = GetErrorMode();
        require(SetErrorMode(0x8001) == original, 2020);
        let image = runtime::wide("C:\\Windows\\System32\\error-services.exe");
        let mut command = image.clone();
        let startup = StartupInfo::new();
        let mut process = ProcessInformation::new();
        require(
            CreateProcessW(
                image.as_ptr(),
                command.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                0,
                ptr::null(),
                ptr::null(),
                &startup,
                &mut process,
            ) != 0,
            2021,
        );
        require(WaitForSingleObject(process.process, 10000) == 0, 2022);
        let mut code = 0xffff;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0 && code == 0,
            2023,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            2024,
        );
        require(
            GetErrorMode() == 0x8001 && SetErrorMode(original) == 0x8001,
            2025,
        );
    }
}
