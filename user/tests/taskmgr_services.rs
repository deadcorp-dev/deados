//! Focused, ordinary Windows PE test for Task Manager's system APIs.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{
    runtime::{OwnedHandle, string, wide},
    *,
};
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn entry() -> ProcessEntry {
    let mut result: ProcessEntry = unsafe { core::mem::zeroed() };
    result.size = size_of::<ProcessEntry>() as u32;
    result
}
unsafe fn has(snapshot: Handle, pid: u32) -> bool {
    unsafe {
        let mut row = entry();
        let mut found = false;
        let mut next = Process32FirstW(snapshot, &mut row);
        while next != 0 {
            if row.pid == pid {
                found = true;
                require(row.threads > 0 && row.image[0] != 0, 14);
            }
            next = Process32NextW(snapshot, &mut row);
        }
        require(GetLastError() == 18, 15);
        found
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let line = string(win32::runtime::units(GetCommandLineW()));
        if line.ends_with(" --child") {
            Sleep(1500);
            ExitProcess(37);
        }
        let pid = GetCurrentProcessId();
        for _ in 0..24 {
            let snap = CreateToolhelp32Snapshot(2, 0);
            require(snap as usize != usize::MAX, 10);
            let mut invalid = entry();
            invalid.size = 0;
            require(Process32FirstW(snap, &mut invalid) == 0, 11);
            require(has(snap, pid), 12);
            require(CloseHandle(snap) != 0, 13);
            let mut row = entry();
            require(Process32FirstW(snap, &mut row) == 0, 16);
        }
        let mut path = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512) > 0,
            20,
        );
        let mut command = wide(&alloc::format!("\"{}\" --child", string(&path)));
        let startup = StartupInfo::new();
        let mut child = ProcessInformation::new();
        require(
            CreateProcessW(
                path.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &startup,
                &mut child,
            ) != 0,
            21,
        );
        let snap = OwnedHandle::new(CreateToolhelp32Snapshot(2, 0)).unwrap();
        require(has(snap.raw(), child.process_id), 22);
        let open = OwnedHandle::new(OpenProcess(0x1000, 0, child.process_id)).unwrap();
        require(WaitForSingleObject(child.process, 5000) == 0, 23);
        let mut code = 0;
        require(
            GetExitCodeProcess(open.raw(), &mut code) != 0 && code == 37,
            24,
        );
        require(has(snap.raw(), child.process_id), 25);
        require(
            CloseHandle(child.thread) != 0 && CloseHandle(child.process) != 0,
            26,
        );
        drop(open);
        drop(snap);
        let next = OwnedHandle::new(CreateToolhelp32Snapshot(2, 0)).unwrap();
        require(!has(next.raw(), child.process_id), 27);
        require(OpenProcess(1, 0, 0).is_null() && GetLastError() == 87, 28);
        drop(next);
        let (mut a, mut b, mut c) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        require(
            GetSystemTimes(&mut a, &mut b, &mut c) != 0 && b.ticks() >= a.ticks(),
            30,
        );
        let before = [a.ticks(), b.ticks(), c.ticks()];
        Sleep(200);
        require(
            GetSystemTimes(&mut a, &mut b, &mut c) != 0
                && a.ticks() >= before[0]
                && b.ticks() >= before[1]
                && c.ticks() >= before[2]
                && b.ticks() + c.ticks() > before[1] + before[2],
            31,
        );
        let mut memory: MemoryStatus = core::mem::zeroed();
        require(GlobalMemoryStatusEx(&mut memory) == 0, 32);
        memory.size = size_of::<MemoryStatus>() as u32;
        require(
            GlobalMemoryStatusEx(&mut memory) != 0
                && memory.total_physical >= memory.available_physical
                && memory.total_physical > 0
                && memory.load <= 100
                && memory.total_virtual >= memory.available_virtual
                && memory.total_pagefile >= memory.available_pagefile,
            33,
        );
        ExitProcess(0);
    }
}
