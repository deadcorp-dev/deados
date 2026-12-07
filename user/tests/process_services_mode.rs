//! Kernel32 and API-set process calls act on actual process/scheduler state.
use super::require;
use core::ptr;
use win32::*;
pub unsafe fn check() {
    unsafe {
        require(GetCurrentProcess() as usize == usize::MAX, 1740);
        let mut own = 0;
        require(
            GetExitCodeProcess(GetCurrentProcess(), &mut own) != 0 && own == 259,
            1741,
        );
        let variable = runtime::wide("DEADOS_PROCESS_READY");
        let ready = runtime::wide("C:\\Users\\Default\\AppData\\Local\\DeadOS\\process.ready");
        let trace_key = runtime::wide("DEADOS_INIT_TRACE");
        let trace = runtime::wide("C:\\Users\\Default\\AppData\\Local\\DeadOS\\process.trace");
        let mode_key = runtime::wide("DEADOS_PROCESS_SELF");
        let image = runtime::wide("C:\\Windows\\System32\\process-services.exe");
        require(
            SetEnvironmentVariableW(variable.as_ptr(), ready.as_ptr()) != 0
                && SetEnvironmentVariableW(trace_key.as_ptr(), trace.as_ptr()) != 0,
            1742,
        );
        for self_exit in [false, true] {
            for path in [&ready, &trace] {
                require(DeleteFileW(path.as_ptr()) != 0 || GetLastError() == 2, 1743);
            }
            let mode = [if self_exit { 49 } else { 48 }, 0];
            require(
                SetEnvironmentVariableW(mode_key.as_ptr(), mode.as_ptr()) != 0,
                1744,
            );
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
                1745,
            );
            let deadline = GetTickCount64() + 10000;
            while GetFileAttributesW(ready.as_ptr()) == u32::MAX {
                let mut status = 0;
                require(
                    GetExitCodeProcess(process.process, &mut status) != 0
                        && status == 259
                        && GetTickCount64() < deadline,
                    1746,
                );
                Sleep(1);
            }
            let file = CreateFileW(
                ready.as_ptr(),
                0x80000000,
                7,
                ptr::null(),
                3,
                0x80,
                ptr::null_mut(),
            );
            require(file as usize != usize::MAX, 1747);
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
                    && CloseHandle(file) != 0,
                1748,
            );
            require(
                values[0] == 0x50524f43
                    && values[1] == u64::from(process.process_id)
                    && values[2] == u64::from(process.thread_id)
                    && values[3] >= 10,
                1749,
            );
            if !self_exit {
                require(WaitForSingleObject(process.process, 50) == 258, 1750);
                require(
                    TerminateProcess(process.thread, 0x9999) == 0 && GetLastError() == 6,
                    1751,
                );
                let mut status = 0;
                require(
                    GetExitCodeProcess(process.process, &mut status) != 0 && status == 259,
                    1752,
                );
                require(TerminateProcess(process.process, 0x1234) != 0, 1753);
            }
            require(WaitForSingleObject(process.process, 10000) == 0, 1754);
            let mut status = 0;
            require(
                GetExitCodeProcess(process.process, &mut status) != 0
                    && status == if self_exit { 0x4321 } else { 0x1234 },
                1755,
            );
            require(
                TerminateProcess(process.process, 0x9999) == 0 && GetLastError() == 5,
                1756,
            );
            let file = CreateFileW(
                trace.as_ptr(),
                0x80000000,
                7,
                ptr::null(),
                3,
                0x80,
                ptr::null_mut(),
            );
            require(file as usize != usize::MAX, 1757);
            let mut bytes = 0i64;
            require(GetFileSizeEx(file, &mut bytes) != 0 && bytes == 96, 1758);
            let mut events = [0u32; 24];
            require(
                ReadFile(
                    file,
                    events.as_mut_ptr().cast(),
                    96,
                    &mut n,
                    ptr::null_mut(),
                ) != 0
                    && n == 96
                    && CloseHandle(file) != 0,
                1759,
            );
            for (i, (id, reason, reserved, ready)) in [(1, 1, 1, 1), (2, 1, 1, 1), (30, 4, 0, 1)]
                .into_iter()
                .enumerate()
            {
                require(
                    events[i * 8..i * 8 + 4] == [id, reason, reserved, ready],
                    1760,
                );
            }
            require(
                CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
                1761,
            );
            require(
                TerminateProcess(process.process, 0) == 0 && GetLastError() == 6,
                1762,
            );
        }
        require(
            TerminateProcess(ptr::null_mut(), 0) == 0 && GetLastError() == 6,
            1763,
        );
        require(
            GetExitCodeProcess(GetCurrentProcess(), &mut own) != 0 && own == 259,
            1764,
        );
        for key in [&variable, &trace_key, &mode_key] {
            require(
                SetEnvironmentVariableW(key.as_ptr(), ptr::null()) != 0,
                1765,
            );
        }
        require(
            DeleteFileW(ready.as_ptr()) != 0 && DeleteFileW(trace.as_ptr()) != 0,
            1766,
        );
    }
}
