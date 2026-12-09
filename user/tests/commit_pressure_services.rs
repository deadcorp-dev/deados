//! Ordinary PE: exercise disk admission past managed RAM and replacement
//! without EmptyWorkingSet. "pressure" requires a low-RAM DeadOS guest.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const PAGE: usize = 4096;
const CHILD_PAGES: usize = 512;
const DISK_SLOTS: usize = 1023;
const POOL: usize = 256;
const READY: &str = "Local\\DeadOS.CommitReady";
const GO: &str = "Local\\DeadOS.CommitGo";

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn marker(page: usize, seed: usize) -> u8 {
    ((page * 37 + seed) % 251 + 1) as u8
}
unsafe fn info() -> PerformanceInformation {
    let mut out = PerformanceInformation::default();
    require(
        unsafe { K32GetPerformanceInfo(&mut out, size_of::<PerformanceInformation>() as u32) } != 0,
        1,
    );
    out
}
unsafe fn process_memory(p: Handle) -> ProcessMemory {
    let mut out: ProcessMemory = unsafe { core::mem::zeroed() };
    out.size = size_of::<ProcessMemory>() as u32;
    require(
        unsafe { K32GetProcessMemoryInfo(p, &mut out, out.size) } != 0,
        2,
    );
    out
}
unsafe fn allocate(pages: usize) -> *mut u8 {
    let p = unsafe { VirtualAlloc(null_mut(), pages * PAGE, 0x3000, 4) }.cast::<u8>();
    require(!p.is_null(), 3);
    p
}
unsafe fn fill(p: *mut u8, pages: usize, seed: usize) {
    unsafe {
        for i in 0..pages {
            require(
                p.add(i * PAGE).read_volatile() == 0
                    && p.add((i + 1) * PAGE - 1).read_volatile() == 0,
                4,
            );
            p.add(i * PAGE).write_volatile(marker(i, seed));
            p.add((i + 1) * PAGE - 1)
                .write_volatile(marker(i, seed + 91));
        }
    }
}
unsafe fn check(p: *const u8, pages: usize, seed: usize, modified: bool) {
    unsafe {
        for i in 0..pages {
            let first = if modified && i == pages - 1 {
                0x57
            } else {
                marker(i, seed)
            };
            let last = if modified && i == pages - 2 {
                0x46
            } else {
                marker(i, seed + 91)
            };
            require(p.add(i * PAGE).read_volatile() == first, 5);
            require(p.add((i + 1) * PAGE - 1).read_volatile() == last, 6);
            require(p.add(i * PAGE + 123).read_volatile() == 0, 7);
        }
    }
}
unsafe fn child() {
    unsafe {
        let ready = OpenEventW(2, 0, wide(READY).as_ptr());
        let go = OpenEventW(0x100000, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 70);
        let p = allocate(CHILD_PAGES);
        fill(p, CHILD_PAGES, 83);
        require(
            SetEvent(ready) != 0 && WaitForSingleObject(go, 120000) == 0,
            71,
        );
        check(p, CHILD_PAGES, 83, false);
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 72);
        require(CloseHandle(ready) != 0 && CloseHandle(go) != 0, 73);
    }
}
unsafe fn run(path: &[u16], pressure: bool) {
    unsafe {
        let file = CreateFileW(path.as_ptr(), 0xc0000000, 3, null(), 1, 0x80, null_mut());
        require(!file.is_null() && file != usize::MAX as Handle, 8);
        let bytes = [0x46u8, 0x57];
        let mut done = 0;
        require(
            WriteFile(file, bytes.as_ptr().cast(), 2, &mut done, null_mut()) != 0 && done == 2,
            9,
        );
        let ready = CreateEventW(null(), 1, 0, wide(READY).as_ptr());
        let go = CreateEventW(null(), 1, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 10);
        let mut exe = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) != 0,
            11,
        );
        let mut cmd = wide("commit-pressure-services.exe child");
        let mut child_process = ProcessInformation::new();
        require(
            CreateProcessW(
                exe.as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut child_process,
            ) != 0,
            12,
        );
        require(
            CloseHandle(child_process.thread) != 0 && WaitForSingleObject(ready, 30000) == 0,
            13,
        );
        // The desktop Run launcher may still be retiring its process
        // after our child signals. Measure commitment after that transient
        // owner exits, otherwise its freed pages invalidate the pressure target.
        if pressure {
            Sleep(500);
        }
        let child_before = process_memory(child_process.process);
        let before = info();
        let pages = if pressure {
            let available = before.commit_limit - before.commit_total;
            let mut m: MemoryStatus = core::mem::zeroed();
            m.size = size_of::<MemoryStatus>() as u32;
            require(GlobalMemoryStatusEx(&mut m) != 0, 14);
            let desired = available.saturating_sub(192);
            // An inadequate guest geometry is a failed test, not silently
            // a smaller workload which never crosses the RAM limit.
            require(
                desired >= 512 && desired <= (m.available_pagefile / PAGE as u64) as usize,
                15,
            );
            desired
        } else {
            700
        };
        let p = allocate(pages);
        let admitted = info();
        if pressure {
            require(admitted.commit_limit == before.commit_limit, 16);
            require(
                admitted.commit_total + DISK_SLOTS - POOL > admitted.commit_limit,
                17,
            );
            require(admitted.commit_limit - admitted.commit_total <= 256, 18);
            let beyond = admitted.commit_limit - admitted.commit_total + 1;
            require(
                VirtualAlloc(null_mut(), beyond * PAGE, 0x3000, 4).is_null(),
                19,
            );
        }
        fill(p, pages, 27);
        // Leave all private data cold long enough for the rate-limited
        // automatic pressure sweep, then verify data through replacements.
        Sleep(5000);
        if pressure {
            let child_after = process_memory(child_process.process);
            require(
                child_after.working_set + 8 * PAGE <= child_before.working_set,
                20,
            );
        }
        check(p, pages, 27, false);
        // Kernel output spans two pages at a full disk-resident pool.
        // Their other bytes must survive, including the preceding page.
        require(SetFilePointerEx(file, 0, null_mut(), 0) != 0, 21);
        require(
            ReadFile(
                file,
                p.add((pages - 1) * PAGE - 1).cast(),
                2,
                &mut done,
                null_mut(),
            ) != 0
                && done == 2,
            22,
        );
        check(p, pages, 27, true);
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 23);
        require(
            SetEvent(go) != 0 && WaitForSingleObject(child_process.process, 120000) == 0,
            24,
        );
        let mut code = 0;
        require(
            GetExitCodeProcess(child_process.process, &mut code) != 0 && code == 0,
            25,
        );
        require(
            CloseHandle(child_process.process) != 0
                && CloseHandle(ready) != 0
                && CloseHandle(go) != 0,
            26,
        );
        require(
            CloseHandle(file) != 0 && DeleteFileW(path.as_ptr()) != 0,
            27,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    require(!arg.is_empty(), 90);
    let (mode, _) = command::argument(&tail[rest..]);
    unsafe {
        if arg.iter().copied().eq("child".encode_utf16()) {
            child();
        } else {
            run(
                &command::terminated(&arg),
                mode.iter().copied().eq("pressure".encode_utf16()),
            );
        }
        ExitProcess(0);
    }
}
