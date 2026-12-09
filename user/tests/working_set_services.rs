//! Same ordinary PE on NT 10 and DeadOS: shared page trimming and refaults.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const PAGE: usize = 4096;
const BYTES: usize = 1024 * 1024;
const LENGTH: usize = BYTES - 3;
const INVALID: Handle = usize::MAX as Handle;
const NAME: &str = "Local\\DeadOS.TrimProbe";
const READY: &str = "Local\\DeadOS.TrimReady";
const GO: &str = "Local\\DeadOS.TrimGo";

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn memory(process: Handle) -> ProcessMemory {
    let mut m: ProcessMemory = unsafe { core::mem::zeroed() };
    m.size = size_of::<ProcessMemory>() as u32;
    require(
        unsafe { K32GetProcessMemoryInfo(process, &mut m, m.size) } != 0,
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
    require(f != INVALID && !f.is_null(), 2);
    f
}
fn marker(at: usize) -> u8 {
    ((at / PAGE) % 251 + 1) as u8
}
fn expected(i: usize) -> u8 {
    match i {
        5 => 0x55,
        6 => 0x66,
        7 => 0x77,
        x if x == LENGTH - 1 => 0x9a,
        x if x % PAGE == 0 => marker(x),
        _ => 0,
    }
}

unsafe fn child() {
    unsafe {
        let h = OpenFileMappingW(2, 0, wide(NAME).as_ptr());
        require(!h.is_null(), 70);
        let p = MapViewOfFile(h, 2, 0, 0, PAGE).cast::<u8>();
        require(!p.is_null(), 71);
        let ready = OpenEventW(2, 0, wide(READY).as_ptr());
        let go = OpenEventW(0x100000, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 72);
        require(p.read_volatile() == marker(0), 73);
        p.add(5).write_volatile(0x55);
        require(SetEvent(ready) != 0, 74);
        require(WaitForSingleObject(go, 10000) == 0, 75);
        // Parent trims this process while it waits. Its next access refaults.
        require(
            p.read_volatile() == marker(0) && p.add(6).read_volatile() == 0x66,
            76,
        );
        p.add(7).write_volatile(0x77);
        require(
            CloseHandle(h) != 0 && CloseHandle(ready) != 0 && CloseHandle(go) != 0,
            77,
        );
        // Exit with a live view; the dirty shared byte must survive.
    }
}

unsafe fn create(path: &[u16]) {
    unsafe {
        // Establish actual access behavior, not just success with a pseudo handle.
        let pid = GetCurrentProcessId();
        let quota = OpenProcess(0x100, 0, pid);
        let query_only = OpenProcess(0x400, 0, pid);
        require(!quota.is_null() && !query_only.is_null(), 3);
        require(K32EmptyWorkingSet(quota) == 0 && GetLastError() == 5, 4);
        require(
            K32EmptyWorkingSet(query_only) == 0 && GetLastError() == 5,
            5,
        );
        require(
            SetProcessWorkingSetSize(query_only, usize::MAX, usize::MAX) == 0
                && GetLastError() == 5,
            6,
        );
        require(
            K32EmptyWorkingSet(null_mut()) == 0 && GetLastError() == 6,
            7,
        );
        require(CloseHandle(query_only) != 0, 8);

        let f = open(path, 0xc0000000, 1);
        require(
            SetFilePointerEx(f, LENGTH as i64, null_mut(), 0) != 0 && SetEndOfFile(f) != 0,
            10,
        );
        let section = CreateFileMappingW(f, null(), 4, 0, 0, wide(NAME).as_ptr());
        require(!section.is_null(), 11);
        let a = MapViewOfFile(section, 2, 0, 0, 0).cast::<u8>();
        let b = MapViewOfFile(section, 4, 0, 0, 0).cast::<u8>();
        let c = MapViewOfFile(section, 1, 0, 0, 0).cast::<u8>();
        require(!a.is_null() && !b.is_null() && !c.is_null(), 12);
        for at in (0..LENGTH).step_by(PAGE) {
            a.add(at).write_volatile(marker(at));
        }
        a.add(LENGTH - 1).write_volatile(0x9a);
        for at in (0..LENGTH).step_by(PAGE) {
            require(b.add(at).read_volatile() == marker(at), 13);
        }
        c.write_volatile(0xee);
        require(c.add(2 * PAGE).read_volatile() == marker(2 * PAGE), 14);

        let ready = CreateEventW(null(), 1, 0, wide(READY).as_ptr());
        let go = CreateEventW(null(), 1, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 15);
        let mut exe = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) != 0,
            16,
        );
        let mut command = wide("working-set-services.exe child");
        let mut process = ProcessInformation::new();
        require(
            CreateProcessW(
                exe.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut process,
            ) != 0,
            17,
        );
        require(
            CloseHandle(process.thread) != 0 && WaitForSingleObject(ready, 10000) == 0,
            18,
        );
        require(
            a.add(5).read_volatile() == 0x55 && c.add(5).read_volatile() == 0,
            19,
        );

        let _ = memory(GetCurrentProcess()); // warm provider
        let before = memory(GetCurrentProcess());
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 20);
        let trimmed = memory(GetCurrentProcess());
        require(trimmed.working_set + BYTES / 2 < before.working_set, 21);
        // The virtual allocation remains intact. A private copy is not a
        // reconstructible shared backing and its contents must survive.
        let m = query(a, 22);
        require(
            m.kind == 0x40000 && m.state == 0x1000 && m.protect == 4 && m.region_size == BYTES,
            23,
        );
        let m = query(c, 24);
        require(
            m.kind == 0x40000 && m.protect == 4 && m.allocation_protect == 8,
            25,
        );
        require(
            c.read_volatile() == 0xee && c.add(5).read_volatile() == 0,
            26,
        );
        // Child has a live shared alias. Trimming that target must not destroy
        // the mapping; the parent can refault and modify the original data.
        let child_before = memory(process.process);
        require(K32EmptyWorkingSet(process.process) != 0, 27);
        let child_after = memory(process.process);
        require(
            child_after.working_set + PAGE <= child_before.working_set,
            49,
        );
        require(
            a.read_volatile() == marker(0) && a.add(5).read_volatile() == 0x55,
            28,
        );
        a.add(6).write_volatile(0x66);
        require(
            SetEvent(go) != 0 && WaitForSingleObject(process.process, 10000) == 0,
            29,
        );
        let mut code = 0;
        require(
            GetExitCodeProcess(process.process, &mut code) != 0 && code == 0,
            30,
        );
        require(
            CloseHandle(process.process) != 0 && CloseHandle(go) != 0 && CloseHandle(ready) != 0,
            31,
        );
        require(
            b.add(7).read_volatile() == 0x77 && c.add(7).read_volatile() == 0,
            32,
        );

        // Repeated trim and refault, including an actual quota-only handle.
        for at in (0..LENGTH).step_by(PAGE) {
            require(a.add(at).read_volatile() == marker(at), 33);
        }
        let refaulted = memory(GetCurrentProcess());
        require(refaulted.working_set >= trimmed.working_set + BYTES / 4, 34);
        require(
            SetProcessWorkingSetSize(quota, usize::MAX, usize::MAX) != 0,
            35,
        );
        require(CloseHandle(quota) != 0, 36);
        require(
            a.add(LENGTH - 1).read_volatile() == 0x9a && b.add(5).read_volatile() == 0x55,
            37,
        );
        require(c.read_volatile() == 0xee, 38);
        // Unmap the last resident aliases while the section handle survives.
        for at in (0..LENGTH).step_by(PAGE * 8) {
            require(a.add(at).read_volatile() == marker(at), 39);
        }
        require(
            UnmapViewOfFile(a.cast()) != 0
                && UnmapViewOfFile(b.cast()) != 0
                && UnmapViewOfFile(c.cast()) != 0,
            40,
        );
        require(CloseHandle(f) != 0, 41);
        let d = MapViewOfFile(section, 4, 0, 0, 0).cast::<u8>();
        require(!d.is_null(), 42);
        require(CloseHandle(section) != 0, 43);
        for at in (0..LENGTH).step_by(PAGE) {
            require(d.add(at).read_volatile() == marker(at), 44);
        }
        require(
            d.add(5).read_volatile() == 0x55
                && d.add(6).read_volatile() == 0x66
                && d.add(7).read_volatile() == 0x77
                && d.add(LENGTH - 1).read_volatile() == 0x9a,
            45,
        );
        require(UnmapViewOfFile(d.cast()) != 0, 46);
    }
}

unsafe fn verify(path: &[u16]) {
    unsafe {
        let file = open(path, 0x80000000, 3);
        let mut size = 0;
        require(
            GetFileSizeEx(file, &mut size) != 0 && size == LENGTH as i64,
            50,
        );
        let mut block = [0u8; PAGE];
        for at in (0..LENGTH).step_by(PAGE) {
            let count = (LENGTH - at).min(PAGE);
            let mut got = 0;
            require(
                ReadFile(
                    file,
                    block.as_mut_ptr().cast(),
                    count as u32,
                    &mut got,
                    null_mut(),
                ) != 0
                    && got == count as u32,
                51,
            );
            for (i, b) in block[..count].iter().enumerate() {
                require(*b == expected(at + i), 52);
            }
        }
        require(
            CloseHandle(file) != 0 && DeleteFileW(path.as_ptr()) != 0,
            53,
        );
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
            create(&path);
        }
        ExitProcess(0);
    }
}
