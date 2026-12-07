//! Callback observations compared with the authored native Windows fixtures.
use super::require;
use core::{ffi::c_void, ptr};
use win32::*;
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Event {
    id: u32,
    reason: u32,
    reserved: u32,
    ready: u32,
    module: u64,
    sequence: u64,
}
type Count = unsafe extern "system" fn() -> u32;
type Reset = unsafe extern "system" fn();
type Read = unsafe extern "system" fn(u32, *mut Event) -> i32;
unsafe fn symbol<T: Copy>(module: Handle, name: &core::ffi::CStr) -> T {
    let value = unsafe { GetProcAddress(module, name.as_ptr().cast()) };
    require(!value.is_null(), 1400);
    assert!(size_of::<T>() == size_of::<*const c_void>());
    unsafe { core::mem::transmute_copy(&value) }
}
unsafe fn rows(count: Count, read: Read, expected: &[(u32, u32, u32, u32)], modules: &[Handle]) {
    unsafe {
        require(count() as usize == expected.len(), 1401);
        for (i, (id, reason, reserved, ready)) in expected.iter().copied().enumerate() {
            let mut value = Event::default();
            require(read(i as u32, &mut value) != 0, 1402);
            require(
                (
                    value.id,
                    value.reason,
                    value.reserved,
                    value.ready,
                    value.sequence,
                ) == (id, reason, reserved, ready, i as u64),
                1403,
            );
            require(
                value.module != 0 && (modules.is_empty() || value.module == modules[i] as u64),
                1404,
            );
        }
    }
}
pub(super) unsafe fn child(
    executable: &str,
    path: &str,
    expected_status: u32,
    expected: &[(u32, u32, u32, u32)],
) {
    unsafe {
        let variable = runtime::wide("DEADOS_INIT_TRACE");
        let trace = runtime::wide(path);
        require(
            SetEnvironmentVariableW(variable.as_ptr(), trace.as_ptr()) != 0,
            1420,
        );
        let image = runtime::wide(executable);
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
            1421,
        );
        require(WaitForSingleObject(process.process, 10000) == 0, 1422);
        let mut status = 0;
        require(
            GetExitCodeProcess(process.process, &mut status) != 0 && status == expected_status,
            1423,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            1424,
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
        require(file as usize != usize::MAX, 1425);
        let mut bytes = 0i64;
        require(
            GetFileSizeEx(file, &mut bytes) != 0
                && bytes == expected.len() as i64 * size_of::<Event>() as i64,
            1426,
        );
        let mut events = alloc::vec![Event::default(); expected.len()];
        let mut n = 0;
        require(
            ReadFile(
                file,
                events.as_mut_ptr().cast(),
                bytes as u32,
                &mut n,
                ptr::null_mut(),
            ) != 0
                && n as i64 == bytes,
            1427,
        );
        require(CloseHandle(file) != 0, 1428);
        for (i, (id, reason, reserved, ready)) in expected.iter().copied().enumerate() {
            let value = events[i];
            require(
                (
                    value.id,
                    value.reason,
                    value.reserved,
                    value.ready,
                    value.sequence,
                ) == (id, reason, reserved, ready, i as u64)
                    && value.module != 0,
                1429,
            );
        }
        require(
            SetEnvironmentVariableW(variable.as_ptr(), ptr::null()) != 0,
            1430,
        );
    }
}
pub unsafe fn check() {
    unsafe {
        let null = ptr::null_mut();
        let sink_name = runtime::wide("init_sink.dll");
        let back_name = runtime::wide("init_back.dll");
        let front_name = runtime::wide("init_front.dll");
        let fail_name = runtime::wide("init_fail.dll");
        let sink = LoadLibraryExW(sink_name.as_ptr(), null, 0x800);
        require(!sink.is_null(), 1405);
        let count: Count = symbol(sink, c"Count");
        let reset: Reset = symbol(sink, c"Reset");
        let read: Read = symbol(sink, c"ReadEvent");
        reset();
        let front = LoadLibraryExW(front_name.as_ptr(), null, 0x800);
        let back = GetModuleHandleW(back_name.as_ptr());
        require(!front.is_null() && !back.is_null(), 1406);
        rows(count, read, &[(1, 1, 0, 1), (2, 1, 0, 1)], &[back, front]);
        let ready: unsafe extern "system" fn() -> u32 = symbol(front, c"Ready");
        require(ready() == 1, 1407);
        let again = LoadLibraryExW(front_name.as_ptr(), null, 0x800);
        require(
            again == front && count() == 2 && FreeLibrary(again) != 0 && count() == 2,
            1408,
        );
        require(FreeLibrary(front) != 0, 1409);
        rows(
            count,
            read,
            &[(1, 1, 0, 1), (2, 1, 0, 1), (2, 0, 0, 1), (1, 0, 0, 0)],
            &[back, front, front, back],
        );
        require(
            GetModuleHandleW(front_name.as_ptr()).is_null()
                && GetModuleHandleW(back_name.as_ptr()).is_null(),
            1410,
        );
        reset();
        require(
            LoadLibraryExW(fail_name.as_ptr(), null, 0x800).is_null() && GetLastError() == 1114,
            1411,
        );
        rows(
            count,
            read,
            &[(1, 1, 0, 1), (3, 1, 0, 1), (3, 0, 0, 1), (1, 0, 0, 0)],
            &[],
        );
        require(
            GetModuleHandleW(fail_name.as_ptr()).is_null()
                && GetModuleHandleW(back_name.as_ptr()).is_null(),
            1412,
        );
        let back = LoadLibraryExW(back_name.as_ptr(), null, 0x800);
        require(!back.is_null(), 1413);
        reset();
        require(
            LoadLibraryExW(fail_name.as_ptr(), null, 0x800).is_null() && GetLastError() == 1114,
            1414,
        );
        rows(count, read, &[(3, 1, 0, 1), (3, 0, 0, 1)], &[]);
        require(GetModuleHandleW(back_name.as_ptr()) == back, 1415);
        let ready: unsafe extern "system" fn() -> u32 = symbol(back, c"BackReady");
        require(ready() == 1 && FreeLibrary(back) != 0, 1416);
        require(FreeLibrary(sink) != 0, 1417);
        let directory = runtime::wide("C:\\Users\\Default\\AppData\\Local\\DeadOS");
        require(
            CreateDirectoryW(directory.as_ptr(), ptr::null()) != 0 || GetLastError() == 183,
            1418,
        );
        child(
            "C:\\Windows\\System32\\init-process.exe",
            "C:\\Users\\Default\\AppData\\Local\\DeadOS\\init-success.trace",
            37,
            &[
                (1, 1, 1, 1),
                (2, 1, 1, 1),
                (30, 4, 0, 1),
                (2, 0, 1, 1),
                (1, 0, 1, 0),
            ],
        );
        child(
            "C:\\Windows\\System32\\init-fail-process.exe",
            "C:\\Users\\Default\\AppData\\Local\\DeadOS\\init-failure.trace",
            0xc0000142,
            &[(1, 1, 1, 1), (3, 1, 1, 1)],
        );
    }
}
