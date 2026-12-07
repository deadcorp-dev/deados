//! Raw imported CRT data remains process-owned across independent children.
use super::require;
use core::ptr;
use win32::*;

pub unsafe fn check() {
    unsafe {
        let variable = runtime::wide("DEADOS_CRT_TRACE");
        let path = runtime::wide("C:\\Users\\Default\\AppData\\Local\\DeadOS\\crt.trace");
        require(
            SetEnvironmentVariableW(variable.as_ptr(), path.as_ptr()) != 0,
            1550,
        );
        let library = runtime::wide("msvcrt.dll");
        let module = LoadLibraryExW(library.as_ptr(), ptr::null_mut(), 0x800);
        require(!module.is_null(), 1551);
        let fmode = GetProcAddress(module, c"_fmode".as_ptr().cast())
            .cast_mut()
            .cast::<i32>();
        require(!fmode.is_null() && fmode.read() == 0, 1552);
        fmode.write(0x8000);
        let image = runtime::wide("C:\\Windows\\System32\\crt-process.exe");
        let mut line = runtime::wide("crt-process.exe \"quoted argument\" trailing\\ \"a\\\"b\"");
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
            1553,
        );
        require(WaitForSingleObject(process.process, 10000) == 0, 1554);
        let mut status = 0;
        require(
            GetExitCodeProcess(process.process, &mut status) != 0 && status == 0,
            1555,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            1556,
        );
        require(fmode.read() == 0x8000, 1557);
        fmode.write(0);
        require(FreeLibrary(module) != 0, 1558);
        let file = CreateFileW(
            path.as_ptr(),
            0x80000000,
            7,
            ptr::null(),
            3,
            0x80,
            ptr::null_mut(),
        );
        require(file as usize != usize::MAX, 1559);
        let mut bytes = 0i64;
        require(GetFileSizeEx(file, &mut bytes) != 0 && bytes == 32, 1560);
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
            1561,
        );
        require(CloseHandle(file) != 0, 1562);
        require(
            values[0..2] == [0, 0] && values[2] == line.len() as u64 - 1 && values[3] == 1234,
            1563,
        );
        require(
            SetEnvironmentVariableW(variable.as_ptr(), ptr::null()) != 0,
            1564,
        );
    }
}
