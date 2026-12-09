//! Expanded paging capacity: byte-exact multi-megabyte transfers and low-RAM
//! refaults. Strict modes assert DeadOS capacity policy, not Windows quotas.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};
const PAGE: usize = 4096;
const MIB: usize = 1024 * 1024;
const LENGTH: usize = 6 * MIB + 17;
const SIZE: usize = 16 * MIB;
const INVALID: Handle = usize::MAX as Handle;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn performance() -> PerformanceInformation {
    let mut info = PerformanceInformation::default();
    require(
        unsafe { K32GetPerformanceInfo(&mut info, size_of::<PerformanceInformation>() as u32) }
            != 0,
        1,
    );
    info
}
unsafe fn working_set() -> usize {
    let mut info: ProcessMemory = unsafe { core::mem::zeroed() };
    let size = size_of::<ProcessMemory>() as u32;
    info.size = size;
    require(
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut info, size) } != 0,
        2,
    );
    info.working_set
}
fn byte(i: usize) -> u8 {
    ((i * 17 + i / PAGE * 37 + 11) % 251) as u8
}
unsafe fn transfer(path: &[u16], strict: bool) {
    unsafe {
        let p = VirtualAlloc(null_mut(), LENGTH, 0x3000, 4).cast::<u8>();
        require(!p.is_null(), 10);
        for i in 0..LENGTH {
            p.add(i).write(byte(i));
        }
        let h = CreateFileW(path.as_ptr(), 0xc0000000, 7, null(), 1, 0x80, null_mut());
        require(h != INVALID && !h.is_null(), 11);
        let mut done = 0;
        require(
            WriteFile(h, p.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                && done == LENGTH as u32,
            12,
        );
        require(FlushFileBuffers(h) != 0, 13);
        p.write_bytes(0x5a, LENGTH);
        let before = working_set();
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 14);
        let after = working_set();
        if strict {
            // A 1023-slot paging device cannot evict this much private data.
            require(before.saturating_sub(after) > 5 * MIB, 15);
            require(performance().commit_limit >= 65_535, 16);
        }
        require(SetFilePointerEx(h, 0, null_mut(), 0) != 0, 17);
        require(
            ReadFile(h, p.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                && done == LENGTH as u32,
            18,
        );
        for i in 0..LENGTH {
            require(p.add(i).read() == byte(i), 19);
        }
        for i in 0..LENGTH {
            p.add(i).write(byte(i) ^ 0xa7);
        }
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 20);
        require(SetFilePointerEx(h, 0, null_mut(), 0) != 0, 21);
        require(
            WriteFile(h, p.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                && done == LENGTH as u32,
            22,
        );
        require(FlushFileBuffers(h) != 0 && CloseHandle(h) != 0, 23);
        let h = CreateFileW(path.as_ptr(), 0x80000000, 7, null(), 3, 0x80, null_mut());
        require(h != INVALID && !h.is_null(), 24);
        require(
            ReadFile(h, p.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                && done == LENGTH as u32,
            25,
        );
        for i in 0..LENGTH {
            require(p.add(i).read() == byte(i) ^ 0xa7, 26);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 27);
        require(CloseHandle(h) != 0 && DeleteFileW(path.as_ptr()) != 0, 28);
    }
}
fn marker(i: usize) -> u8 {
    (i % 251 + 1) as u8
}
unsafe fn pressure(strict: bool) {
    unsafe {
        let before = performance();
        if strict {
            require(before.physical_available + 1023 < SIZE / PAGE, 30);
            require(before.commit_limit >= 65_535, 31);
        }
        let p = VirtualAlloc(null_mut(), SIZE, 0x3000, 4).cast::<u8>();
        require(!p.is_null(), 32);
        for i in 0..SIZE / PAGE {
            let at = p.add(i * PAGE);
            require(
                at.read_volatile() == 0 && at.add(PAGE - 1).read_volatile() == 0,
                33,
            );
            at.write_volatile(marker(i));
            at.add(PAGE - 1).write_volatile(marker(i) ^ 0xff);
        }
        Sleep(2000);
        for i in 0..SIZE / PAGE {
            require(
                p.add(i * PAGE).read_volatile() == marker(i)
                    && p.add((i + 1) * PAGE - 1).read_volatile() == marker(i) ^ 0xff,
                34,
            );
        }
        const START: usize = SIZE - 4 * MIB;
        const HOLE: usize = 2 * MIB;
        let middle = p.add(START);
        require(VirtualFree(middle.cast(), HOLE, 0x4000) != 0, 35);
        require(
            p.add(START - 1).read_volatile() == marker(START / PAGE - 1) ^ 0xff
                && p.add(START + HOLE).read_volatile() == marker((START + HOLE) / PAGE),
            36,
        );
        require(
            VirtualAlloc(middle.cast(), HOLE, 0x1000, 4) == middle.cast(),
            37,
        );
        for i in 0..HOLE / PAGE {
            let at = middle.add(i * PAGE);
            require(
                at.read_volatile() == 0 && at.add(PAGE - 1).read_volatile() == 0,
                38,
            );
            at.write_volatile(marker(i));
        }
        for i in 0..HOLE / PAGE {
            require(middle.add(i * PAGE).read_volatile() == marker(i), 39);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 40);
    }
}

/// Run fault mode only on a disposable paging device with a one-shot write
/// or flush EIO in the first batch. Native mode tests the same data lifetime
/// without injecting an error or assuming the internal batch policy.
unsafe fn rollback(injected: bool) {
    unsafe {
        const BYTES: usize = 64 * PAGE;
        let p = VirtualAlloc(null_mut(), BYTES, 0x3000, 4).cast::<u8>();
        require(!p.is_null(), 50);
        for i in 0..BYTES {
            p.add(i).write(byte(i));
        }
        if injected {
            let before = working_set();
            require(K32EmptyWorkingSet(GetCurrentProcess()) == 0, 51);
            require(GetLastError() != 0, 52);
            // No page in the failed first batch has lost its resident PFN.
            require(working_set() == before, 53);
            for i in 0..BYTES {
                require(p.add(i).read() == byte(i), 54);
            }
        }
        // Rewrite the candidate bytes. The retry must overwrite even a
        // slot whose earlier failed write had reached persistent storage.
        for i in 0..BYTES {
            p.add(i).write(byte(i) ^ 0x6d);
        }
        let before = working_set();
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 55);
        if injected {
            require(before.saturating_sub(working_set()) >= BYTES, 56);
        }
        for i in 0..BYTES {
            require(p.add(i).read() == byte(i) ^ 0x6d, 57);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 58);
    }
}

/// Isolate repeated private trims/refaults from ordinary filesystem I/O.
unsafe fn trim_only(strict: bool) {
    unsafe {
        let p = VirtualAlloc(null_mut(), SIZE, 0x3000, 4).cast::<u8>();
        require(!p.is_null(), 60);
        for seed in [0x17, 0xc9] {
            for i in 0..SIZE / PAGE {
                let at = p.add(i * PAGE);
                at.write_volatile(marker(i) ^ seed);
                at.add(PAGE - 1).write_volatile(marker(i) ^ !seed);
            }
            let before = working_set();
            require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 61);
            if strict {
                require(before.saturating_sub(working_set()) >= SIZE, 62);
            }
            for i in 0..SIZE / PAGE {
                let at = p.add(i * PAGE);
                require(
                    at.read_volatile() == marker(i) ^ seed
                        && at.add(PAGE - 1).read_volatile() == marker(i) ^ !seed,
                    63,
                );
            }
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 64);
    }
}

unsafe fn check_page(p: *const u8, index: usize, code: u32) {
    unsafe {
        let at = index * PAGE;
        require(
            p.add(at).read_volatile() == byte(at)
                && p.add(at + PAGE - 1).read_volatile() == byte(at + PAGE - 1),
            code,
        );
    }
}

/// Exercise direction detection, protection and unmapped boundaries,
/// random access, and exact bytes after refault. The strict counts are
/// DeadOS's bounded read-ahead policy, not Windows working-set guarantees.
unsafe fn read_ahead(strict: bool) {
    unsafe {
        const PAGES: usize = 64;
        const BYTES: usize = PAGES * PAGE;
        let p = VirtualAlloc(null_mut(), BYTES, 0x3000, 4).cast::<u8>();
        require(!p.is_null(), 65);
        for i in 0..BYTES {
            p.add(i).write(byte(i));
        }
        let mut old = 0;
        require(
            VirtualProtect(p.add(8 * PAGE).cast(), PAGE, 1, &mut old) != 0 && old == 4,
            66,
        );
        require(VirtualFree(p.add(32 * PAGE).cast(), PAGE, 0x4000) != 0, 67);
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 68);
        let trimmed = working_set();
        check_page(p, 0, 69);
        check_page(p, 1, 70);
        if strict {
            // Two adjacent demands should load pages 0..7, not the
            // protected ninth page or the page beyond it.
            require(working_set().saturating_sub(trimmed) == 8 * PAGE, 71);
        }
        let mut info = MemoryBasicInformation::default();
        require(
            VirtualQuery(
                p.add(8 * PAGE).cast(),
                &mut info,
                size_of::<MemoryBasicInformation>(),
            ) == size_of::<MemoryBasicInformation>()
                && info.protect == 1
                && info.state == 0x1000,
            72,
        );
        require(
            VirtualQuery(
                p.add(32 * PAGE).cast(),
                &mut info,
                size_of::<MemoryBasicInformation>(),
            ) == size_of::<MemoryBasicInformation>()
                && info.state == 0x2000,
            73,
        );
        require(
            VirtualProtect(p.add(8 * PAGE).cast(), PAGE, 4, &mut old) != 0 && old == 1,
            74,
        );
        check_page(p, 8, 75);
        let hole = p.add(32 * PAGE);
        require(
            VirtualAlloc(hole.cast(), PAGE, 0x1000, 4) == hole.cast(),
            76,
        );
        for i in 0..PAGE {
            require(hole.add(i).read() == 0, 77);
            hole.add(i).write(byte(32 * PAGE + i));
        }
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 78);
        let trimmed = working_set();
        for i in [0, 16, 32, 48] {
            check_page(p, i, 79);
        }
        if strict {
            require(working_set().saturating_sub(trimmed) == 4 * PAGE, 80);
        }
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 81);
        let trimmed = working_set();
        check_page(p, 63, 82);
        check_page(p, 62, 83);
        if strict {
            // The first isolated demand is followed by an eight-page run
            // beginning at the second demand (one required, seven ahead).
            require(working_set().saturating_sub(trimmed) == 9 * PAGE, 84);
        }
        for i in 0..BYTES {
            require(p.add(i).read() == byte(i), 85);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 86);
    }
}

/// A required kernel output group must fail before it modifies any bytes
/// when a paging read fails. Use a separate disposable EIO-injected disk.
unsafe fn output_recovery(path: &[u16], injected: bool) {
    unsafe {
        const BYTES: usize = 64 * PAGE;
        let p = VirtualAlloc(null_mut(), BYTES, 0x3000, 4).cast::<u8>();
        require(!p.is_null(), 100);
        for i in 0..BYTES {
            p.add(i).write(byte(i));
        }
        let h = CreateFileW(path.as_ptr(), 0xc0000000, 7, null(), 1, 0x80, null_mut());
        require(h != INVALID && !h.is_null(), 101);
        let mut done = 0;
        require(
            WriteFile(h, p.cast(), BYTES as u32, &mut done, null_mut()) != 0
                && done == BYTES as u32,
            102,
        );
        require(FlushFileBuffers(h) != 0, 103);
        p.write_bytes(0x5a, BYTES);
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 104);
        require(SetFilePointerEx(h, 0, null_mut(), 0) != 0, 105);
        if injected {
            require(
                ReadFile(h, p.cast(), BYTES as u32, &mut done, null_mut()) == 0 && done == 0,
                106,
            );
            for i in 0..BYTES {
                require(p.add(i).read() == 0x5a, 107);
            }
            require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 108);
            require(SetFilePointerEx(h, 0, null_mut(), 0) != 0, 109);
        }
        require(
            ReadFile(h, p.cast(), BYTES as u32, &mut done, null_mut()) != 0 && done == BYTES as u32,
            110,
        );
        for i in 0..BYTES {
            require(p.add(i).read() == byte(i), 111);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 112);
        require(CloseHandle(h) != 0 && DeleteFileW(path.as_ptr()) != 0, 113);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    let (mode, _) = command::argument(&tail[rest..]);
    unsafe {
        let low = arg.iter().copied().eq("pressure".encode_utf16());
        let common = arg.iter().copied().eq("pressure-common".encode_utf16());
        let injected = arg.iter().copied().eq("rollback".encode_utf16());
        let rollback_common = arg.iter().copied().eq("rollback-common".encode_utf16());
        let trim = arg.iter().copied().eq("trim-only".encode_utf16());
        let trim_common = arg.iter().copied().eq("trim-common".encode_utf16());
        let ahead = arg.iter().copied().eq("read-ahead".encode_utf16());
        let ahead_common = arg.iter().copied().eq("read-ahead-common".encode_utf16());
        let output_fault = mode.iter().copied().eq("output-fault".encode_utf16());
        let output_common = mode.iter().copied().eq("output-common".encode_utf16());
        let strict = mode.iter().copied().eq("strict".encode_utf16());
        if low || strict || injected || ahead || output_fault {
            Sleep(500);
        }
        if low || common {
            pressure(low);
        } else if injected || rollback_common {
            rollback(injected);
        } else if trim || trim_common {
            trim_only(trim);
        } else if ahead || ahead_common {
            read_ahead(ahead);
        } else if output_fault || output_common {
            require(!arg.is_empty(), 90);
            output_recovery(&command::terminated(&arg), output_fault);
        } else {
            require(!arg.is_empty(), 90);
            transfer(&command::terminated(&arg), strict);
        }
        ExitProcess(0)
    }
}
