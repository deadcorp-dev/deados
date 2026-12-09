//! Identical ordinary PE checks fault-driven COW sections on NT 10 and DeadOS.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::{command, runtime::wide, *};

const INVALID: Handle = usize::MAX as Handle;
const PAGE: usize = 4096;
const LENGTH: usize = 65539;
const NAME: &str = "Local\\DeadOS.CopyProbe";

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn query(p: *const u8, code: u32) -> MemoryBasicInformation {
    let mut m = MemoryBasicInformation::default();
    require(
        unsafe { VirtualQuery(p.cast(), &mut m, size_of::<MemoryBasicInformation>()) }
            == size_of::<MemoryBasicInformation>(),
        code,
    );
    m
}
unsafe fn open(path: &[u16], access: u32, disposition: u32) -> Handle {
    let f = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            3,
            null(),
            disposition,
            0x80,
            null_mut(),
        )
    };
    require(f != INVALID && !f.is_null(), 1);
    f
}
unsafe fn read(file: Handle, offset: usize, destination: *mut u8, count: usize, code: u32) {
    unsafe {
        let mut got = 0;
        require(
            SetFilePointerEx(file, offset as i64, null_mut(), 0) != 0,
            code,
        );
        require(
            ReadFile(file, destination.cast(), count as u32, &mut got, null_mut()) != 0
                && got == count as u32,
            code,
        );
    }
}
fn pattern(i: usize) -> u8 {
    (i % 251) as u8
}
fn expected(i: usize) -> u8 {
    if i == 10 { 0xa6 } else { pattern(i) }
}

#[repr(C)]
struct Worker {
    dest: *mut u8,
    value: u8,
    go: Handle,
}
unsafe extern "system" fn worker(arg: *mut c_void) -> u32 {
    let args = unsafe { &*arg.cast::<Worker>() };
    require(unsafe { WaitForSingleObject(args.go, 10000) } == 0, 70);
    unsafe {
        args.dest.write_volatile(args.value);
    }
    123
}
unsafe fn anonymous() {
    unsafe {
        let section = CreateFileMappingW(INVALID, null(), 8, 0, (3 * PAGE) as u32, null());
        require(!section.is_null(), 2);
        require(
            MapViewOfFile(section, 2, 0, 0, PAGE).is_null() && GetLastError() == 5,
            3,
        );
        let read = MapViewOfFile(section, 5, 0, 0, 0).cast::<u8>();
        let copy = MapViewOfFile(section, 1, 0, 0, 0).cast::<u8>();
        require(!read.is_null() && !copy.is_null(), 4);
        let m = query(read, 5);
        require(m.protect == 2 && m.allocation_protect == 2, 6);
        let m = query(copy, 7);
        require(
            m.kind == 0x40000
                && m.protect == 8
                && m.allocation_protect == 8
                && m.region_size == 3 * PAGE
                && m.state == 0x1000,
            8,
        );
        copy.write_volatile(41);
        require(read.read_volatile() == 0 && copy.read_volatile() == 41, 9);
        let m = query(copy, 10);
        require(
            m.kind == 0x40000
                && m.protect == 4
                && m.allocation_protect == 8
                && m.region_size == PAGE,
            11,
        );
        let m = query(copy.add(PAGE), 12);
        require(m.protect == 8 && m.region_size == 2 * PAGE, 13);
        require(VirtualFree(copy.cast(), 0, 0x8000) == 0, 14);
        require(
            CloseHandle(section) != 0
                && FlushViewOfFile(copy.cast(), 0) != 0
                && UnmapViewOfFile(copy.cast()) != 0
                && UnmapViewOfFile(read.cast()) != 0,
            15,
        );

        // Two threads can fault the same page; it is copied once per view,
        // not once per thread, including on separate processors.
        let section = CreateFileMappingW(INVALID, null(), 4, 0, PAGE as u32, null());
        require(!section.is_null(), 16);
        let shared = MapViewOfFile(section, 2, 0, 0, 0).cast::<u8>();
        let private = MapViewOfFile(section, 1, 0, 0, 0).cast::<u8>();
        require(!shared.is_null() && !private.is_null(), 17);
        shared.add(99).write_volatile(51);
        let go = CreateEventW(null(), 1, 0, null());
        require(!go.is_null(), 18);
        let mut one = Worker {
            dest: private,
            value: 61,
            go,
        };
        let mut two = Worker {
            dest: private.add(1),
            value: 62,
            go,
        };
        let a = CreateThread(
            null(),
            0,
            Some(worker),
            (&raw mut one).cast(),
            4,
            null_mut(),
        );
        let b = CreateThread(
            null(),
            0,
            Some(worker),
            (&raw mut two).cast(),
            4,
            null_mut(),
        );
        require(!a.is_null() && !b.is_null(), 19);
        let (mut process_mask, mut system) = (0usize, 0usize);
        require(
            GetProcessAffinityMask(GetCurrentProcess(), &mut process_mask, &mut system) != 0
                && process_mask != 0,
            20,
        );
        let first = process_mask & process_mask.wrapping_neg();
        let rest = process_mask & !first;
        let second = if rest == 0 {
            first
        } else {
            rest & rest.wrapping_neg()
        };
        require(
            SetThreadAffinityMask(a, first) != 0 && SetThreadAffinityMask(b, second) != 0,
            21,
        );
        require(
            ResumeThread(a) == 1 && ResumeThread(b) == 1 && SetEvent(go) != 0,
            22,
        );
        require(
            WaitForSingleObject(a, 10000) == 0 && WaitForSingleObject(b, 10000) == 0,
            23,
        );
        let mut x = 0;
        let mut y = 0;
        require(
            GetExitCodeThread(a, &mut x) != 0
                && GetExitCodeThread(b, &mut y) != 0
                && x == 123
                && y == 123,
            24,
        );
        require(
            private.read_volatile() == 61
                && private.add(1).read_volatile() == 62
                && private.add(99).read_volatile() == 51
                && shared.read_volatile() == 0
                && shared.add(1).read_volatile() == 0,
            25,
        );
        require(
            CloseHandle(a) != 0
                && CloseHandle(b) != 0
                && CloseHandle(go) != 0
                && UnmapViewOfFile(private.cast()) != 0
                && UnmapViewOfFile(shared.cast()) != 0
                && CloseHandle(section) != 0,
            26,
        );
    }
}
unsafe fn child() {
    unsafe {
        let h = OpenFileMappingW(1, 0, wide(NAME).as_ptr());
        require(!h.is_null(), 71);
        let p = MapViewOfFile(h, 1, 0, 0, PAGE).cast::<u8>();
        require(!p.is_null(), 72);
        require(
            p.read_volatile() == pattern(0) && p.add(10).read_volatile() == 0xa6,
            73,
        );
        p.write_volatile(0xe3);
        require(p.read_volatile() == 0xe3, 74);
        require(CloseHandle(h) != 0, 75);
        // The remaining private page is released by process exit.
    }
}
unsafe fn cross_process() {
    unsafe {
        let mut path = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512) != 0,
            76,
        );
        let mut line = wide("copy-view-services.exe child");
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
            77,
        );
        require(
            CloseHandle(process.thread) != 0 && WaitForSingleObject(process.process, 10000) == 0,
            78,
        );
        let mut code = 0;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0 && code == 0,
            79,
        );
        require(CloseHandle(process.process) != 0, 80);
    }
}
unsafe fn file(path: &[u16]) {
    unsafe {
        let writer = open(path, 0xc0000000, 1);
        let mut data = [0u8; PAGE];
        for at in (0..LENGTH).step_by(PAGE) {
            let count = (LENGTH - at).min(PAGE);
            for (i, b) in data[..count].iter_mut().enumerate() {
                *b = pattern(at + i);
            }
            let mut got = 0;
            require(
                WriteFile(
                    writer,
                    data.as_ptr().cast(),
                    count as u32,
                    &mut got,
                    null_mut(),
                ) != 0
                    && got == count as u32,
                30,
            );
        }
        let reader = open(path, 0x80000000, 3);
        let h = CreateFileMappingW(reader, null(), 8, 0, 0, wide(NAME).as_ptr());
        require(!h.is_null(), 31);
        require(
            MapViewOfFile(h, 3, 0, 0, PAGE).is_null() && GetLastError() == 5,
            32,
        );
        let a = MapViewOfFile(h, 1, 0, 0, 0).cast::<u8>();
        let b = MapViewOfFile(h, 1, 0, 0, 0).cast::<u8>();
        let ro = MapViewOfFile(h, 4, 0, 0, 0).cast::<u8>();
        let rw = CreateFileMappingW(writer, null(), 4, 0, 0, null());
        require(!rw.is_null(), 33);
        let shared = MapViewOfFile(rw, 2, 0, 0, 0).cast::<u8>();
        require(
            !a.is_null() && !b.is_null() && !ro.is_null() && !shared.is_null(),
            34,
        );
        require(query(a, 35).protect == 8, 36);
        shared.add(10).write_volatile(0xa5);
        require(
            a.add(10).read_volatile() == 0xa5 && b.add(10).read_volatile() == 0xa5,
            37,
        );
        a.write_volatile(0xc0);
        require(
            a.add(10).read_volatile() == 0xa5 && b.read_volatile() == pattern(0),
            38,
        );
        shared.add(10).write_volatile(0xa6);
        require(
            a.add(10).read_volatile() == 0xa5
                && b.add(10).read_volatile() == 0xa6
                && ro.add(10).read_volatile() == 0xa6,
            39,
        );
        b.add(1).write_volatile(0xc1);
        require(
            a.add(1).read_volatile() == pattern(1) && ro.add(1).read_volatile() == pattern(1),
            40,
        );
        cross_process();
        require(
            a.read_volatile() == 0xc0
                && b.read_volatile() == pattern(0)
                && shared.read_volatile() == pattern(0),
            41,
        );
        // A kernel copy to a COW destination must split before writing;
        // the request spans two previously shared pages.
        let dest = 2 * PAGE + PAGE - 6;
        read(reader, PAGE, a.add(dest), 32, 42);
        for i in 0..32 {
            require(
                a.add(dest + i).read_volatile() == pattern(PAGE + i)
                    && shared.add(dest + i).read_volatile() == pattern(dest + i),
                43,
            );
        }
        let m = query(a.add(2 * PAGE), 44);
        require(
            m.kind == 0x40000
                && m.allocation_protect == 8
                && m.protect == 4
                && m.region_size == 2 * PAGE,
            45,
        );
        let tail = MapViewOfFile(h, 1, 0, 65536, 3).cast::<u8>();
        require(!tail.is_null(), 46);
        tail.add(2).write_volatile(0xd0);
        require(ro.add(65538).read_volatile() == pattern(65538), 47);
        require(
            FlushViewOfFile(a.cast(), 0) != 0
                && FlushViewOfFile(tail.cast(), 3) != 0
                && FlushViewOfFile(shared.cast(), 0) != 0
                && FlushFileBuffers(writer) != 0,
            48,
        );
        let mut value = [0];
        read(reader, 0, value.as_mut_ptr(), 1, 49);
        require(value[0] == pattern(0), 50);
        require(
            CloseHandle(reader) != 0
                && CloseHandle(writer) != 0
                && CloseHandle(h) != 0
                && CloseHandle(rw) != 0,
            51,
        );
        require(
            a.read_volatile() == 0xc0 && b.add(1).read_volatile() == 0xc1,
            52,
        );
        require(
            UnmapViewOfFile(tail.cast()) != 0
                && UnmapViewOfFile(b.cast()) != 0
                && UnmapViewOfFile(shared.cast()) != 0
                && UnmapViewOfFile(ro.cast()) != 0,
            53,
        );
        // Leave a private view with an unmaterialized tail and copied pages.
    }
}
unsafe fn verify(path: &[u16]) {
    unsafe {
        let f = open(path, 0x80000000, 3);
        let mut size = 0;
        require(
            GetFileSizeEx(f, &mut size) != 0 && size == LENGTH as i64,
            60,
        );
        let mut data = [0u8; PAGE];
        for at in (0..LENGTH).step_by(PAGE) {
            let count = (LENGTH - at).min(PAGE);
            read(f, at, data.as_mut_ptr(), count, 61);
            for (i, b) in data[..count].iter().enumerate() {
                require(*b == expected(at + i), 62);
            }
        }
        require(CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0, 63);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    require(!arg.is_empty(), 90);
    let (mode, _) = command::argument(&tail[rest..]);
    let path = command::terminated(&arg);
    unsafe {
        if arg == "child".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            child();
        } else if mode == "verify".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            verify(&path);
        } else {
            anonymous();
            file(&path);
        }
        ExitProcess(0);
    }
}
