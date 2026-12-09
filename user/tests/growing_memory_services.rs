//! Scalable private address-space commitments and elastic disk refaults.
//! The common modes run unchanged on native NT. "strict" checks DeadOS
//! metadata allocation/lifetime policy rather than a Windows threshold.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};
const PAGE: usize = 4096;
const MIB: usize = 1024 * 1024;
const SIZE: usize = 32 * MIB;
const HOLE: usize = 8 * MIB;
const INVALID: Handle = usize::MAX as Handle;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn query(p: *mut u8, state: u32, bytes: usize, protect: u32, code: u32) {
    let mut m = MemoryBasicInformation::default();
    require(
        unsafe { VirtualQuery(p.cast(), &mut m, size_of::<MemoryBasicInformation>()) }
            == size_of::<MemoryBasicInformation>(),
        code,
    );
    require(
        m.state == state && m.region_size == bytes && (state != 0x1000 || m.protect == protect),
        code,
    );
}
unsafe fn available() -> usize {
    let mut info = PerformanceInformation::default();
    require(
        unsafe { K32GetPerformanceInfo(&mut info, size_of::<PerformanceInformation>() as u32) }
            != 0,
        1,
    );
    info.physical_available
}
fn marker(i: usize) -> u8 {
    (i % 251 + 1) as u8
}
unsafe fn memory(strict: bool) {
    unsafe {
        let before = if strict { available() } else { 0 };
        let p = VirtualAlloc(null_mut(), SIZE, 0x2000, 4).cast::<u8>();
        require(!p.is_null(), 2);
        query(p, 0x2000, SIZE, 0, 3);
        if strict {
            require(available() + 4 >= before, 4);
        }
        require(VirtualAlloc(p.cast(), SIZE, 0x1000, 4) == p.cast(), 5);
        query(p, 0x1000, SIZE, 4, 6);
        if strict {
            let after = available();
            // 128 metadata groups, but no user PFNs for untouched pages.
            require(after + 160 >= before && after + 96 <= before, 7);
        }
        // Touch every page through the old 4096-page boundary, including
        // page groups and hardware leaf-table boundaries.
        for i in 0..SIZE / PAGE {
            let at = p.add(i * PAGE);
            require(at.read_volatile() == 0, 8);
            at.write_volatile(marker(i));
            at.add(PAGE - 1).write_volatile(marker(i) ^ 0xff);
        }
        for i in 0..SIZE / PAGE {
            require(
                p.add(i * PAGE).read_volatile() == marker(i)
                    && p.add((i + 1) * PAGE - 1).read_volatile() == marker(i) ^ 0xff,
                9,
            );
        }
        let middle = p.add(HOLE);
        require(VirtualFree(middle.cast(), HOLE, 0x4000) != 0, 10);
        query(middle, 0x2000, HOLE, 0, 11);
        require(
            p.add(HOLE - 1).read_volatile() == marker(HOLE / PAGE - 1) ^ 0xff
                && p.add(2 * HOLE).read_volatile() == marker(2 * HOLE / PAGE),
            12,
        );
        require(
            VirtualAlloc(middle.cast(), HOLE, 0x1000, 4) == middle.cast(),
            13,
        );
        for i in 0..HOLE / PAGE {
            let at = middle.add(i * PAGE);
            require(
                at.read_volatile() == 0 && at.add(PAGE - 1).read_volatile() == 0,
                14,
            );
            at.write_volatile(marker(i) ^ 0x55);
        }
        // Recommit an already committed range; bytes must survive.
        require(VirtualAlloc(p.cast(), SIZE, 0x1000, 4) == p.cast(), 15);
        require(middle.read_volatile() == marker(0) ^ 0x55, 16);
        let mut old = 0;
        require(
            VirtualProtect(p.add(16 * MIB).cast(), 2 * MIB, 2, &mut old) != 0 && old == 4,
            17,
        );
        query(p.add(16 * MIB), 0x1000, 2 * MIB, 2, 18);
        require(
            p.add(16 * MIB).read_volatile() == marker(16 * MIB / PAGE),
            19,
        );
        // Protection failure over holes leaves the remaining range intact.
        require(VirtualFree(middle.cast(), HOLE, 0x4000) != 0, 20);
        require(VirtualProtect(p.cast(), SIZE, 2, &mut old) == 0, 21);
        query(p, 0x1000, HOLE, 4, 22);
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 23);
        if strict {
            Sleep(100);
            require(available() + 8 >= before, 24);
        }
        let second = VirtualAlloc(null_mut(), SIZE, 0x3000, 4).cast::<u8>();
        require(!second.is_null(), 25);
        require(
            second.read_volatile() == 0 && second.add(SIZE - 1).read_volatile() == 0,
            26,
        );
        require(VirtualFree(second.cast(), 0, 0x8000) != 0, 27);
    }
}
unsafe fn elastic(path: &[u16]) {
    unsafe {
        const LENGTH: usize = 3 * MIB + 17;
        let p = VirtualAlloc(null_mut(), LENGTH, 0x3000, 4).cast::<u8>();
        require(!p.is_null(), 30);
        for i in 0..LENGTH {
            p.add(i).write(((i * 17 + i / PAGE * 37 + 11) % 251) as u8);
        }
        let h = CreateFileW(path.as_ptr(), 0xc0000000, 7, null(), 1, 0x80, null_mut());
        require(h != INVALID && !h.is_null(), 31);
        let mut done = 0;
        require(
            WriteFile(h, p.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                && done == LENGTH as u32,
            32,
        );
        require(FlushFileBuffers(h) != 0, 33);
        p.write_bytes(0x5a, LENGTH);
        // More than 256 private pages become nonresident. The next kernel
        // output must admit the complete destination before changing it.
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 34);
        require(SetFilePointerEx(h, 0, null_mut(), 0) != 0, 35);
        require(
            ReadFile(h, p.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                && done == LENGTH as u32,
            36,
        );
        for i in 0..LENGTH {
            require(
                p.add(i).read() == ((i * 17 + i / PAGE * 37 + 11) % 251) as u8,
                37,
            );
        }
        // Repeat after another trim to exercise slot/PFN reuse.
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 38);
        require(SetFilePointerEx(h, 0, null_mut(), 0) != 0, 39);
        require(
            ReadFile(h, p.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                && done == LENGTH as u32,
            40,
        );
        for i in 0..LENGTH {
            require(
                p.add(i).read() == ((i * 17 + i / PAGE * 37 + 11) % 251) as u8,
                41,
            );
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 42);
        require(CloseHandle(h) != 0 && DeleteFileW(path.as_ptr()) != 0, 43);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    let (mode, _) = command::argument(&tail[rest..]);
    unsafe {
        if mode.iter().copied().eq("elastic".encode_utf16()) {
            require(!arg.is_empty(), 90);
            elastic(&command::terminated(&arg));
        } else {
            memory(arg.iter().copied().eq("strict".encode_utf16()));
        }
        ExitProcess(0)
    }
}
