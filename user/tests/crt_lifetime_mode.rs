//! This child imports no CRT and observes actual final-free callback execution.
use super::require;
use core::ptr;
use win32::*;
pub unsafe fn check() {
    unsafe {
        let variable = runtime::wide("DEADOS_LIFETIME_TRACE");
        let path = runtime::wide("C:\\Users\\Default\\AppData\\Local\\DeadOS\\crt-lifetime.trace");
        require(
            SetEnvironmentVariableW(variable.as_ptr(), path.as_ptr()) != 0,
            1691,
        );
        let image = runtime::wide("C:\\Windows\\System32\\crt-lifetime-process.exe");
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
            1692,
        );
        require(WaitForSingleObject(process.process, 10000) == 0, 1693);
        let mut status = 0;
        require(
            GetExitCodeProcess(process.process, &mut status) != 0 && status == 0,
            1694,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            1695,
        );
        let file = CreateFileW(
            path.as_ptr(),
            0x80000000,
            7,
            ptr::null(),
            3,
            0x80,
            ptr::null_mut(),
        );
        require(file as usize != usize::MAX, 1696);
        let mut size = 0i64;
        require(GetFileSizeEx(file, &mut size) != 0 && size == 32, 1697);
        let mut values = [0u64; 4];
        let mut n = 0;
        require(
            ReadFile(
                file,
                values.as_mut_ptr().cast(),
                32,
                &mut n,
                ptr::null_mut(),
            ) != 0
                && n == 32
                && values == [0x4c494645, 2, 2, 2],
            1698,
        );
        require(
            CloseHandle(file) != 0 && SetEnvironmentVariableW(variable.as_ptr(), ptr::null()) != 0,
            1699,
        );
    }
}
