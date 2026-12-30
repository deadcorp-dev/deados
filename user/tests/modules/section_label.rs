//! Exercise self-relative section policy on Windows and DeadOS.
#![no_std]
#![no_main]

use win32::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    let mut name = *b"Local\\DeadOSLabel00000000\0";
    let pid = unsafe { GetCurrentProcessId() };
    for i in 0..8 {
        name[name.len() - 2 - i] = b"0123456789abcdef"[((pid >> (4 * i)) & 15) as usize];
    }
    let wide = name.map(u16::from);
    let name = wide.as_ptr();
    // An untrusted or low mandatory label followed by an explicit DACL.
    // Test a full grant, a read-only grant and a deny before a full grant.
    for (level, mask, deny, base) in [
        (0, 0x10000000u32, false, 0),
        (0x1000, 4, false, 20),
        (0x1000, 0x10000000, true, 40),
    ] {
        let mut sd = [
            0x80140001, 0, 0, 20, 48, 0x1c0002, 1, 0x140011, 1, 0x101, 0x10000000, level, 0x300002,
            2, // Deny Everyone FILE_MAP_WRITE or allow Local Service GENERIC_ALL.
            0x140000, 0x10000000, 0x101, 0x05000000, 19,
            // Allow Everyone the requested mask.
            0x140000, mask, 0x101, 0x01000000, 0,
        ];
        if deny {
            sd[14] = 0x140001;
            sd[15] = 2;
            sd[17] = 0x01000000;
            sd[18] = 0;
        }
        let attrs = SecurityAttributes {
            length: size_of::<SecurityAttributes>() as u32,
            descriptor: sd.as_mut_ptr().cast(),
            inherit: 0,
        };
        unsafe {
            let first = CreateFileMappingW(
                usize::MAX as Handle,
                (&raw const attrs).cast(),
                4,
                0,
                1024,
                name,
            );
            require(!first.is_null() && GetLastError() == 0, base + 1);
            // Changes to the caller's DACL must not change later access.
            sd[14] = 0x140000;
            sd[15] = 4;
            sd[20] = if mask == 4 || deny { 0x10000000 } else { 4 };
            core::hint::black_box(&sd);
            let write = MapViewOfFile(first, 2, 0, 0, 1024).cast::<u32>();
            require(!write.is_null(), base + 2);
            write.write_volatile(19);
            let second = OpenFileMappingW(4, 0, name);
            require(!second.is_null(), base + 3);
            let read = MapViewOfFile(second, 4, 0, 0, 1024).cast::<u32>();
            require(!read.is_null() && read.read_volatile() == 19, base + 4);
            let writer = OpenFileMappingW(2, 0, name);
            if mask == 4 || deny {
                require(writer.is_null() && GetLastError() == 5, base + 5);
                let duplicate =
                    CreateFileMappingW(usize::MAX as Handle, core::ptr::null(), 4, 0, 1024, name);
                require(duplicate.is_null() && GetLastError() == 5, base + 6);
            } else {
                require(!writer.is_null() && CloseHandle(writer) != 0, base + 7);
            }
            require(
                UnmapViewOfFile(write.cast()) != 0 && CloseHandle(first) != 0,
                base + 8,
            );
            require(read.read_volatile() == 19, base + 9);
            require(
                UnmapViewOfFile(read.cast()) != 0 && CloseHandle(second) != 0,
                base + 10,
            );
            require(
                OpenFileMappingW(4, 0, name).is_null() && GetLastError() == 2,
                base + 11,
            );

            // Reuse the now-free name for a dispatcher object. Keep a
            // SYNCHRONIZE grant even when the caller cannot signal it.
            sd[14] = if deny { 0x140001 } else { 0x140000 };
            sd[15] = if deny { 2 } else { 0x10000000 };
            sd[20] = if mask == 4 { 0x100000 } else { mask };
            let event = CreateEventW((&raw const attrs).cast(), 1, 0, name);
            require(!event.is_null() && GetLastError() == 0, base + 12);
            sd[14] = 0x140000;
            sd[20] = 0x10000000;
            core::hint::black_box(&sd);
            let wait = OpenEventW(0x100000, 0, name);
            require(
                !wait.is_null() && WaitForSingleObject(wait, 0) == 258,
                base + 13,
            );
            let modify = OpenEventW(2, 0, name);
            if mask == 4 || deny {
                require(modify.is_null() && GetLastError() == 5, base + 14);
                require(SetEvent(event) != 0, base + 15);
            } else {
                require(
                    !modify.is_null() && SetEvent(modify) != 0 && CloseHandle(modify) != 0,
                    base + 16,
                );
            }
            require(WaitForSingleObject(wait, 0) == 0, base + 17);
            require(CloseHandle(wait) != 0 && CloseHandle(event) != 0, base + 18);
            require(
                OpenEventW(0x100000, 0, name).is_null() && GetLastError() == 2,
                base + 19,
            );
        }
    }
    unsafe { ExitProcess(0) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
