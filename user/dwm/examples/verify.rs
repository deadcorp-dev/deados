//! Private guest fixture. Run as an ordinary process to test isolation.
//! Select as the compositor on a disposable image to test stall recovery.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::{mem::zeroed, ptr::null_mut};
use deados_abi::compositor::*;
use deados_bindings::*;

#[link(name = "deados_runtime", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadOSCompositor(command: u64, buffer: *mut u32, argument: u64) -> u64;
}

fn verify() -> u32 {
    unsafe {
        let wait = DeadOSCompositor(WAIT, null_mut(), 0);
        let input = VirtualAlloc(null_mut(), INPUT_WORDS * 4, 0x3000, 4).cast::<u32>();
        if input.is_null() {
            return 10;
        }
        let words = DeadOSCompositor(ACQUIRE, input, INPUT_WORDS as u64);
        if wait == 1 {
            if !(HEADER as u64..=INPUT_WORDS as u64).contains(&words) {
                return 11;
            }
            let fence = u64::from(*input) | (u64::from(*input.add(1)) << 32);
            if DeadOSCompositor(PRESENT, input, fence + 1) != 0 {
                return 12;
            }
            OutputDebugStringA(c"compositor probe withholding frame".as_ptr().cast());
            Sleep(15000);
            return 13;
        }
        if wait != u64::MAX || words != u64::MAX || DeadOSCompositor(PRESENT, input, 1) != u64::MAX
        {
            return 14;
        }
        let snapshot = CreateToolhelp32Snapshot(2, 0);
        let mut entry: ProcessEntry = zeroed();
        entry.size = size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        let mut pid = 0;
        while more != 0 {
            if entry
                .image
                .starts_with(&deados_abi::ascii_wide::<8>("dwm.exe\0"))
            {
                pid = entry.pid;
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        if pid == 0 {
            return 15;
        }
        for rights in [0x10, 0x20, 0x8, 0x40, 0x1fffff] {
            if !OpenProcess(rights, 0, pid).is_null() || GetLastError() != 5 {
                return 16;
            }
        }
        let query = OpenProcess(0x1000, 0, pid);
        if query.is_null() || CloseHandle(query) == 0 {
            return 17;
        }
        OutputDebugStringA(c"compositor probe isolation passed".as_ptr().cast());
        0
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe { ExitProcess(verify()) }
}
