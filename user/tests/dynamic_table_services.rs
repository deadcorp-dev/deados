//! Hardware table growth, sparse-branch retirement and dense commitment.
//! The same functional modes run on native NT; strict mode additionally
//! checks DeadOS physical-accounting policy.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::null_mut;
use win32::{command, *};

const PAGE: usize = 4096;
const MIB: usize = 1024 * 1024;
const STRIDE: usize = 2 * MIB;
const COUNT: usize = 96;
const DENSE: usize = 128 * MIB;
const GROUP: usize = 256 * 1024;
const HOLE: usize = 32 * MIB;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn marker(i: usize, seed: usize) -> u8 {
    ((i * 19 + seed * 43) % 251 + 1) as u8
}
unsafe fn query(p: *mut u8, state: u32, size: Option<usize>, protection: Option<u32>, code: u32) {
    let mut m = MemoryBasicInformation::default();
    require(
        unsafe { VirtualQuery(p.cast(), &mut m, size_of::<MemoryBasicInformation>()) }
            == size_of::<MemoryBasicInformation>(),
        code,
    );
    require(
        m.state == state
            && size.is_none_or(|n| m.region_size == n)
            && protection.is_none_or(|v| m.protect == v),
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
unsafe fn sparse(strict: bool) {
    unsafe {
        if strict {
            Sleep(500);
        }
        let initial = if strict { available() } else { 0 };
        // Each reservation occupies a different PML4 branch. Simultaneous
        // sparse leaves exceed the old 64-table pool; sequential iterations
        // cannot succeed merely by accumulating unused table links.
        for seed in 1..=3 {
            let base = (0x10000000000usize * seed) as *mut u8;
            let p = VirtualAlloc(base.cast(), COUNT * STRIDE, 0x2000, 4).cast::<u8>();
            require(p == base, 2);
            query(p, 0x2000, Some(COUNT * STRIDE), None, 3);
            let reserved = if strict { available() } else { 0 };
            if strict {
                require(reserved + 8 >= initial, 4);
            }
            for i in 0..COUNT {
                let at = p.add(i * STRIDE);
                require(VirtualAlloc(at.cast(), PAGE, 0x1000, 4) == at.cast(), 5);
            }
            if strict {
                let after = available();
                // 96 metadata pages, 96 leaf tables plus two parents.
                require(after + 210 >= reserved && after + 180 <= reserved, 6);
            }
            for i in 0..COUNT {
                let at = p.add(i * STRIDE);
                require(
                    at.read_volatile() == 0 && at.add(PAGE - 1).read_volatile() == 0,
                    7,
                );
                at.write_volatile(marker(i, seed));
                at.add(PAGE - 1).write_volatile(marker(i, seed) ^ 0xff);
                query(at, 0x1000, Some(PAGE), Some(4), 8);
            }
            let before = if strict { available() } else { 0 };
            for i in (0..COUNT).step_by(2) {
                let at = p.add(i * STRIDE);
                require(VirtualFree(at.cast(), PAGE, 0x4000) != 0, 9);
                query(at, 0x2000, None, None, 10);
            }
            if strict {
                let after = available();
                // Each retired leaf was the last in its PT and metadata
                // group: 48 data, 48 metadata and 48 hardware table PFNs.
                require(after >= before + 138, 11);
            }
            for i in (1..COUNT).step_by(2) {
                let at = p.add(i * STRIDE);
                require(
                    at.read_volatile() == marker(i, seed)
                        && at.add(PAGE - 1).read_volatile() == marker(i, seed) ^ 0xff,
                    12,
                );
            }
            // Reuse the disconnected paths and prove them zero-initialized.
            for i in (0..COUNT).step_by(2) {
                let at = p.add(i * STRIDE);
                require(VirtualAlloc(at.cast(), PAGE, 0x1000, 4) == at.cast(), 13);
                require(
                    at.read_volatile() == 0 && at.add(PAGE - 1).read_volatile() == 0,
                    14,
                );
                at.write_volatile(marker(i, seed) ^ 0x55);
            }
            require(VirtualFree(p.cast(), 0, 0x8000) != 0, 15);
            query(p, 0x10000, None, None, 16);
            if strict {
                require(available() + 8 >= initial, 17);
            }
        }
    }
}
unsafe fn dense() {
    unsafe {
        let p = VirtualAlloc(null_mut(), DENSE, 0x2000, 4).cast::<u8>();
        require(!p.is_null(), 20);
        query(p, 0x2000, Some(DENSE), None, 21);
        require(VirtualAlloc(p.cast(), DENSE, 0x1000, 4) == p.cast(), 22);
        query(p, 0x1000, Some(DENSE), Some(4), 23);
        // More than 32768 logical pages including the existing image,
        // DLLs and stack. Exercise at least one real PFN in each group.
        for i in 0..DENSE / GROUP {
            let at = p.add(i * GROUP);
            require(at.read_volatile() == 0, 24);
            at.write_volatile(marker(i, 1));
            at.add(PAGE - 1).write_volatile(marker(i, 1) ^ 0xff);
        }
        require(p.add(DENSE - 1).read_volatile() == 0, 25);
        p.add(DENSE - 1).write_volatile(0x86);
        for i in 0..DENSE / GROUP {
            let at = p.add(i * GROUP);
            require(
                at.read_volatile() == marker(i, 1)
                    && at.add(PAGE - 1).read_volatile() == marker(i, 1) ^ 0xff,
                26,
            );
        }
        let hole = p.add(HOLE);
        require(VirtualFree(hole.cast(), HOLE, 0x4000) != 0, 27);
        query(hole, 0x2000, Some(HOLE), None, 28);
        require(
            p.read_volatile() == marker(0, 1)
                && p.add(2 * HOLE).read_volatile() == marker(2 * HOLE / GROUP, 1)
                && p.add(DENSE - 1).read_volatile() == 0x86,
            29,
        );
        require(
            VirtualAlloc(hole.cast(), HOLE, 0x1000, 4) == hole.cast(),
            30,
        );
        query(p, 0x1000, Some(DENSE), Some(4), 31);
        for i in 0..HOLE / GROUP {
            let at = hole.add(i * GROUP);
            require(
                at.read_volatile() == 0 && at.add(PAGE - 1).read_volatile() == 0,
                32,
            );
        }
        let mut old = 0;
        require(
            VirtualProtect(p.add(64 * MIB).cast(), STRIDE, 2, &mut old) != 0 && old == 4,
            33,
        );
        query(p.add(64 * MIB), 0x1000, Some(STRIDE), Some(2), 34);
        require(
            p.add(64 * MIB).read_volatile() == marker(64 * MIB / GROUP, 1),
            35,
        );
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 36);
        query(p, 0x10000, None, None, 37);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (mode, _) = command::argument(tail);
    unsafe {
        if mode.iter().copied().eq("dense".encode_utf16()) {
            dense();
        } else {
            sparse(mode.iter().copied().eq("strict".encode_utf16()));
        }
        ExitProcess(0)
    }
}
