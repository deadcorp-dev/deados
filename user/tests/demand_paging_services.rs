//! Same PE on Windows NT 10 and DeadOS: demand-zero contents, accounting,
//! deferred hardware faults, kernel copies and independent physical ownership.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, Ordering::*},
};
use win32::{command, *};

const PAGE: usize = 4096;
const BYTES: usize = 2 * 1024 * 1024;
static READY: AtomicU32 = AtomicU32::new(0);
static GO: AtomicU32 = AtomicU32::new(0);

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn memory() -> ProcessMemory {
    let mut m: ProcessMemory = unsafe { core::mem::zeroed() };
    m.size = size_of::<ProcessMemory>() as u32;
    require(
        unsafe {
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut m,
                size_of::<ProcessMemory>() as u32,
            )
        } != 0,
        1,
    );
    m
}
unsafe fn accounting() {
    unsafe {
        let _ = memory(); // warm the provider before observing increments
        let before = memory();
        let p = VirtualAlloc(null_mut(), BYTES, 0x3000, 4);
        require(!p.is_null(), 2);
        let after = memory();
        require(after.pagefile >= before.pagefile + BYTES, 3);
        require(after.working_set < before.working_set + BYTES / 2, 4);
        let mut info = MemoryBasicInformation::default();
        require(
            VirtualQuery(p, &mut info, size_of::<MemoryBasicInformation>()) != 0
                && info.state == 0x1000
                && info.region_size == BYTES
                && info.protect == 4,
            5,
        );
        for offset in (0..BYTES / 2).step_by(PAGE) {
            let at = p.byte_add(offset).cast::<u32>();
            require(at.read_volatile() == 0, 6);
            at.write_volatile((offset / PAGE + 1) as u32);
        }
        let touched = memory();
        require(touched.working_set >= after.working_set + BYTES / 4, 7);
        require(
            touched.page_faults.wrapping_sub(after.page_faults) >= (BYTES / 2 / PAGE) as u32,
            8,
        );
        require(touched.pagefile >= after.pagefile, 9);
        let mut old = 0;
        let pending = p.byte_add(BYTES / 2);
        require(
            VirtualProtect(pending, PAGE, 1, &mut old) != 0 && old == 4,
            10,
        );
        require(
            VirtualProtect(pending, PAGE, 2, &mut old) != 0 && old == 1,
            11,
        );
        require(pending.cast::<u32>().read_volatile() == 0, 12);
        require(VirtualFree(p, BYTES / 2, 0x4000) != 0, 13);
        let decommitted = memory();
        require(decommitted.pagefile + BYTES / 2 <= touched.pagefile, 14);
        require(VirtualAlloc(p, BYTES / 2, 0x1000, 4) == p, 15);
        require(p.cast::<u32>().read_volatile() == 0, 16);
        require(VirtualFree(p, 0, 0x8000) != 0, 17);
        let freed = memory();
        require(freed.pagefile + BYTES / 2 <= after.pagefile, 18);
    }
}

unsafe fn kernel_buffers(path: &[u16]) {
    unsafe {
        let buffer = VirtualAlloc(null_mut(), PAGE * 6, 0x3000, 4);
        require(!buffer.is_null(), 20);
        // Query output starts on untouched committed pages.
        let info = buffer.byte_add(4 * PAGE).cast::<MemoryBasicInformation>();
        let returned = buffer.byte_add(5 * PAGE).cast::<usize>();
        require(
            NtQueryVirtualMemory(
                GetCurrentProcess(),
                buffer,
                0,
                info.cast(),
                size_of::<MemoryBasicInformation>(),
                returned,
            ) == 0,
            21,
        );
        require(
            returned.read_volatile() == size_of::<MemoryBasicInformation>()
                && (*info).state == 0x1000,
            22,
        );
        let file = CreateFileW(path.as_ptr(), 0xc0000000, 0, null(), 1, 0x80, null_mut());
        require(!file.is_null() && file as usize != usize::MAX, 23);
        let mut written = 0;
        // The source has never been initialized by user instructions.
        require(
            WriteFile(file, buffer, PAGE as u32, &mut written, null_mut()) != 0
                && written == PAGE as u32,
            24,
        );
        require(SetFilePointerEx(file, 0, null_mut(), 0) != 0, 25);
        // A kernel write crosses two still-untouched committed pages.
        let dest = buffer.byte_add(2 * PAGE - 128);
        let mut read = 0;
        require(
            ReadFile(file, dest, PAGE as u32, &mut read, null_mut()) != 0 && read == PAGE as u32,
            26,
        );
        for i in 0..PAGE {
            require(dest.byte_add(i).cast::<u8>().read_volatile() == 0, 27);
        }
        require(SetFilePointerEx(file, 0, null_mut(), 0) != 0, 28);
        let data = [0x5au8; 256];
        require(
            WriteFile(file, data.as_ptr().cast(), 256, &mut written, null_mut()) != 0
                && written == 256,
            29,
        );
        require(SetFilePointerEx(file, 0, null_mut(), 0) != 0, 30);
        let dest = buffer.byte_add(3 * PAGE);
        require(
            ReadFile(file, dest, 256, &mut read, null_mut()) != 0 && read == 256,
            31,
        );
        for i in 0..256 {
            require(dest.byte_add(i).cast::<u8>().read_volatile() == 0x5a, 32);
        }
        require(dest.byte_add(256).cast::<u8>().read_volatile() == 0, 33);
        require(
            CloseHandle(file) != 0 && DeleteFileW(path.as_ptr()) != 0,
            34,
        );
        require(VirtualFree(buffer, 0, 0x8000) != 0, 35);
    }
}

unsafe extern "system" fn worker(parameter: *mut c_void) -> u32 {
    READY.fetch_add(1, Release);
    while GO.load(Acquire) == 0 {
        unsafe {
            Sleep(0);
        }
    }
    for offset in (0..16 * PAGE).step_by(PAGE) {
        let value = unsafe { AtomicU32::from_ptr(parameter.byte_add(offset).cast::<u32>()) };
        require(value.fetch_add(1, AcqRel) < 2, 41);
    }
    unsafe { GetCurrentProcessorNumber() }
}

unsafe fn concurrent() {
    unsafe {
        let p = VirtualAlloc(null_mut(), 16 * PAGE, 0x3000, 4);
        require(!p.is_null(), 40);
        let mut mask = 0usize;
        let mut system = 0usize;
        require(
            GetProcessAffinityMask(GetCurrentProcess(), &mut mask, &mut system) != 0 && mask != 0,
            42,
        );
        let first = mask & mask.wrapping_neg();
        let rest = mask & !first;
        let second = if rest == 0 {
            first
        } else {
            rest & rest.wrapping_neg()
        };
        let workers = [first, second].map(|bit| {
            let h = CreateThread(null(), 0, Some(worker), p, 4, null_mut());
            require(!h.is_null(), 43);
            require(
                SetThreadAffinityMask(h, bit) != 0 && ResumeThread(h) == 1,
                44,
            );
            h
        });
        for _ in 0..10000 {
            if READY.load(Acquire) == 2 {
                break;
            }
            Sleep(1);
        }
        require(READY.load(Acquire) == 2, 45);
        GO.store(1, Release);
        for (h, bit) in workers.into_iter().zip([first, second]) {
            require(WaitForSingleObject(h, 10000) == 0, 46);
            let mut cpu = 0;
            require(
                GetExitCodeThread(h, &mut cpu) != 0 && cpu < usize::BITS && (1usize << cpu) == bit,
                47,
            );
            require(CloseHandle(h) != 0, 48);
        }
        for offset in (0..16 * PAGE).step_by(PAGE) {
            require(p.byte_add(offset).cast::<u32>().read_volatile() == 2, 49);
        }
        require(VirtualFree(p, 0, 0x8000) != 0, 50);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let (path, _) = command::argument(command::command_tail(command::command_line()));
    require(!path.is_empty(), 51);
    let path = command::terminated(&path);
    unsafe {
        accounting();
        kernel_buffers(&path);
        concurrent();
        ExitProcess(0);
    }
}
