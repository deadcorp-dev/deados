//! Ordinary PE probe: shared cold pages refault, dirty and private data live.
//! Only "pressure" mode requires DeadOS's internal reclamation watermarks.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const PAGE: usize = 4096;
const LENGTH: usize = 1024 * 1024 - 3;
const NAME: &str = "Local\\DeadOS.Pressure";
const READY: &str = "Local\\DeadOS.PressReady";
const GO: &str = "Local\\DeadOS.PressGo";
const INVALID: Handle = usize::MAX as Handle;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn path(stem: &[u16], index: usize) -> alloc::vec::Vec<u16> {
    let mut p = stem.to_vec();
    p.push(u16::from(b'0' + index as u8));
    p.extend(".bin".encode_utf16());
    p.push(0);
    p
}

fn expected(file: usize, at: usize, dirty: bool) -> u8 {
    if dirty && file == 2 && at == 5 {
        0x75
    } else if at == LENGTH - 1 {
        if dirty && file == 2 { 0x9b } else { 0x9a }
    } else if at % PAGE == 0 {
        ((at / PAGE + 37 * file) % 251 + 1) as u8
    } else {
        0
    }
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
    require(!f.is_null() && f != INVALID, 2);
    f
}

unsafe fn memory(process: Handle) -> ProcessMemory {
    let mut m: ProcessMemory = unsafe { core::mem::zeroed() };
    m.size = size_of::<ProcessMemory>() as u32;
    require(
        unsafe { K32GetProcessMemoryInfo(process, &mut m, m.size) } != 0,
        3,
    );
    m
}

unsafe fn available() -> usize {
    let mut m = PerformanceInformation::default();
    require(
        unsafe { K32GetPerformanceInfo(&mut m, size_of::<PerformanceInformation>() as u32) } != 0,
        4,
    );
    m.physical_available
}

unsafe fn child() {
    unsafe {
        let h = OpenFileMappingW(4, 0, wide(NAME).as_ptr());
        require(!h.is_null(), 70);
        // The hot pages are accessed only through a different process at a
        // nonzero section offset. All aliases must influence selection.
        let p = MapViewOfFile(h, 4, 0, 65536, 65536).cast::<u8>();
        let ready = OpenEventW(2, 0, wide(READY).as_ptr());
        let go = OpenEventW(0x100000, 0, wide(GO).as_ptr());
        require(!p.is_null() && !ready.is_null() && !go.is_null(), 71);
        for at in (0..65536).step_by(PAGE) {
            require(
                p.add(at).read_volatile() == expected(0, at + 65536, false),
                72,
            );
        }
        require(SetEvent(ready) != 0, 73);
        loop {
            let result = WaitForSingleObject(go, 50);
            if result == 0 {
                break;
            }
            require(result == 0x102, 74);
            for at in (0..65536).step_by(PAGE) {
                require(
                    p.add(at).read_volatile() == expected(0, at + 65536, false),
                    75,
                );
            }
        }
        require(UnmapViewOfFile(p.cast()) != 0 && CloseHandle(h) != 0, 76);
        require(CloseHandle(ready) != 0 && CloseHandle(go) != 0, 77);
    }
}

unsafe fn create(stem: &[u16], pressure: bool) {
    unsafe {
        // Publish file bytes before any mapping, so cold pages really are
        // discardable and not merely pending writeback.
        let buffer = VirtualAlloc(null_mut(), LENGTH, 0x3000, 4).cast::<u8>();
        require(!buffer.is_null(), 5);
        let mut files = [null_mut(); 3];
        for (index, f) in files.iter_mut().enumerate() {
            *f = file(&path(stem, index), 0xc0000000, 1);
            for at in 0..LENGTH {
                buffer.add(at).write(expected(index, at, false));
            }
            let mut done = 0;
            require(
                WriteFile(*f, buffer.cast(), LENGTH as u32, &mut done, null_mut()) != 0
                    && done as usize == LENGTH,
                6,
            );
            require(FlushFileBuffers(*f) != 0, 7);
        }
        require(VirtualFree(buffer.cast(), 0, 0x8000) != 0, 8);
        let mut sections = [null_mut(); 3];
        let mut views = [null_mut::<u8>(); 3];
        let name = wide(NAME);
        for i in 0..3 {
            sections[i] = CreateFileMappingW(
                files[i],
                null(),
                4,
                0,
                0,
                if i == 0 { name.as_ptr() } else { null() },
            );
            require(!sections[i].is_null(), 9);
            views[i] = MapViewOfFile(sections[i], 2, 0, 0, 0).cast::<u8>();
            require(!views[i].is_null(), 10);
        }
        let copy = MapViewOfFile(sections[2], 1, 0, 0, PAGE).cast::<u8>();
        let alias = MapViewOfFile(sections[1], 4, 0, 65536, 65536).cast::<u8>();
        require(!copy.is_null() && !alias.is_null(), 11);
        copy.add(5).write_volatile(0xee);
        views[2].add(5).write_volatile(0x75);
        views[2].add(LENGTH - 1).write_volatile(0x9b);

        let ready = CreateEventW(null(), 1, 0, wide(READY).as_ptr());
        let go = CreateEventW(null(), 1, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 12);
        let mut exe = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) != 0,
            13,
        );
        let mut cmd = wide("cache-pressure-services.exe child");
        let mut process = ProcessInformation::new();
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
                &mut process,
            ) != 0,
            14,
        );
        require(
            CloseHandle(process.thread) != 0 && WaitForSingleObject(ready, 10000) == 0,
            15,
        );
        let before_population = available();
        let _ = memory(GetCurrentProcess());
        let _ = memory(process.process);

        // Fill > 512 unique file pages, plus aliased pages and a private COW
        // page. No EmptyWorkingSet call is made anywhere in this probe.
        for _ in 0..2 {
            for (i, p) in views.iter().enumerate() {
                for at in (0..LENGTH).step_by(PAGE) {
                    require(p.add(at).read_volatile() == expected(i, at, true), 16);
                }
            }
            for at in (0..65536).step_by(PAGE) {
                require(
                    alias.add(at).read_volatile() == expected(1, at + 65536, false),
                    17,
                );
            }
        }
        let before = memory(GetCurrentProcess());
        let hot_before = memory(process.process);
        // The five-second gap allows several bounded second-chance passes.
        Sleep(5000);
        let after = memory(GetCurrentProcess());
        let after_free = available();
        let hot_after = memory(process.process);
        if pressure {
            require(
                after.working_set + 128 * PAGE <= before.peak_working_set,
                18,
            );
            // Direct disk page-ins can span several housekeeping intervals,
            // so eviction may already have begun before the idle gap.
            // Compare against free RAM before populating the 768-page
            // backing: at most 512 additional physical pages may remain.
            // Merely detaching leaves without freeing PFNs would fail this.
            require(after_free.saturating_add(512) >= before_population, 19);
            // The other process keeps touching all 16 pages: no loss of
            // its mapped working set is allowed during the cold sweep.
            require(hot_after.working_set >= hot_before.working_set, 20);
        }
        let fault_before = memory(GetCurrentProcess()).page_faults;
        require(views[2].add(5).read_volatile() == 0x75, 21);
        require(views[2].add(LENGTH - 1).read_volatile() == 0x9b, 22);
        require(copy.add(5).read_volatile() == 0xee, 23);
        if pressure {
            require(memory(GetCurrentProcess()).page_faults == fault_before, 24);
        }
        // Verify the full logical mappings and second alias after automatic
        // eviction. Touch every byte, including the partial final page.
        for (i, p) in views.iter().enumerate() {
            let mut m = MemoryBasicInformation::default();
            require(
                VirtualQuery(p.cast(), &mut m, size_of::<MemoryBasicInformation>())
                    == size_of::<MemoryBasicInformation>(),
                25,
            );
            require(m.state == 0x1000 && m.kind == 0x40000 && m.protect == 4, 26);
            for at in 0..LENGTH {
                require(p.add(at).read_volatile() == expected(i, at, true), 27);
            }
        }
        if pressure {
            // The earlier working-set assertion proves at least 128 pages
            // were retired; sequential refaults may attach up to eight
            // pages per demand. Counting every attached page as a separate
            // fault is no longer a valid requirement.
            require(
                memory(GetCurrentProcess()).page_faults >= fault_before + 128 / 8,
                28,
            );
        }
        for at in (0..65536).step_by(PAGE) {
            require(
                alias.add(at).read_volatile() == expected(1, at + 65536, false),
                29,
            );
        }
        require(
            SetEvent(go) != 0 && WaitForSingleObject(process.process, 10000) == 0,
            30,
        );
        let mut code = 0;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0 && code == 0,
            31,
        );
        require(
            CloseHandle(process.process) != 0 && CloseHandle(ready) != 0 && CloseHandle(go) != 0,
            32,
        );
        require(
            UnmapViewOfFile(copy.cast()) != 0 && UnmapViewOfFile(alias.cast()) != 0,
            33,
        );
        for i in 0..3 {
            require(
                FlushViewOfFile(views[i].cast(), 0) != 0 && FlushFileBuffers(files[i]) != 0,
                34,
            );
            require(
                UnmapViewOfFile(views[i].cast()) != 0
                    && CloseHandle(sections[i]) != 0
                    && CloseHandle(files[i]) != 0,
                35,
            );
        }
    }
}

unsafe fn verify(stem: &[u16]) {
    unsafe {
        for i in 0..3 {
            let path = path(stem, i);
            let f = file(&path, 0x80000000, 3);
            let mut size = 0;
            require(
                GetFileSizeEx(f, &mut size) != 0 && size == LENGTH as i64,
                50,
            );
            let mut block = [0u8; PAGE];
            for at in (0..LENGTH).step_by(PAGE) {
                let length = (LENGTH - at).min(PAGE);
                let mut read = 0;
                require(
                    ReadFile(
                        f,
                        block.as_mut_ptr().cast(),
                        length as u32,
                        &mut read,
                        null_mut(),
                    ) != 0
                        && read as usize == length,
                    51,
                );
                for (j, &byte) in block[..length].iter().enumerate() {
                    require(byte == expected(i, at + j, true), 52);
                }
            }
            require(CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0, 53);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (stem, rest) = command::argument(tail);
    require(!stem.is_empty(), 90);
    let (mode, _) = command::argument(&tail[rest..]);
    unsafe {
        if stem.iter().copied().eq("child".encode_utf16()) {
            child();
        } else if mode.iter().copied().eq("verify".encode_utf16()) {
            verify(&stem);
        } else {
            create(&stem, mode.iter().copied().eq("pressure".encode_utf16()));
        }
        ExitProcess(0);
    }
}
