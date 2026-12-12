//! Process priority, thread deltas, snapshots and retained handles.
//! Run with an ordinary token without SeIncreaseBasePriorityPrivilege.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

const SENTINEL: u32 = 0x711;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

unsafe fn snapshot_base() -> i32 {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(2, 0);
        require(snapshot as usize != usize::MAX, 10);
        let mut entry: ProcessEntry = core::mem::zeroed();
        entry.size = size_of::<ProcessEntry>() as u32;
        let mut ok = Process32FirstW(snapshot, &mut entry);
        while ok != 0 && entry.pid != GetCurrentProcessId() {
            ok = Process32NextW(snapshot, &mut entry);
        }
        require(CloseHandle(snapshot) != 0 && ok != 0, 11);
        entry.base_priority
    }
}

unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    unsafe {
        require(GetThreadPriority(GetCurrentThread()) == -2, 12);
        GetPriorityClass(GetCurrentProcess())
    }
}

unsafe fn child(parent: u32, flags: u32, expected: u32, code: u32) {
    unsafe {
        let mut path = [0u16; 260];
        let len = GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 260);
        require(len > 0 && len < 260, code);
        let mut line = [b'!' as u16, 0];
        let mut info = ProcessInformation::new();
        let process = GetCurrentProcess();
        require(SetPriorityClass(process, parent) != 0, code + 1);
        require(
            CreateProcessW(
                path.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                flags,
                null(),
                null(),
                &StartupInfo::new(),
                &mut info,
            ) != 0,
            code + 2,
        );
        require(SetPriorityClass(process, 0x20) != 0, code + 3);
        require(WaitForSingleObject(info.process, 15000) == 0, code + 4);
        let mut status = 0;
        require(
            GetExitCodeProcess(info.process, &mut status) != 0 && status == expected,
            code + 5,
        );
        require(GetPriorityClass(info.process) == expected, code + 6);
        require(
            SetPriorityClass(info.process, 0x80) != 0 && GetPriorityClass(info.process) == 0x80,
            code + 7,
        );
        require(GetPriorityClass(process) == 0x20, code + 8);
        require(
            CloseHandle(info.thread) != 0 && CloseHandle(info.process) != 0,
            code + 9,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let process = GetCurrentProcess();
        if *GetCommandLineW() == b'!' as u16 {
            ExitProcess(GetPriorityClass(process));
        }
        let pid = GetCurrentProcessId();
        let query = OpenProcess(0x1000, 0, pid);
        let set = OpenProcess(0x200, 0, pid);
        require(!query.is_null() && !set.is_null(), 13);
        require(
            SetPriorityClass(query, 0x40) == 0 && GetLastError() == 5,
            14,
        );
        require(GetPriorityClass(set) == 0 && GetLastError() == 5, 15);
        require(
            SetPriorityClass(null_mut(), 0) == 0 && GetLastError() == 87,
            16,
        );
        require(GetPriorityClass(null_mut()) == 0 && GetLastError() == 6, 17);
        require(
            SetPriorityClass(null_mut(), 0x20) == 0 && GetLastError() == 6,
            18,
        );
        require(
            SetPriorityClass(set, 0x4000) != 0 && GetPriorityClass(query) == 0x4000,
            19,
        );
        let thread = CreateThread(null(), 0, Some(worker), null_mut(), 4, null_mut());
        require(!thread.is_null() && GetThreadPriority(thread) == 0, 20);
        require(GetPriorityClass(thread) == 0 && GetLastError() == 6, 21);
        require(
            SetPriorityClass(thread, 0x40) == 0 && GetLastError() == 6,
            22,
        );
        require(SetThreadPriority(thread, -2) != 0, 23);
        let current = GetCurrentThread();
        require(SetThreadPriority(current, 1) != 0, 24);
        for (request, expected, base) in [
            (0x40, 0x40, 4),
            (0x4000, 0x4000, 6),
            (0x20, 0x20, 8),
            (0x8000, 0x8000, 10),
            (0x80, 0x80, 13),
            (0x100, 0x80, 13),
            (0x60, 0x40, 4),
            (0x21, 0x20, 8),
        ] {
            SetLastError(SENTINEL);
            require(
                SetPriorityClass(process, request) != 0 && GetLastError() == SENTINEL,
                25,
            );
            require(
                GetPriorityClass(query) == expected && GetLastError() == SENTINEL,
                26,
            );
            require(
                GetThreadPriority(current) == 1 && GetThreadPriority(thread) == -2,
                27,
            );
            require(snapshot_base() == base, 28);
        }
        require(
            SetPriorityClass(set, 1) == 0
                && GetLastError() == 87
                && GetPriorityClass(query) == 0x20,
            29,
        );
        require(SetThreadPriority(current, 0) != 0, 30);
        require(
            ResumeThread(thread) == 1 && WaitForSingleObject(thread, 15000) == 0,
            31,
        );
        let mut status = 0;
        require(
            GetExitCodeThread(thread, &mut status) != 0 && status == 0x20,
            32,
        );
        require(
            CloseHandle(thread) != 0 && CloseHandle(query) != 0 && CloseHandle(set) != 0,
            33,
        );
        require(GetPriorityClass(query) == 0 && GetLastError() == 6, 34);
        child(0x40, 0, 0x40, 40);
        child(0x4000, 0, 0x4000, 50);
        child(0x8000, 0, 0x20, 60);
        child(0x40, 0x8000, 0x8000, 70);
        ExitProcess(0)
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
