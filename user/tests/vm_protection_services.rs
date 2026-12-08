//! Unchanged native NT 10 / DeadOS probe: private reservations, protection,
//! region metadata, cross-process handle access and retained page contents.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::{command, runtime::wide, *};

const PAGE: usize = 4096;
const COMMIT: u32 = 0x1000;
const RESERVE: u32 = 0x2000;
const FREE: u32 = 0x10000;
const PRIVATE: u32 = 0x20000;
const SIZE: usize = size_of::<MemoryBasicInformation>();
const CHILD_ADDRESS: usize = 0x2000000000;
const NAMES: [&str; 4] = [
    "Local\\DeadOS.VmProtection.Ready",
    "Local\\DeadOS.VmProtection.Changed",
    "Local\\DeadOS.VmProtection.Checked",
    "Local\\DeadOS.VmProtection.Restored",
];

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn query(at: *const c_void, code: u32) -> MemoryBasicInformation {
    let mut m = MemoryBasicInformation::default();
    require(unsafe { VirtualQuery(at, &mut m, SIZE) } == SIZE, code);
    m
}
fn region(
    m: MemoryBasicInformation,
    base: usize,
    allocation: usize,
    len: usize,
    state: u32,
    protect: u32,
    allocation_protect: u32,
    code: u32,
) {
    require(
        m.base_address as usize == base
            && m.allocation_base as usize == allocation
            && m.region_size == len
            && m.state == state
            && m.protect == protect
            && m.allocation_protect == allocation_protect
            && m.kind == PRIVATE,
        code,
    );
}
unsafe fn local() {
    unsafe {
        let base = VirtualAlloc(null_mut(), PAGE * 4, RESERVE, 2);
        require(!base.is_null(), 1);
        let a = base as usize;
        region(query(base, 2), a, a, 4 * PAGE, RESERVE, 0, 2, 3);
        require(VirtualAlloc(base, 2 * PAGE, COMMIT, 4) == base, 4);
        let second = base.byte_add(PAGE);
        let tail = base.byte_add(2 * PAGE);
        base.cast::<u32>().write_volatile(0x12345678);
        second.cast::<u32>().write_volatile(0x87654321);
        region(query(base, 5), a, a, 2 * PAGE, COMMIT, 4, 2, 6);
        region(
            query(second.byte_add(17), 7),
            a + PAGE,
            a,
            PAGE,
            COMMIT,
            4,
            2,
            8,
        );
        region(query(tail, 9), a + 2 * PAGE, a, 2 * PAGE, RESERVE, 0, 2, 10);
        let mut old = 0u32;
        require(
            VirtualProtect(base, 3 * PAGE, 2, &mut old) == 0 && GetLastError() == 487,
            11,
        );
        require(query(base, 12).protect == 4, 13);
        require(
            VirtualProtect(base, PAGE, 0, &mut old) == 0 && GetLastError() == 87,
            14,
        );
        require(
            VirtualProtect(base, 0, 2, &mut old) == 0 && GetLastError() == 87,
            15,
        );
        let mut start = base.byte_add(PAGE - 1);
        let mut bytes = 2;
        require(
            NtProtectVirtualMemory(GetCurrentProcess(), &mut start, &mut bytes, 2, &mut old) == 0
                && start == base
                && bytes == 2 * PAGE
                && old == 4,
            16,
        );
        require(
            query(base, 17).protect == 2 && base.cast::<u32>().read_volatile() == 0x12345678,
            18,
        );
        require(
            VirtualProtect(second, PAGE, 1, &mut old) != 0 && old == 2,
            19,
        );
        region(query(second, 20), a + PAGE, a, PAGE, COMMIT, 1, 2, 21);
        require(VirtualAlloc(base, 2 * PAGE, COMMIT, 4) == base, 22);
        region(query(base, 23), a, a, 2 * PAGE, COMMIT, 4, 2, 24);
        require(
            base.cast::<u32>().read_volatile() == 0x12345678
                && second.cast::<u32>().read_volatile() == 0x87654321,
            25,
        );
        for perm in [0x10, 0x20, 0x40, 4] {
            require(VirtualProtect(base, PAGE, perm, &mut old) != 0, 26);
            require(query(base, 27).protect == perm, 28);
        }
        let q = OpenProcess(0x400, 0, GetCurrentProcessId());
        let vm = OpenProcess(8, 0, GetCurrentProcessId());
        require(!q.is_null() && !vm.is_null(), 29);
        let mut m = MemoryBasicInformation::default();
        require(
            VirtualQueryEx(q, base, &mut m, SIZE) == SIZE && m.protect == 4,
            30,
        );
        require(
            VirtualProtectEx(q, base, PAGE, 2, &mut old) == 0 && GetLastError() == 5,
            31,
        );
        require(
            VirtualQueryEx(vm, base, &mut m, SIZE) == 0 && GetLastError() == 5,
            32,
        );
        require(
            VirtualProtectEx(vm, base, PAGE, 2, &mut old) != 0 && old == 4,
            33,
        );
        require(CloseHandle(q) != 0 && CloseHandle(vm) != 0, 34);
        let mut returned = 0;
        require(
            NtQueryVirtualMemory(
                GetCurrentProcess(),
                base,
                0,
                (&raw mut m).cast(),
                SIZE - 1,
                &mut returned,
            ) as u32
                == 0xc0000004,
            35,
        );
        require(
            NtQueryVirtualMemory(
                GetCurrentProcess(),
                base,
                0,
                (&raw mut m).cast(),
                SIZE,
                &mut returned,
            ) == 0
                && returned == SIZE
                && m.protect == 2,
            36,
        );
        require(VirtualFree(second, PAGE, 0x4000) != 0, 37);
        region(query(second, 38), a + PAGE, a, 3 * PAGE, RESERVE, 0, 2, 39);
        require(
            VirtualAlloc(second, PAGE, COMMIT, 4) == second
                && second.cast::<u32>().read_volatile() == 0,
            40,
        );
        require(VirtualFree(base, 0, 0x8000) != 0, 41);
        let m = query(base, 42);
        require(m.state == FREE && m.region_size >= 4 * PAGE, 43);
        require(query(start as *const c_void, 44).state == FREE, 45);
        let m = query(crate::start as *const c_void, 46);
        require(
            m.kind == 0x1000000 && m.state == COMMIT && m.protect == 0x20,
            47,
        );
        let m = query(0x7ffe0000usize as *const c_void, 48);
        require(m.state == COMMIT && m.protect == 2, 49);
    }
}

unsafe fn child() -> ! {
    unsafe {
        let handles = NAMES.map(|n| OpenEventW(0x100002, 0, wide(n).as_ptr()));
        require(handles.iter().all(|h| !h.is_null()), 61);
        let base = VirtualAlloc(CHILD_ADDRESS as *mut c_void, PAGE, COMMIT | RESERVE, 4);
        require(base as usize == CHILD_ADDRESS, 62);
        base.cast::<u32>().write_volatile(0x11223344);
        require(
            SetEvent(handles[0]) != 0 && WaitForSingleObject(handles[1], 10000) == 0,
            63,
        );
        require(query(base, 64).protect == 1, 65);
        require(
            SetEvent(handles[2]) != 0 && WaitForSingleObject(handles[3], 10000) == 0,
            66,
        );
        require(
            base.cast::<u32>().read_volatile() == 0x11223344 && query(base, 67).protect == 4,
            68,
        );
        require(VirtualFree(base, 0, 0x8000) != 0, 69);
        for h in handles {
            require(CloseHandle(h) != 0, 70);
        }
        ExitProcess(123);
    }
}

unsafe fn spawn(mode: &str) -> ProcessInformation {
    unsafe {
        let mut path = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), path.len() as u32) != 0,
            71,
        );
        let mut line = wide("vm-protection-services.exe ");
        line.pop();
        line.extend(mode.encode_utf16());
        line.push(0);
        let mut p = ProcessInformation::new();
        let startup = StartupInfo::new();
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
                &startup,
                &mut p,
            ) != 0,
            72,
        );
        require(CloseHandle(p.thread) != 0, 73);
        p
    }
}

unsafe fn cross_process() {
    unsafe {
        let handles = NAMES.map(|n| CreateEventW(null(), 0, 0, wide(n).as_ptr()));
        require(handles.iter().all(|h| !h.is_null()), 74);
        let p = spawn("child");
        require(WaitForSingleObject(handles[0], 10000) == 0, 75);
        let base = CHILD_ADDRESS as *mut c_void;
        let mut m = MemoryBasicInformation::default();
        require(
            VirtualQueryEx(p.process, base, &mut m, SIZE) == SIZE && m.protect == 4,
            76,
        );
        let mut old = 0;
        require(
            VirtualProtectEx(p.process, base, PAGE, 1, &mut old) != 0 && old == 4,
            77,
        );
        require(
            SetEvent(handles[1]) != 0 && WaitForSingleObject(handles[2], 10000) == 0,
            78,
        );
        require(
            VirtualProtectEx(p.process, base, PAGE, 4, &mut old) != 0 && old == 1,
            79,
        );
        require(
            SetEvent(handles[3]) != 0 && WaitForSingleObject(p.process, 10000) == 0,
            80,
        );
        let mut code = 0;
        require(
            GetExitCodeProcess(p.process, &mut code) != 0 && code == 123,
            81,
        );
        require(CloseHandle(p.process) != 0, 82);
        for h in handles {
            require(CloseHandle(h) != 0, 83);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let (mode, _) = command::argument(command::command_tail(command::command_line()));
    unsafe {
        if mode == "child".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            child()
        }
        if mode == "fault".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            SetErrorMode(3);
            let base = VirtualAlloc(null_mut(), PAGE, COMMIT | RESERVE, 4);
            require(!base.is_null(), 90);
            let mut old = 0;
            require(VirtualProtect(base, PAGE, 1, &mut old) != 0, 91);
            // Negative permission test in a disposable child.
            core::arch::asm!("mov eax, dword ptr [{address}]", address = in(reg) base, lateout("eax") _, options(nostack, readonly, preserves_flags));
            ExitProcess(92);
        }
        local();
        cross_process();
        let p = spawn("fault");
        require(WaitForSingleObject(p.process, 10000) == 0, 93);
        let mut code = 0;
        require(
            GetExitCodeProcess(p.process, &mut code) != 0 && code == 0xc0000005,
            94,
        );
        require(CloseHandle(p.process) != 0, 95);
        ExitProcess(0);
    }
}
