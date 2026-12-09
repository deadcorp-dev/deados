//! Same ordinary PE on Windows NT and DeadOS. Only "paging" mode tests
//! the actual DeadOS hard-pageout/physical-memory policy.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const PAGE: usize = 4096;
const LENGTH: usize = 128 * PAGE;
const COPY: usize = 41;
const SRC: usize = PAGE - 9;
const DEST: usize = 3 * PAGE - 11;
const READY: &str = "Local\\DeadOS.PagingReady";
const GO: &str = "Local\\DeadOS.PagingGo";
const INVALID: Handle = usize::MAX as Handle;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn value(at: usize, seed: usize) -> u8 {
    ((at * 37 + (at / PAGE) * 13 + seed) % 251) as u8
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
unsafe fn allocate(size: usize, seed: usize) -> *mut u8 {
    let p = unsafe { VirtualAlloc(null_mut(), size, 0x3000, 4) }.cast::<u8>();
    require(!p.is_null(), 5);
    for i in 0..size {
        unsafe { p.add(i).write_volatile(value(i, seed)) };
    }
    p
}
unsafe fn child() {
    unsafe {
        let p = allocate(32 * PAGE, 69);
        let ready = OpenEventW(2, 0, wide(READY).as_ptr());
        let go = OpenEventW(0x100000, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 70);
        require(
            SetEvent(ready) != 0 && WaitForSingleObject(go, 60000) == 0,
            71,
        );
        for i in 0..32 * PAGE {
            require(p.add(i).read_volatile() == value(i, 69), 72);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 73);
        // Leave a paged-out allocation in the process to exercise slot
        // retirement without refault.
        let _ = allocate(4 * PAGE, 177);
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 74);
        require(CloseHandle(ready) != 0 && CloseHandle(go) != 0, 75);
    }
}
unsafe fn query(p: *const u8) -> MemoryBasicInformation {
    let mut info = MemoryBasicInformation::default();
    require(
        unsafe { VirtualQuery(p.cast(), &mut info, size_of::<MemoryBasicInformation>()) }
            == size_of::<MemoryBasicInformation>(),
        6,
    );
    info
}
unsafe fn create(path: &[u16], paging: bool) {
    unsafe {
        let f = file(path, 0xc0000000, 1);
        let p = allocate(LENGTH, 23);
        // A committed no-access page can be paged out without becoming
        // accessible. Change its protection while nonresident.
        let mut old = 0;
        require(
            VirtualProtect(p.add(7 * PAGE).cast(), PAGE, 1, &mut old) != 0 && old == 4,
            7,
        );
        let _ = available();
        let _ = memory(GetCurrentProcess());
        let before = memory(GetCurrentProcess());
        let free = available();
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 8);
        let trimmed = memory(GetCurrentProcess());
        let free_after = available();
        if paging {
            require(trimmed.working_set + LENGTH / 2 <= before.working_set, 9);
            require(free_after >= free + 64, 10);
            require(trimmed.pagefile == before.pagefile, 11);
        }
        let q = query(p.add(7 * PAGE));
        require(q.state == 0x1000 && q.kind == 0x20000 && q.protect == 1, 12);
        require(
            VirtualProtect(p.add(7 * PAGE).cast(), PAGE, 4, &mut old) != 0 && old == 1,
            13,
        );
        // A syscall input spans two disk-backed private pages. Capture
        // their exact bytes, without replacing the source by zeros.
        let mut done = 0;
        require(
            WriteFile(f, p.add(SRC).cast(), COPY as u32, &mut done, null_mut()) != 0
                && done == COPY as u32,
            14,
        );
        let after_capture = memory(GetCurrentProcess());
        if paging {
            require(
                after_capture.working_set <= trimmed.working_set + 4 * PAGE,
                15,
            );
        }
        // Output crosses another pair of retired pages. Untouched bytes
        // on both sides must survive initialization from the paging disk.
        require(SetFilePointerEx(f, 0, null_mut(), 0) != 0, 16);
        require(
            ReadFile(f, p.add(DEST).cast(), COPY as u32, &mut done, null_mut()) != 0
                && done == COPY as u32,
            17,
        );
        for i in 0..LENGTH {
            let expected = if (DEST..DEST + COPY).contains(&i) {
                value(SRC + i - DEST, 23)
            } else {
                value(i, 23)
            };
            require(p.add(i).read_volatile() == expected, 18);
        }
        if paging {
            // Sequential refaults can restore several pages per hardware
            // fault. Check actual fault activity and resident recovery,
            // not the former one-fault-per-page assumption.
            let refaulted = memory(GetCurrentProcess());
            require(
                refaulted.page_faults > trimmed.page_faults
                    && refaulted.working_set >= trimmed.working_set + LENGTH / 2,
                19,
            );
        }
        require(
            SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) != 0,
            20,
        );
        // Decommit a paged-out page, recommit and verify no obsolete data.
        require(VirtualFree(p.add(4 * PAGE).cast(), PAGE, 0x4000) != 0, 21);
        require(
            VirtualAlloc(p.add(4 * PAGE).cast(), PAGE, 0x1000, 4) == p.add(4 * PAGE).cast(),
            22,
        );
        for i in 0..PAGE {
            require(p.add(4 * PAGE + i).read_volatile() == 0, 23);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 24);
        // New allocation reuses released slots with a different complete
        // page pattern. Release some pages without ever faulting them back.
        let next = allocate(64 * PAGE, 143);
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 25);
        for i in 0..8 * PAGE {
            require(next.add(i).read_volatile() == value(i, 143), 26);
        }
        require(VirtualFree(next.cast(), 0, 0x8000) != 0, 27);
        require(FlushFileBuffers(f) != 0 && CloseHandle(f) != 0, 28);

        let ready = CreateEventW(null(), 0, 0, wide(READY).as_ptr());
        let go = CreateEventW(null(), 1, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 29);
        let mut exe = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) != 0,
            30,
        );
        let mut cmd = wide("private-paging-services.exe child");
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
            31,
        );
        require(
            CloseHandle(process.thread) != 0 && WaitForSingleObject(ready, 30000) == 0,
            32,
        );
        let child_before = memory(process.process);
        require(K32EmptyWorkingSet(process.process) != 0, 33);
        if paging {
            require(
                memory(process.process).working_set + 16 * PAGE <= child_before.working_set,
                34,
            );
        }
        require(
            SetEvent(go) != 0 && WaitForSingleObject(process.process, 30000) == 0,
            35,
        );
        let mut code = 0;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0 && code == 0,
            36,
        );
        require(
            CloseHandle(process.process) != 0 && CloseHandle(ready) != 0 && CloseHandle(go) != 0,
            37,
        );
    }
}
unsafe fn verify(path: &[u16]) {
    unsafe {
        let f = file(path, 0x80000000, 3);
        let mut size = 0;
        require(GetFileSizeEx(f, &mut size) != 0 && size == COPY as i64, 50);
        let mut data = [0; COPY];
        let mut done = 0;
        require(
            ReadFile(
                f,
                data.as_mut_ptr().cast(),
                COPY as u32,
                &mut done,
                null_mut(),
            ) != 0
                && done == COPY as u32,
            51,
        );
        for (i, byte) in data.iter().enumerate() {
            require(*byte == value(SRC + i, 23), 52);
        }
        require(CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0, 53);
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
        if arg.iter().copied().eq("child".encode_utf16()) {
            child();
        } else if mode.iter().copied().eq("verify".encode_utf16()) {
            verify(&path);
        } else {
            create(&path, mode.iter().copied().eq("paging".encode_utf16()));
        }
        ExitProcess(0);
    }
}
