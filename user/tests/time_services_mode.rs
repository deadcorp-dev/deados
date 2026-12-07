//! Run the unchanged authored native clock/calendar fixture as an ordinary PE.
use super::require;
use core::ptr;
use win32::*;
pub unsafe fn check() {
    unsafe {
        let image = runtime::wide("C:\\Windows\\System32\\time-services.exe");
        let mut line = image.clone();
        let startup = StartupInfo::new();
        let mut process = ProcessInformation::new();
        require(
            CreateProcessW(
                image.as_ptr(),
                line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                0,
                ptr::null(),
                ptr::null(),
                &startup,
                &mut process,
            ) != 0,
            1850,
        );
        require(WaitForSingleObject(process.process, 10000) == 0, 1851);
        let mut code = u32::MAX;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0 && code == 0,
            1852,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            1853,
        );
    }
}
