//! Private MEM_RESET ranges on NT 10 build 26100.
#![no_std]
#![no_main]

use core::ptr::null_mut;
use win32::{
    ExitProcess, GetLastError, MemoryBasicInformation, VirtualAlloc, VirtualFree, VirtualProtect,
    VirtualQuery,
};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtAllocateVirtualMemory(
        process: usize,
        base: *mut *mut core::ffi::c_void,
        zero_bits: usize,
        size: *mut usize,
        flags: u32,
        protect: u32,
    ) -> u32;
}

const PAGE: usize = 4096;
const RESET: u32 = 0x80000;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let p = VirtualAlloc(null_mut(), 4 * PAGE, 0x2000, 4);
        check(!p.is_null(), 1);
        check(VirtualAlloc(p, 3 * PAGE, 0x1000, 4) == p, 2);
        let middle = p.byte_add(PAGE);
        let last = p.byte_add(2 * PAGE);
        p.cast::<u8>().write_volatile(11);
        middle.cast::<u8>().write_volatile(22);
        last.cast::<u8>().write_volatile(33);
        let mut old = 0;
        check(
            VirtualProtect(middle, PAGE, 2, &mut old) != 0 && old == 4,
            3,
        );

        // Only complete pages are selected. Contents of a reset page are unspecified.
        check(VirtualAlloc(p.byte_add(1), 2 * PAGE, RESET, 1) == middle, 4);
        check(
            p.cast::<u8>().read_volatile() == 11 && last.cast::<u8>().read_volatile() == 33,
            5,
        );
        let mut info = MemoryBasicInformation::default();
        check(
            VirtualQuery(middle, &mut info, size_of_val(&info)) == size_of_val(&info),
            6,
        );
        check(
            info.state == 0x1000 && info.protect == 2 && info.allocation_base == p,
            7,
        );
        check(
            VirtualProtect(middle, PAGE, 4, &mut old) != 0 && old == 2,
            8,
        );
        middle.cast::<u8>().write_volatile(44);
        check(middle.cast::<u8>().read_volatile() == 44, 9);
        check(
            VirtualAlloc(p, PAGE - 1, RESET, 4).is_null() && GetLastError() == 487,
            10,
        );
        check(
            VirtualAlloc(p, PAGE, RESET | 0x1000, 4).is_null() && GetLastError() == 87,
            11,
        );
        check(
            VirtualAlloc(p, PAGE, RESET, 0).is_null() && GetLastError() == 87,
            12,
        );
        check(
            VirtualAlloc(p, 5 * PAGE, RESET, 4).is_null() && GetLastError() == 487,
            13,
        );
        check(p.cast::<u8>().read_volatile() == 11, 14);
        check(VirtualAlloc(last, 2 * PAGE, RESET, 4) == last, 15);
        check(
            VirtualQuery(last.byte_add(PAGE), &mut info, size_of_val(&info)) != 0,
            16,
        );
        check(info.state == 0x2000, 17);
        let mut start = p.byte_add(5);
        let mut bytes = 2 * PAGE;
        check(
            NtAllocateVirtualMemory(usize::MAX, &mut start, 0, &mut bytes, RESET, 4) == 0,
            20,
        );
        check(start == middle && bytes == PAGE, 21);
        bytes = 1;
        check(
            NtAllocateVirtualMemory(usize::MAX, &mut start, 0, &mut bytes, RESET, 4) == 0xc0000018,
            22,
        );
        check(start == middle && bytes == 1, 23);
        check(VirtualFree(p, 0, 0x8000) != 0, 18);
        check(
            VirtualAlloc(p, PAGE, RESET, 4).is_null() && GetLastError() == 487,
            19,
        );
        ExitProcess(0)
    }
}
