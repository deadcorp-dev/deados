//! Match authored native heap/CRT contracts through genuine child processes.
use super::require;
use core::ptr;
use win32::*;
unsafe fn run(image: &str, expected: u32) {
    unsafe {
        let image = runtime::wide(image);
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
            2150,
        );
        require(WaitForSingleObject(process.process, 10000) == 0, 2151);
        let mut code = 0;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0 && code == expected,
            2152,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            2153,
        );
    }
}
unsafe fn read(path: &[u16], output: &mut [u8]) -> usize {
    unsafe {
        let file = CreateFileW(
            path.as_ptr(),
            0x80000000,
            7,
            ptr::null(),
            3,
            0x80,
            ptr::null_mut(),
        );
        require(file as usize != usize::MAX, 2154);
        let mut read = 0;
        require(
            ReadFile(
                file,
                output.as_mut_ptr().cast(),
                output.len() as u32,
                &mut read,
                ptr::null_mut(),
            ) != 0,
            2155,
        );
        require(CloseHandle(file) != 0, 2156);
        read as usize
    }
}
pub unsafe fn check() {
    unsafe {
        run("C:\\Windows\\System32\\shared-services.exe", 0);
        run("C:\\Windows\\System32\\mui-services.exe", 0);
        run("C:\\Windows\\System32\\seh-services.exe", 0);
        let exceptionkey = runtime::wide("DEADOS_CRT_EXCEPTION_MODE");
        for mode in [0, 1] {
            let value = [48 + mode, 0];
            require(
                SetEnvironmentVariableW(exceptionkey.as_ptr(), value.as_ptr()) != 0,
                2169,
            );
            run(
                "C:\\Windows\\System32\\crt-exception.exe",
                if mode == 0 { 0 } else { 77 },
            );
        }
        require(
            SetEnvironmentVariableW(exceptionkey.as_ptr(), ptr::null()) != 0,
            2170,
        );
        let heapkey = runtime::wide("DEADOS_HEAP_FATAL");
        for bad in [false, true] {
            let value = [if bad { 49 } else { 48 }, 0];
            require(
                SetEnvironmentVariableW(heapkey.as_ptr(), value.as_ptr()) != 0,
                2157,
            );
            run(
                "C:\\Windows\\System32\\heap-policy.exe",
                if bad { 0xc0000374 } else { 0 },
            );
        }
        require(
            SetEnvironmentVariableW(heapkey.as_ptr(), ptr::null()) != 0,
            2158,
        );
        let trace = runtime::wide("C:\\Users\\Default\\AppData\\Local\\DeadOS\\policy.trace");
        let stderr = runtime::wide("C:\\Users\\Default\\AppData\\Local\\DeadOS\\policy.stderr");
        let tracekey = runtime::wide("DEADOS_INIT_TRACE");
        let stderrkey = runtime::wide("DEADOS_POLICY_STDERR");
        let modekey = runtime::wide("DEADOS_POLICY_MODE");
        require(
            SetEnvironmentVariableW(tracekey.as_ptr(), trace.as_ptr()) != 0
                && SetEnvironmentVariableW(stderrkey.as_ptr(), stderr.as_ptr()) != 0,
            2159,
        );
        for (mode, console, code) in [
            (0, false, 0),
            (1, true, 255),
            (2, false, 255),
            (3, false, 3),
            (4, false, 3),
            (5, false, 77),
            (6, true, 255),
            (8, true, 255),
        ] {
            let value = [48 + mode, 0];
            require(
                SetEnvironmentVariableW(modekey.as_ptr(), value.as_ptr()) != 0,
                2160,
            );
            for path in [&trace, &stderr] {
                require(DeleteFileW(path.as_ptr()) != 0 || GetLastError() == 2, 2161);
            }
            run(
                if console {
                    "C:\\Windows\\System32\\crt-policy-console.exe"
                } else {
                    "C:\\Windows\\System32\\crt-policy.exe"
                },
                code,
            );
            let mut rows = [0u8; 256];
            let length = read(&trace, &mut rows);
            let expected: &[(u32, u32, u32)] = match mode {
                4 => &[(1, 1, 1), (2, 1, 1), (71, 4, 1), (2, 0, 1), (1, 0, 0)],
                5 => &[
                    (1, 1, 1),
                    (2, 1, 1),
                    (72, 4, 1),
                    (73, 4, 1),
                    (2, 0, 1),
                    (1, 0, 0),
                ],
                _ => &[(1, 1, 1), (2, 1, 1), (2, 0, 1), (1, 0, 0)],
            };
            require(length == expected.len() * 32, 2162);
            for (record, wanted) in rows[..length].chunks_exact(32).zip(expected.iter()) {
                let id = u32::from_le_bytes(record[..4].try_into().unwrap());
                let reason = u32::from_le_bytes(record[4..8].try_into().unwrap());
                let ready = u32::from_le_bytes(record[12..16].try_into().unwrap());
                require((id, reason, ready) == *wanted, 2163);
            }
            let mut bytes = [0u8; 512];
            let length = read(&stderr, &mut bytes);
            if matches!(mode, 1 | 6) {
                require(bytes[..length].windows(5).any(|s| s == b"R6031"), 2164);
            } else if matches!(mode, 2 | 8) {
                require(bytes[..length].windows(5).any(|s| s == b"R6008"), 2165);
            } else if matches!(mode, 3 | 4) {
                require(length != 0, 2166);
            } else {
                require(length == 0, 2167);
            }
        }
        for key in [&tracekey, &stderrkey, &modekey] {
            require(
                SetEnvironmentVariableW(key.as_ptr(), ptr::null()) != 0,
                2168,
            );
        }
        require(
            DeleteFileW(trace.as_ptr()) != 0 && DeleteFileW(stderr.as_ptr()) != 0,
            2169,
        );
    }
}
