//! Guest-only x64 probe for verify_usb_write.py --large.
//! First run creates a new file. Subsequent runs only read it.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use deados_bindings::*;

const EDGE: usize = 8 * 1024 * 1024;
const INITIAL: usize = EDGE + 12345;
const SIZE: usize = 4 * EDGE;
const FILE: [u16; 13] = [68, 58, 92, 76, 65, 82, 71, 69, 46, 66, 73, 78, 0]; // D:\LARGE.BIN

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn pattern(index: usize) -> u8 {
    // Distinguish adjacent pages as well as positions within a page.
    (index as u8).wrapping_mul(37).wrapping_add(17) ^ (index >> 12) as u8 ^ (index >> 20) as u8
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let data = VirtualAlloc(null_mut(), SIZE, 0x3000, 4).cast::<u8>();
        check(!data.is_null(), 1);
        let mut file = CreateFileW(FILE.as_ptr(), 0x80000000, 1, null(), 3, 0, null_mut());
        let mut done = 0;
        if file as isize == -1 {
            check(GetLastError() == 2, 2);
            file = CreateFileW(FILE.as_ptr(), 0xc0000000, 0, null(), 1, 0, null_mut());
            check(file as isize != -1, 3);
            for i in 0..SIZE {
                data.add(i).write(pattern(i));
            }
            check(
                WriteFile(file, data.cast(), INITIAL as u32, &mut done, null_mut()) != 0,
                4,
            );
            check(done as usize == INITIAL, 5);
            // Retire the expanded index, then grow past the entire resident cache.
            check(SetFilePointerEx(file, 4097, null_mut(), 0) != 0, 18);
            check(SetEndOfFile(file) != 0, 19);
            check(SetFilePointerEx(file, 0, null_mut(), 0) != 0, 20);
            check(
                WriteFile(file, data.cast(), SIZE as u32, &mut done, null_mut()) != 0,
                21,
            );
            check(done as usize == SIZE, 22);
            check(
                WriteFile(file, data.cast(), 1, &mut done, null_mut()) == 0,
                23,
            );
            let mapping = CreateFileMappingW(file, null(), 4, 0, 0, null());
            check(!mapping.is_null(), 6);
            let view = MapViewOfFile(mapping, 2, 0, 0, 0).cast::<u8>();
            check(!view.is_null(), 7);
            for i in [EDGE - 1, EDGE, SIZE - 1] {
                check(view.add(i).read_volatile() == pattern(i), 8);
                view.add(i).write_volatile(!pattern(i));
            }
            check(FlushViewOfFile(view.cast(), 0) != 0, 9);
            check(
                UnmapViewOfFile(view.cast()) != 0 && CloseHandle(mapping) != 0,
                10,
            );
            check(FlushFileBuffers(file) != 0, 11);
            check(SetFilePointerEx(file, 0, null_mut(), 0) != 0, 12);
        } else {
            let mapping = CreateFileMappingW(file, null(), 2, 0, 0, null());
            check(!mapping.is_null(), 24);
            let view = MapViewOfFile(mapping, 4, 0, 0, 0).cast::<u8>();
            check(!view.is_null(), 25);
            check(view.add(SIZE - 1).read_volatile() == !pattern(SIZE - 1), 26);
            check(
                UnmapViewOfFile(view.cast()) != 0 && CloseHandle(mapping) != 0,
                27,
            );
        }
        let mut length = 0;
        check(
            GetFileSizeEx(file, &mut length) != 0 && length as usize == SIZE,
            13,
        );
        check(
            ReadFile(file, data.cast(), SIZE as u32, &mut done, null_mut()) != 0,
            14,
        );
        check(done as usize == SIZE, 15);
        for i in 0..SIZE {
            let flip = i == EDGE - 1 || i == EDGE || i == SIZE - 1;
            let expected = if flip { !pattern(i) } else { pattern(i) };
            check(data.add(i).read() == expected, 16);
        }
        check(
            CloseHandle(file) != 0 && VirtualFree(data.cast(), 0, 0x8000) != 0,
            17,
        );
        ExitProcess(0)
    }
}
