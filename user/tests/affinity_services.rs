//! Unchanged native NT 10 and DeadOS probe for processor masks and actual placement.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::*;

fn require(condition: bool, code: u32) {
    if !condition {
        unsafe { ExitProcess(code) }
    }
}

fn cpu(mask: usize, code: u32) {
    require(
        unsafe { (1usize << GetCurrentProcessorNumber()) & mask != 0 },
        code,
    );
}

#[inline(never)]
fn stack() {
    let mut data = core::mem::MaybeUninit::<[u8; 98304]>::uninit();
    let bytes = data.as_mut_ptr().cast::<u8>();
    unsafe {
        for i in (0..98304).step_by(4096) {
            bytes.add(i).write_volatile((i / 4096) as u8);
        }
        for i in (0..98304).step_by(4096) {
            require(bytes.add(i).read_volatile() == (i / 4096) as u8, 32);
        }
    }
}

unsafe extern "system" fn worker(parameter: *mut c_void) -> u32 {
    let mask = parameter as usize;
    cpu(mask, 33);
    stack();
    cpu(mask, 34);
    unsafe {
        Sleep(20);
        cpu(mask, 35);
        let p = VirtualAlloc(null_mut(), 4096, 0x3000, 4);
        require(!p.is_null(), 36);
        p.cast::<u32>().write_volatile(0x10203040);
        cpu(mask, 37);
        require(VirtualFree(p, 0, 0x8000) != 0, 38);
        cpu(mask, 39);
    }
    123
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let process = GetCurrentProcess();
        let thread = GetCurrentThread();
        let (mut original, mut system) = (0usize, 0usize);
        require(
            GetProcessAffinityMask(process, &mut original, &mut system) != 0,
            1,
        );
        require(original != 0 && original & !system == 0, 2);
        let first = original & original.wrapping_neg();
        let rest = original & !first;
        let last = if rest != 0 {
            rest & rest.wrapping_neg()
        } else {
            first
        };
        require(
            SetProcessAffinityMask(process, 0) == 0 && GetLastError() == 87,
            3,
        );
        require(
            SetThreadAffinityMask(thread, 0) == 0 && GetLastError() == 87,
            4,
        );
        if system != usize::MAX {
            let outside = !system & (!system).wrapping_neg();
            require(
                SetProcessAffinityMask(process, outside) == 0 && GetLastError() == 87,
                5,
            );
            require(
                SetThreadAffinityMask(thread, outside) == 0 && GetLastError() == 87,
                6,
            );
        }
        let query = OpenProcess(0x1000, 0, GetCurrentProcessId());
        require(!query.is_null(), 7);
        let (mut got, mut all) = (0, 0);
        require(
            GetProcessAffinityMask(query, &mut got, &mut all) != 0
                && got == original
                && all == system,
            8,
        );
        require(
            SetProcessAffinityMask(query, first) == 0 && GetLastError() == 5,
            9,
        );
        require(CloseHandle(query) != 0, 10);

        for (access, allowed) in [
            (0x0020, false),
            (0x0800, false),
            (0x0020 | 0x0040, true),
        ] {
            let mut handle = null_mut();
            require(
                DuplicateHandle(process, thread, process, &mut handle, access, 0, 0) != 0,
                32,
            );
            let previous = SetThreadAffinityMask(handle, original);
            if allowed {
                require(previous == original, 33);
            } else {
                require(previous == 0 && GetLastError() == 5, 34);
            }
            require(CloseHandle(handle) != 0, 35);
        }

        require(SetThreadAffinityMask(thread, last) == original, 11);
        cpu(last, 12);
        stack();
        cpu(last, 13);
        Sleep(20);
        cpu(last, 14);
        require(SetThreadAffinityMask(thread, first) == last, 15);
        cpu(first, 16);

        let handle = OpenProcess(0x1200, 0, GetCurrentProcessId());
        require(!handle.is_null(), 17);
        // Updating the process replaces even a previously explicit thread mask.
        require(SetProcessAffinityMask(handle, last) != 0, 18);
        cpu(last, 19);
        require(
            GetProcessAffinityMask(handle, &mut got, &mut all) != 0 && got == last && all == system,
            20,
        );
        require(SetThreadAffinityMask(thread, last) == last, 21);
        if first != last {
            require(
                SetThreadAffinityMask(thread, first) == 0 && GetLastError() == 87,
                22,
            );
        }
        let worker = CreateThread(null(), 0, Some(worker), last as *mut c_void, 0, null_mut());
        require(!worker.is_null(), 23);
        require(WaitForSingleObject(worker, 10000) == 0, 24);
        let mut exit = 0;
        require(GetExitCodeThread(worker, &mut exit) != 0 && exit == 123, 25);
        require(CloseHandle(worker) != 0, 26);
        cpu(last, 27);
        require(SetProcessAffinityMask(handle, original) != 0, 28);
        require(
            GetProcessAffinityMask(process, &mut got, &mut all) != 0 && got == original,
            29,
        );
        require(SetThreadAffinityMask(thread, original) == original, 30);
        require(CloseHandle(handle) != 0, 31);
    }
    unsafe { ExitProcess(0) }
}
