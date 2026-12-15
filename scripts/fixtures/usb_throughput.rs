//! Guest-only x64 copy benchmark for verify_usb_write.py --throughput.
//! Run on a fresh fixture. The host checks both files after ejection.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use deados_bindings::*;

const SIZE: u32 = 8 * 1024 * 1024 + 512;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn ticks() -> i64 {
    let mut time = 0;
    check(unsafe { QueryPerformanceCounter(&mut time) } != 0, 1);
    time
}

fn open(path: &[u8; 13], write: bool) -> Handle {
    let name = path.map(u16::from);
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            if write { 0x40000000 } else { 0x80000000 },
            0,
            null(),
            if write { 1 } else { 3 },
            0,
            null_mut(),
        )
    };
    check(handle as isize != -1, if write { 3 } else { 2 });
    handle
}

fn save(path: &[u8; 13], bytes: *const u8, size: u32) {
    let file = open(path, true);
    let mut done = 0;
    unsafe {
        check(
            WriteFile(file, bytes.cast(), size, &mut done, null_mut()) != 0 && done == size,
            4,
        );
        check(FlushFileBuffers(file) != 0, 5);
        check(CloseHandle(file) != 0, 6);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut frequency = 0;
        check(
            QueryPerformanceFrequency(&mut frequency) != 0 && frequency > 0,
            7,
        );
        let start = ticks();
        let data = VirtualAlloc(null_mut(), SIZE as usize, 0x3000, 4);
        check(!data.is_null(), 8);
        let read_start = ticks();
        let file = open(b"D:\\INPUT.BIN\0", false);
        let mut done = 0;
        check(
            ReadFile(file, data, SIZE, &mut done, null_mut()) != 0 && done == SIZE,
            9,
        );
        check(CloseHandle(file) != 0, 10);
        let write_start = ticks();
        save(b"D:\\SAVED.BIN\0", data.cast(), SIZE);
        let write_end = ticks();
        check(VirtualFree(data, 0, 0x8000) != 0, 11);
        let sample = [
            frequency,
            write_start - read_start,
            write_end - write_start,
            ticks() - start,
        ];
        save(
            b"D:\\TIMES.BIN\0",
            sample.as_ptr().cast(),
            core::mem::size_of_val(&sample) as u32,
        );
        ExitProcess(0)
    }
}
