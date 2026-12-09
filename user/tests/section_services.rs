//! Identical ordinary PE checks NT 10 and DeadOS section/view lifetimes.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::{command, runtime::wide, *};
const PAGE: usize = 4096;
const INVALID: Handle = usize::MAX as Handle;
const NAME: &str = "Local\\DeadOS.SectionProbe";
const CROSS: &str = "Local\\DeadOS.SectionCrossProbe";
const READY: &str = "Local\\DeadOS.SectionReady";
const GO: &str = "Local\\DeadOS.SectionGo";
const REMOTE: usize = 0x3000000000;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn query(at: *const c_void, code: u32) -> MemoryBasicInformation {
    let mut info = MemoryBasicInformation::default();
    require(
        unsafe { VirtualQuery(at, &mut info, size_of::<MemoryBasicInformation>()) }
            == size_of::<MemoryBasicInformation>(),
        code,
    );
    info
}
unsafe fn local() {
    unsafe {
        let name = wide(NAME);
        let section = CreateFileMappingW(INVALID, null(), 4, 0, 65537, name.as_ptr());
        require(!section.is_null() && GetLastError() == 0, 1);
        let duplicate = CreateFileMappingW(INVALID, null(), 2, 0, 4096, name.as_ptr());
        require(!duplicate.is_null() && GetLastError() == 183, 2);
        require(
            MapViewOfFile(duplicate, 2, 0, 0, PAGE).is_null() && GetLastError() == 5,
            3,
        );
        let a = MapViewOfFile(section, 2, 0, 0, 0);
        let b = MapViewOfFile(section, 4, 0, 0, 0);
        require(!a.is_null() && !b.is_null() && a != b, 4);
        let m = query(a, 5);
        require(
            m.kind == 0x40000 && m.state == 0x1000 && m.protect == 4 && m.region_size == 17 * PAGE,
            6,
        );
        let m = query(b, 7);
        require(
            m.kind == 0x40000 && m.protect == 2 && m.allocation_protect == 2,
            8,
        );
        require(
            a.cast::<u32>().read_volatile() == 0 && b.cast::<u32>().read_volatile() == 0,
            9,
        );
        a.cast::<u32>().write_volatile(0x12345678);
        require(b.cast::<u32>().read_volatile() == 0x12345678, 10);
        let tail = MapViewOfFile(section, 2, 0, 65536, PAGE);
        require(!tail.is_null(), 11);
        tail.cast::<u8>().write_volatile(42);
        require(a.byte_add(65536).cast::<u8>().read_volatile() == 42, 12);
        require(
            MapViewOfFile(section, 2, 0, 4096, 0).is_null() && GetLastError() == 1132,
            13,
        );
        require(
            MapViewOfFile(section, 2, 0, 65536, 8192).is_null() && GetLastError() == 5,
            14,
        );
        let read = OpenFileMappingW(4, 0, name.as_ptr());
        require(!read.is_null(), 15);
        require(
            MapViewOfFile(read, 2, 0, 0, PAGE).is_null() && GetLastError() == 5,
            16,
        );
        require(
            CreateEventW(null(), 0, 0, name.as_ptr()).is_null() && GetLastError() == 6,
            17,
        );
        // An empty Win32 name cannot be opened, but can create an
        // unnamed mapping. Distinguish it from a missing nonempty name.
        let empty = [0u16];
        require(
            OpenFileMappingW(4, 0, empty.as_ptr()).is_null() && GetLastError() == 6,
            84,
        );
        let unnamed = CreateFileMappingW(INVALID, null(), 4, 0, PAGE as u32, empty.as_ptr());
        require(!unnamed.is_null() && CloseHandle(unnamed) != 0, 85);
        let wrong = wide("Local\\deados.SectionProbe");
        require(
            OpenFileMappingW(4, 0, wrong.as_ptr()).is_null() && GetLastError() == 2,
            18,
        );
        require(FlushViewOfFile(a, 0) != 0, 19);
        require(
            CloseHandle(read) != 0 && CloseHandle(duplicate) != 0 && CloseHandle(section) != 0,
            20,
        );
        require(
            OpenFileMappingW(4, 0, name.as_ptr()).is_null() && GetLastError() == 2,
            21,
        );
        require(a.cast::<u32>().read_volatile() == 0x12345678, 22);
        let replacement = CreateFileMappingW(INVALID, null(), 4, 0, PAGE as u32, name.as_ptr());
        require(!replacement.is_null() && GetLastError() == 0, 23);
        let fresh = MapViewOfFile(replacement, 2, 0, 0, 0);
        require(
            !fresh.is_null() && fresh.cast::<u32>().read_volatile() == 0,
            24,
        );
        require(
            CloseHandle(replacement) != 0 && UnmapViewOfFile(fresh) != 0,
            25,
        );
        require(
            UnmapViewOfFile(a.byte_add(1)) != 0
                && UnmapViewOfFile(b) != 0
                && UnmapViewOfFile(tail) != 0,
            26,
        );
        require(query(a, 27).state == 0x10000, 28);
        let event = CreateEventW(null(), 0, 0, name.as_ptr());
        require(!event.is_null(), 29);
        require(
            CreateFileMappingW(INVALID, null(), 4, 0, PAGE as u32, name.as_ptr()).is_null()
                && GetLastError() == 6,
            30,
        );
        require(CloseHandle(event) != 0, 31);
    }
}
unsafe fn native() {
    unsafe {
        let mut section = null_mut();
        let maximum = 8192i64;
        require(
            NtCreateSection(&mut section, 6, null(), &maximum, 4, 0x08000000, null_mut()) == 0
                && !section.is_null(),
            40,
        );
        let mut base = null_mut();
        let mut bytes = 0usize;
        let mut offset = 0i64;
        require(
            NtMapViewOfSection(
                section,
                GetCurrentProcess(),
                &mut base,
                0,
                0,
                &mut offset,
                &mut bytes,
                2,
                0,
                4,
            ) == 0
                && !base.is_null()
                && bytes == 8192,
            41,
        );
        let fixed = 0x3001000000usize as *mut c_void;
        let other = MapViewOfFileEx(section, 4, 0, 0, 8192, fixed);
        require(other == fixed, 42);
        base.cast::<u32>().write_volatile(77);
        require(other.cast::<u32>().read_volatile() == 77, 43);
        require(CloseHandle(section) != 0, 44);
        require(
            NtUnmapViewOfSection(GetCurrentProcess(), base.byte_add(4)) == 0,
            45,
        );
        require(other.cast::<u32>().read_volatile() == 77, 46);
        require(UnmapViewOfFile(other) != 0, 47);
    }
}
unsafe fn child() -> ! {
    unsafe {
        let ready = OpenEventW(0x100002, 0, wide(READY).as_ptr());
        let go = OpenEventW(0x100002, 0, wide(GO).as_ptr());
        let section = OpenFileMappingW(2, 0, wide(CROSS).as_ptr());
        require(!ready.is_null() && !go.is_null() && !section.is_null(), 51);
        let p = MapViewOfFile(section, 2, 0, 0, PAGE);
        require(!p.is_null() && p.cast::<u32>().read_volatile() == 123, 52);
        p.cast::<u32>().write_volatile(456);
        require(
            SetEvent(ready) != 0 && WaitForSingleObject(go, 10000) == 0,
            53,
        );
        // The parent mapped this view directly into this process through a
        // native process handle, independently of our own mapping.
        let remote = REMOTE as *mut u32;
        require(remote.read_volatile() == 456, 54);
        remote.write_volatile(789);
        require(CloseHandle(section) != 0 && UnmapViewOfFile(p) != 0, 55);
        require(CloseHandle(go) != 0 && CloseHandle(ready) != 0, 56);
        // Leave the remote view to process teardown.
        ExitProcess(0);
    }
}
unsafe fn cross() {
    unsafe {
        let ready = CreateEventW(null(), 0, 0, wide(READY).as_ptr());
        let go = CreateEventW(null(), 0, 0, wide(GO).as_ptr());
        let section = CreateFileMappingW(INVALID, null(), 4, 0, PAGE as u32, wide(CROSS).as_ptr());
        require(!ready.is_null() && !go.is_null() && !section.is_null(), 57);
        let p = MapViewOfFile(section, 2, 0, 0, PAGE);
        require(!p.is_null(), 58);
        p.cast::<u32>().write_volatile(123);
        let mut path = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512) != 0,
            59,
        );
        let mut line = wide("section-services.exe child");
        let mut process = ProcessInformation::new();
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
                &mut process,
            ) != 0,
            60,
        );
        require(CloseHandle(process.thread) != 0, 61);
        require(
            WaitForSingleObject(ready, 10000) == 0 && p.cast::<u32>().read_volatile() == 456,
            62,
        );
        let mut remote = REMOTE as *mut c_void;
        let mut size = PAGE;
        require(
            NtMapViewOfSection(
                section,
                process.process,
                &mut remote,
                0,
                0,
                null_mut(),
                &mut size,
                2,
                0,
                4,
            ) == 0
                && remote as usize == REMOTE,
            63,
        );
        require(CloseHandle(section) != 0 && SetEvent(go) != 0, 64);
        require(WaitForSingleObject(process.process, 10000) == 0, 65);
        let mut code = 0;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0
                && code == 0
                && p.cast::<u32>().read_volatile() == 789,
            66,
        );
        require(
            CloseHandle(process.process) != 0 && CloseHandle(ready) != 0 && CloseHandle(go) != 0,
            67,
        );
        require(UnmapViewOfFile(p) != 0, 68);
        require(
            OpenFileMappingW(4, 0, wide(CROSS).as_ptr()).is_null() && GetLastError() == 2,
            69,
        );
    }
}
unsafe fn file(path: &[u16]) {
    unsafe {
        let writer = CreateFileW(path.as_ptr(), 0xc0000000, 0, null(), 1, 0x80, null_mut());
        require(!writer.is_null() && writer != INVALID, 71);
        let mut bytes = [0u8; 8193];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        let mut n = 0;
        require(
            WriteFile(
                writer,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                &mut n,
                null_mut(),
            ) != 0
                && n == bytes.len() as u32,
            72,
        );
        require(CloseHandle(writer) != 0, 73);
        let reader = CreateFileW(path.as_ptr(), 0x80000000, 1, null(), 3, 0x80, null_mut());
        require(!reader.is_null() && reader != INVALID, 74);
        let section = CreateFileMappingW(reader, null(), 2, 0, 0, null());
        require(!section.is_null(), 75);
        let mapped = MapViewOfFile(section, 4, 0, 0, 0);
        require(!mapped.is_null(), 76);
        require(CloseHandle(reader) != 0 && CloseHandle(section) != 0, 77);
        for (i, b) in bytes.iter().enumerate() {
            require(mapped.byte_add(i).cast::<u8>().read_volatile() == *b, 78);
        }
        require(
            mapped.byte_add(bytes.len()).cast::<u8>().read_volatile() == 0,
            79,
        );
        require(
            FlushViewOfFile(mapped, 0) != 0 && UnmapViewOfFile(mapped) != 0,
            80,
        );
        require(DeleteFileW(path.as_ptr()) != 0, 81);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let (arg, _) = command::argument(command::command_tail(command::command_line()));
    unsafe {
        if arg == "child".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            child();
        }
        require(!arg.is_empty(), 82);
        let path = command::terminated(&arg);
        local();
        native();
        cross();
        file(&path);
        ExitProcess(0);
    }
}
