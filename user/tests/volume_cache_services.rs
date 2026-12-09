//! Functional file lifetime probe; "pressure" also checks DeadOS's cache
//! ownership accounting, which is not a Windows caching-policy contract.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};

const LENGTH: usize = 256 * 1024 + 17;
const SMALL: usize = 4097;
const INVALID: Handle = usize::MAX as Handle;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn byte(at: usize) -> u8 {
    ((at * 37 + at / 4096 * 13 + 5) % 251) as u8
}
unsafe fn open(path: &[u16], access: u32, disposition: u32) -> Handle {
    let f = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            7,
            null(),
            disposition,
            0x80,
            null_mut(),
        )
    };
    require(f != INVALID && !f.is_null(), 1);
    f
}
unsafe fn length(f: Handle, expected: usize, code: u32) {
    let mut size = 0;
    require(
        unsafe { GetFileSizeEx(f, &mut size) } != 0 && size == expected as i64,
        code,
    );
}
unsafe fn availability() -> (usize, u32) {
    let mut info = PerformanceInformation::default();
    require(
        unsafe { K32GetPerformanceInfo(&mut info, size_of::<PerformanceInformation>() as u32) }
            != 0,
        2,
    );
    (info.physical_available, info.process_count)
}
unsafe fn seek(f: Handle, offset: usize, code: u32) {
    require(
        unsafe { SetFilePointerEx(f, offset as i64, null_mut(), 0) } != 0,
        code,
    );
}
unsafe fn read_check(f: Handle, count: usize, code: u32) {
    unsafe {
        seek(f, 0, code);
        let mut window = [0u8; 4096];
        for offset in (0..count).step_by(window.len()) {
            let n = (count - offset).min(window.len());
            let mut got = 0;
            require(
                ReadFile(
                    f,
                    window.as_mut_ptr().cast(),
                    n as u32,
                    &mut got,
                    null_mut(),
                ) != 0
                    && got as usize == n,
                code,
            );
            require(
                window[..n]
                    .iter()
                    .copied()
                    .enumerate()
                    .all(|(i, b)| b == byte(offset + i)),
                code,
            );
        }
    }
}
unsafe fn create(path: &[u16], pressure: bool) {
    unsafe {
        let data = VirtualAlloc(null_mut(), LENGTH, 0x3000, 4).cast::<u8>();
        require(!data.is_null(), 3);
        for at in 0..LENGTH {
            data.add(at).write(byte(at));
        }
        let f = open(path, 0xc0000000, 1);
        let mut done = 0;
        require(
            WriteFile(f, data.cast(), SMALL as u32, &mut done, null_mut()) != 0
                && done as usize == SMALL,
            4,
        );
        length(f, SMALL, 5);
        seek(f, LENGTH, 6);
        require(SetEndOfFile(f) != 0, 6);
        length(f, LENGTH, 6);
        read_check(f, SMALL, 7);
        seek(f, 0, 8);
        require(
            WriteFile(f, data.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                && done as usize == LENGTH
                && FlushFileBuffers(f) != 0,
            8,
        );
        read_check(f, LENGTH, 9);
        require(CloseHandle(f) != 0, 10);
        // Let the Run launcher finish before taking physical measurements;
        // freeing another process would contaminate the close delta.
        if pressure {
            Sleep(2000);
        } else {
            Sleep(100);
        }
        let idle = if pressure { availability() } else { (0, 0) };
        let f = open(path, 0x80000000, 3);
        length(f, LENGTH, 12);
        if pressure {
            let opened = availability();
            require(opened.1 == idle.1 && opened.0 + 4 >= idle.0, 15);
            // A single read materializes exactly the 32 requested pages.
            let count = 32 * 4096;
            require(
                ReadFile(f, data.cast(), count as u32, &mut done, null_mut()) != 0
                    && done as usize == count,
                16,
            );
            for i in 0..count {
                require(data.add(i).read() == byte(i), 16);
            }
            let filled = availability();
            require(filled.1 == opened.1 && filled.0 + 28 <= opened.0, 17);
            // Keep two pages hot while the same description stays open.
            let mut one = 0u8;
            for _ in 0..20 {
                for at in [7, 9 * 4096 + 19] {
                    seek(f, at, 18);
                    require(
                        ReadFile(f, (&mut one as *mut u8).cast(), 1, &mut done, null_mut()) != 0
                            && done == 1
                            && one == byte(at),
                        18,
                    );
                }
                Sleep(100);
            }
            let aged = availability();
            require(aged.1 == filled.1 && aged.0 >= filled.0 + 24, 11);
        }
        read_check(f, LENGTH, 13);
        require(CloseHandle(f) != 0, 14);
        require(VirtualFree(data.cast(), 0, 0x8000) != 0, 14);
    }
}
unsafe fn verify(path: &[u16]) {
    unsafe {
        let f = open(path, 0xc0000000, 3);
        length(f, LENGTH, 20);
        read_check(f, LENGTH, 21);
        seek(f, SMALL, 22);
        require(SetEndOfFile(f) != 0 && FlushFileBuffers(f) != 0, 22);
        length(f, SMALL, 23);
        require(CloseHandle(f) != 0, 24);
        Sleep(100);
        let f = open(path, 0x80000000, 3);
        length(f, SMALL, 25);
        read_check(f, SMALL, 26);
        require(DeleteFileW(path.as_ptr()) != 0, 27);
        // An already-open, delete-shared description retains the original
        // bytes until the final close even when the namespace is retired.
        read_check(f, SMALL, 28);
        require(CloseHandle(f) != 0, 29);
        require(GetFileAttributesW(path.as_ptr()) == u32::MAX, 30);
    }
}
/// Copy the ordinary probe PE to a persistent disk, retire the write cache,
/// then load it as an image and as a resource view through the normal loader.
unsafe fn image(path: &[u16]) {
    unsafe {
        let mut exe = [0u16; 512];
        let count = GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), exe.len() as u32);
        require(count != 0 && count < exe.len() as u32, 50);
        let source = open(&exe[..count as usize + 1], 0x80000000, 3);
        let mut size = 0i64;
        require(
            GetFileSizeEx(source, &mut size) != 0 && (1..=1024 * 1024).contains(&size),
            51,
        );
        let data = VirtualAlloc(null_mut(), size as usize, 0x3000, 4);
        require(!data.is_null(), 52);
        let mut done = 0;
        require(
            ReadFile(source, data, size as u32, &mut done, null_mut()) != 0
                && done == size as u32
                && CloseHandle(source) != 0,
            53,
        );
        let target = open(path, 0xc0000000, 1);
        require(
            WriteFile(target, data, size as u32, &mut done, null_mut()) != 0
                && done == size as u32
                && CloseHandle(target) != 0
                && VirtualFree(data, 0, 0x8000) != 0,
            54,
        );
        Sleep(100);
        let mut line: alloc::vec::Vec<u16> = "\"".encode_utf16().collect();
        line.extend_from_slice(&path[..path.len() - 1]);
        line.extend("\" child".encode_utf16());
        line.push(0);
        let mut child = ProcessInformation::new();
        require(
            CreateProcessW(
                path.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut child,
            ) != 0,
            55,
        );
        require(
            CloseHandle(child.thread) != 0 && WaitForSingleObject(child.process, 30000) == 0,
            56,
        );
        let mut code = 1;
        require(
            GetExitCodeProcess(child.process, &mut code) != 0
                && code == 0
                && CloseHandle(child.process) != 0,
            57,
        );
        let module = LoadLibraryExW(path.as_ptr(), null_mut(), 0x40);
        require(!module.is_null() && FreeLibrary(module) != 0, 58);
        require(DeleteFileW(path.as_ptr()) != 0, 59);
    }
}
/// Dedicated scratch guest with a one-shot read error at the first file
/// data sector. A cold read must fail without publishing a cache PFN.
unsafe fn fault(path: &[u16]) {
    unsafe {
        let f = open(path, 0xc0000000, 1);
        let data: [u8; 4096] = core::array::from_fn(byte);
        let mut done = 0;
        require(
            WriteFile(
                f,
                data.as_ptr().cast(),
                data.len() as u32,
                &mut done,
                null_mut(),
            ) != 0
                && done as usize == data.len(),
            40,
        );
        require(CloseHandle(f) != 0, 41);
        Sleep(2000);
        let f = open(path, 0x80000000, 3);
        let before = availability();
        let mut out = [0u8; 4096];
        require(
            ReadFile(
                f,
                out.as_mut_ptr().cast(),
                out.len() as u32,
                &mut done,
                null_mut(),
            ) == 0
                && GetLastError() == 1117,
            42,
        );
        let after = availability();
        require(after.1 == before.1 && after.0 >= before.0, 43);
        read_check(f, data.len(), 44);
        require(CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0, 45);
    }
}
/// DOSFS replacement must retain the old identity even after its clean
/// pages have all aged out, and permit writes through the old description.
unsafe fn orphan(path: &[u16]) {
    unsafe {
        let old = open(path, 0xc0000000, 1);
        let page: [u8; 4096] = core::array::from_fn(byte);
        let mut done = 0;
        require(
            WriteFile(
                old,
                page.as_ptr().cast(),
                page.len() as u32,
                &mut done,
                null_mut(),
            ) != 0
                && done as usize == page.len(),
            60,
        );
        // Grow across a second page, explicitly initialize new data.
        let extra: [u8; 17] = core::array::from_fn(|i| byte(page.len() + i));
        require(
            WriteFile(
                old,
                extra.as_ptr().cast(),
                extra.len() as u32,
                &mut done,
                null_mut(),
            ) != 0
                && done as usize == extra.len(),
            61,
        );
        let mut replacement = path[..path.len() - 1].to_vec();
        replacement.extend(".new".encode_utf16());
        replacement.push(0);
        let next = open(&replacement, 0xc0000000, 1);
        require(
            WriteFile(next, b"new data".as_ptr().cast(), 8, &mut done, null_mut()) != 0
                && done == 8
                && CloseHandle(next) != 0,
            62,
        );
        Sleep(2000);
        require(
            ReplaceFileW(
                path.as_ptr(),
                replacement.as_ptr(),
                null(),
                0,
                null_mut(),
                null_mut(),
            ) != 0,
            63,
        );
        read_check(old, SMALL + 16, 64);
        seek(old, 3 * 4096 + 7, 65);
        require(
            WriteFile(old, b"z".as_ptr().cast(), 1, &mut done, null_mut()) != 0 && done == 1,
            65,
        );
        length(old, 3 * 4096 + 8, 66);
        seek(old, 3 * 4096 + 7, 67);
        let mut value = 0u8;
        require(
            ReadFile(
                old,
                (&mut value as *mut u8).cast(),
                1,
                &mut done,
                null_mut(),
            ) != 0
                && value == b'z',
            67,
        );
        require(CloseHandle(old) != 0, 68);
        let current = open(path, 0x80000000, 3);
        length(current, 8, 69);
        let mut data = [0u8; 8];
        require(
            ReadFile(current, data.as_mut_ptr().cast(), 8, &mut done, null_mut()) != 0
                && done == 8
                && &data == b"new data",
            70,
        );
        require(
            CloseHandle(current) != 0 && DeleteFileW(path.as_ptr()) != 0,
            71,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    require(!arg.is_empty(), 90);
    if arg.iter().copied().eq("child".encode_utf16()) {
        unsafe { ExitProcess(0) }
    }
    let (mode, _) = command::argument(&tail[rest..]);
    let path = command::terminated(&arg);
    unsafe {
        if mode.iter().copied().eq("verify".encode_utf16()) {
            verify(&path);
        } else if mode.iter().copied().eq("fault".encode_utf16()) {
            fault(&path);
        } else if mode.iter().copied().eq("image".encode_utf16()) {
            image(&path);
        } else if mode.iter().copied().eq("orphan".encode_utf16()) {
            orphan(&path);
        } else {
            create(&path, mode.iter().copied().eq("pressure".encode_utf16()));
        }
        ExitProcess(0);
    }
}
