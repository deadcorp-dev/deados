//! Execute the exact authored native unwind fixture through ordinary PE loading.
use super::require;
use core::ptr;
use win32::*;
pub unsafe fn check() {
    unsafe {
        let image = runtime::wide("C:\\Windows\\System32\\unwind-services.exe");
        let key = runtime::wide("DEADOS_UNWIND_BAD");
        for bad in [false, true] {
            let value = [if bad { 49 } else { 48 }, 0];
            require(
                SetEnvironmentVariableW(key.as_ptr(), value.as_ptr()) != 0,
                1970,
            );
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
                1971,
            );
            require(WaitForSingleObject(process.process, 10000) == 0, 1972);
            let mut code = 0;
            require(
                GetExitCodeProcess(process.process, &mut code) != 0
                    && code == if bad { 0xc00000ff } else { 0 },
                1973,
            );
            require(
                CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
                1974,
            );
        }
        require(
            SetEnvironmentVariableW(key.as_ptr(), ptr::null()) != 0,
            1975,
        );
    }
}
