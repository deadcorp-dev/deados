//! Demand-backed section residency and coherence on native NT and DeadOS.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};

const PAGE: usize = 4096;
const BYTES: usize = 1024 * 1024;
const LENGTH: usize = BYTES - 3;
const INVALID: Handle = usize::MAX as Handle;
const MARK: usize = 180 * PAGE + 9;
const SOURCE: usize = 192 * PAGE - 4;
const TARGET: usize = 210 * PAGE + 10;
const DEST: usize = 220 * PAGE - 3;
const PRIVATE_DEST: usize = 230 * PAGE - 4;
const DATA: [u8; 8] = [0x41, 0x52, 0x63, 0x74, 0x85, 0x96, 0xa7, 0xb8];

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn memory() -> ProcessMemory {
    let mut m: ProcessMemory = unsafe { core::mem::zeroed() };
    m.size = size_of::<ProcessMemory>() as u32;
    require(
        unsafe {
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut m,
                size_of::<ProcessMemory>() as u32,
            )
        } != 0,
        1,
    );
    m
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
unsafe fn file(path: &[u16], access: u32, disposition: u32) -> Handle {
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
    require(f != INVALID && !f.is_null(), 2);
    f
}
unsafe fn write(f: Handle, offset: usize, data: *const u8, count: usize, code: u32) {
    unsafe {
        let mut got = 0;
        require(SetFilePointerEx(f, offset as i64, null_mut(), 0) != 0, code);
        require(
            WriteFile(f, data.cast(), count as u32, &mut got, null_mut()) != 0
                && got == count as u32,
            code,
        );
    }
}
unsafe fn read(f: Handle, offset: usize, data: *mut u8, count: usize, code: u32) {
    unsafe {
        let mut got = 0;
        require(SetFilePointerEx(f, offset as i64, null_mut(), 0) != 0, code);
        require(
            ReadFile(f, data.cast(), count as u32, &mut got, null_mut()) != 0
                && got == count as u32,
            code,
        );
    }
}
fn expected(i: usize) -> u8 {
    match i {
        0 => 0x21,
        MARK => 0x57,
        x if x == LENGTH - 1 => 0x63,
        x if (SOURCE..SOURCE + DATA.len()).contains(&x) => DATA[x - SOURCE],
        x if (TARGET..TARGET + DATA.len()).contains(&x) => DATA[x - TARGET],
        x if (DEST..DEST + DATA.len()).contains(&x) => DATA[x - DEST],
        _ => 0,
    }
}
unsafe fn anonymous() {
    unsafe {
        let _ = memory();
        let section = CreateFileMappingW(INVALID, null(), 4, 0, BYTES as u32, null());
        require(!section.is_null(), 3);
        let before = memory();
        let a = MapViewOfFile(section, 2, 0, 0, 0).cast::<u8>();
        require(!a.is_null(), 4);
        let after = memory();
        require(after.working_set < before.working_set + BYTES / 2, 5);
        let m = query(a, 6);
        require(
            m.kind == 0x40000 && m.state == 0x1000 && m.region_size == BYTES && m.protect == 4,
            7,
        );
        let b = MapViewOfFile(section, 4, 0, 0, 0).cast::<u8>();
        require(!b.is_null(), 8);
        for at in (0..BYTES / 2).step_by(PAGE) {
            require(a.add(at).read_volatile() == 0, 9);
            a.add(at).write_volatile((at / PAGE + 1) as u8);
        }
        let touched = memory();
        require(touched.working_set >= after.working_set + BYTES / 4, 10);
        for at in (0..BYTES / 2).step_by(PAGE) {
            require(b.add(at).read_volatile() == (at / PAGE + 1) as u8, 11);
        }
        require(b.add(BYTES - 1).read_volatile() == 0, 12);
        require(
            CloseHandle(section) != 0
                && UnmapViewOfFile(a.cast()) != 0
                && UnmapViewOfFile(b.cast()) != 0,
            13,
        );
    }
}
unsafe fn create(path: &[u16]) {
    unsafe {
        let f = file(path, 0xc0000000, 1);
        require(
            SetFilePointerEx(f, LENGTH as i64, null_mut(), 0) != 0 && SetEndOfFile(f) != 0,
            20,
        );
        write(f, 0, [0x21].as_ptr(), 1, 21);
        write(f, SOURCE, DATA.as_ptr(), DATA.len(), 22);
        write(f, LENGTH - 1, [0x63].as_ptr(), 1, 23);
        let section = CreateFileMappingW(f, null(), 4, 0, 0, null());
        require(!section.is_null(), 24);
        let before = memory();
        let a = MapViewOfFile(section, 2, 0, 0, 0).cast::<u8>();
        require(!a.is_null(), 25);
        let after = memory();
        require(after.working_set < before.working_set + BYTES / 2, 26);
        let m = query(a, 27);
        require(
            m.kind == 0x40000 && m.state == 0x1000 && m.region_size == BYTES && m.protect == 4,
            28,
        );
        require(FlushViewOfFile(a.cast(), 0) != 0, 29);
        require(memory().working_set < before.working_set + BYTES / 2, 30);
        for at in (0..BYTES / 2).step_by(PAGE) {
            require(a.add(at).read_volatile() == expected(at), 31);
        }
        let touched = memory();
        require(touched.working_set >= after.working_set + BYTES / 4, 32);
        require(touched.page_faults.wrapping_sub(after.page_faults) != 0, 33);
        let reader = file(path, 0x80000000, 3);
        let second = CreateFileMappingW(reader, null(), 2, 0, 0, null());
        require(!second.is_null(), 34);
        let b = MapViewOfFile(second, 4, 0, 0, 0).cast::<u8>();
        let c = MapViewOfFile(second, 1, 0, 0, 0).cast::<u8>();
        require(!b.is_null() && !c.is_null(), 35);
        // Buffered write to a page that has never had a view access.
        write(f, MARK, [0x46].as_ptr(), 1, 36);
        require(b.add(MARK).read_volatile() == 0x46, 37);
        a.add(MARK).write_volatile(0x57);
        require(
            b.add(MARK).read_volatile() == 0x57 && c.add(MARK).read_volatile() == 0x57,
            38,
        );
        c.add(MARK).write_volatile(0xe7);
        require(
            a.add(MARK).read_volatile() == 0x57 && b.add(MARK).read_volatile() == 0x57,
            39,
        );

        // Kernel captures from nonresident mapped source across two pages.
        write(f, TARGET, a.add(SOURCE), DATA.len(), 40);
        for i in 0..DATA.len() {
            require(b.add(TARGET + i).read_volatile() == DATA[i], 41);
        }

        // Kernel output into a nonresident shared destination across two pages.
        read(reader, TARGET, a.add(DEST), DATA.len(), 42);
        for i in 0..DATA.len() {
            require(b.add(DEST + i).read_volatile() == DATA[i], 43);
        }

        // Kernel output into COW pages materializes private copies only.
        read(reader, TARGET, c.add(PRIVATE_DEST), DATA.len(), 44);
        for i in 0..DATA.len() {
            require(
                c.add(PRIVATE_DEST + i).read_volatile() == DATA[i]
                    && b.add(PRIVATE_DEST + i).read_volatile() == 0,
                45,
            );
        }
        require(query(c.add(PRIVATE_DEST), 46).protect == 4, 47);
        require(
            b.add(LENGTH - 1).read_volatile() == 0x63 && b.add(LENGTH).read_volatile() == 0,
            48,
        );
        require(
            FlushFileBuffers(f) != 0 && FlushViewOfFile(a.cast(), 0) != 0,
            49,
        );
        require(
            CloseHandle(second) != 0
                && CloseHandle(section) != 0
                && CloseHandle(reader) != 0
                && CloseHandle(f) != 0,
            50,
        );
        require(
            UnmapViewOfFile(b.cast()) != 0 && UnmapViewOfFile(c.cast()) != 0,
            51,
        );
        // Exit while some shared backing and view leaves remain pending.
    }
}
unsafe fn verify(path: &[u16]) {
    unsafe {
        let f = file(path, 0x80000000, 3);
        let mut len = 0;
        require(GetFileSizeEx(f, &mut len) != 0 && len == LENGTH as i64, 60);
        let mut block = [0u8; PAGE];
        for at in (0..LENGTH).step_by(PAGE) {
            let count = (LENGTH - at).min(PAGE);
            read(f, at, block.as_mut_ptr(), count, 61);
            for (i, b) in block[..count].iter().enumerate() {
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
        if mode == "verify".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            verify(&path);
        } else {
            anonymous();
            create(&path);
        }
        ExitProcess(0);
    }
}
