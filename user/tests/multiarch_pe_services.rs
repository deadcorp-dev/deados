//! Genuine Rust/LLD PE images on a disposable mounted drive. Windows
//! supports the x86 child; DeadOS currently must refuse foreign execution.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, *};

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn path(drive: u16, leaf: &str) -> Vec<u16> {
    [drive, 58, 92]
        .into_iter()
        .chain(leaf.encode_utf16())
        .chain([0])
        .collect()
}

unsafe fn launch(exe: &[u16], directory: &[u16]) -> Result<u32, u32> {
    unsafe {
        let mut information = ProcessInformation::new();
        if CreateProcessW(
            exe.as_ptr(),
            null_mut(),
            null(),
            null(),
            0,
            0,
            null(),
            directory.as_ptr(),
            &StartupInfo::new(),
            &mut information,
        ) == 0
        {
            return Err(GetLastError());
        }
        require(CloseHandle(information.thread) != 0, 10);
        require(WaitForSingleObject(information.process, 30000) == 0, 11);
        let mut status = 0;
        require(
            GetExitCodeProcess(information.process, &mut status) != 0,
            12,
        );
        require(CloseHandle(information.process) != 0, 13);
        Ok(status)
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        SetErrorMode(0x8003);
    }
    let (drive, used) = command::argument(command::command_tail(command::command_line()));
    require(drive.len() == 1 && (65..=90).contains(&drive[0]), 2);
    let tail = command::command_tail(command::command_line());
    let native = command::argument(&tail[used..])
        .0
        .iter()
        .copied()
        .eq("windows".encode_utf16());
    let root = path(drive[0], "");
    unsafe {
        // Repeat the failures: the source lease and transient staging must
        // retire each time, leaving a later native executable runnable.
        for _ in 0..2 {
            let x86 = launch(&path(drive[0], "x86.exe"), &root);
            if native {
                require(x86 == Ok(42), 20);
            } else {
                require(x86 == Err(193), 21);
            }
            let arm = launch(&path(drive[0], "arm64.exe"), &root);
            if native {
                require(matches!(arm, Err(193 | 216)), 22);
            } else {
                require(arm == Err(193), 23);
            }
            require(launch(&path(drive[0], "amd64.exe"), &root) == Ok(42), 24);
        }
        ExitProcess(0)
    }
}
