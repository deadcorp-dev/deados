//! Execute the exact authored small-commit PE and read its own observations.
use super::require;
use core::ptr;
use win32::*;

pub unsafe fn check() {
    unsafe {
        let variable = runtime::wide("DEADOS_STACK_TRACE");
        let path = runtime::wide("C:\\Users\\Default\\AppData\\Local\\DeadOS\\stack.trace");
        require(
            SetEnvironmentVariableW(variable.as_ptr(), path.as_ptr()) != 0,
            1510,
        );
        let image = runtime::wide("C:\\Windows\\System32\\stack-process.exe");
        // A second new process must start with its original commitment after
        // the first process's expanded stack and objects have been retired.
        for _ in 0..2 {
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
                1511,
            );
            require(WaitForSingleObject(process.process, 10000) == 0, 1512);
            let mut status = 0;
            require(
                GetExitCodeProcess(process.process, &mut status) != 0 && status == 0,
                1513,
            );
            require(
                CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
                1514,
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
            require(file as usize != usize::MAX, 1515);
            let mut bytes = 0i64;
            require(GetFileSizeEx(file, &mut bytes) != 0 && bytes == 32, 1516);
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
                    && n == 32,
                1517,
            );
            require(CloseHandle(file) != 0, 1518);
            let [top, initial, final_limit, frame] = values;
            require(
                top.checked_sub(initial) == Some(8192) && frame == 65536,
                1519,
            );
            require(
                initial > final_limit
                    && final_limit <= top - frame
                    && final_limit >= top - 524288 + 4096
                    && (top | initial | final_limit) & 4095 == 0,
                1520,
            );
        }
        require(
            SetEnvironmentVariableW(variable.as_ptr(), ptr::null()) != 0,
            1521,
        );
    }
}
