//! Sequential access to anonymous views, including aliases and private copies.
#![no_std]
#![no_main]

use core::ptr::null;
use win32::*;

const PAGE: usize = 4096;
const PAGES: usize = 6400;
const SIZE: usize = PAGES * PAGE + 16;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        for pass in 0..2 {
            let section =
                CreateFileMappingW(usize::MAX as Handle, null(), 4, 0, SIZE as u32, null());
            require(!section.is_null(), 1);
            let view = MapViewOfFile(section, 2, 0, 0, 0).cast::<u8>();
            let other = MapViewOfFile(section, 2, 0, 0, 0).cast::<u8>();
            let copy = MapViewOfFile(section, 1, 0, 0, 0).cast::<u8>();
            require(!view.is_null() && !other.is_null() && !copy.is_null(), 2);
            require(CloseHandle(section) != 0, 3);
            let boundary = view.add(37 * PAGE);
            other.add(37 * PAGE).write_volatile(19);
            require(other.add(37 * PAGE).read_volatile() == 19, 4);
            let then = GetTickCount64();
            for i in 0..=PAGES {
                let index = if pass == 0 { i } else { PAGES - i };
                let p = view.add(index * PAGE);
                require(p.read_volatile() == if p == boundary { 19 } else { 0 }, 5);
                if p != boundary {
                    p.write_volatile((index % 251 + 1) as u8);
                }
            }
            let mut elapsed = GetTickCount64().wrapping_sub(then);
            let mut line = *b"sequence ms=000000\0";
            for ch in line[12..18].iter_mut().rev() {
                *ch += (elapsed % 10) as u8;
                elapsed /= 10;
            }
            OutputDebugStringA(line.as_ptr());
            require(boundary.read_volatile() == 19, 6);
            boundary.write_volatile(38);
            view.add(SIZE - 1).write_volatile(73);
            for i in (0..=PAGES).rev() {
                require(
                    other.add(i * PAGE).read_volatile() == (i % 251 + 1) as u8,
                    7,
                );
            }
            require(other.add(SIZE - 1).read_volatile() == 73, 8);
            for i in 0..130 {
                copy.add(i * PAGE).write_volatile(255);
                require(view.add(i * PAGE).read_volatile() == (i + 1) as u8, 9);
            }
            require(UnmapViewOfFile(view.cast()) != 0, 10);
            require(
                copy.add(129 * PAGE).read_volatile() == 255
                    && other.add(129 * PAGE).read_volatile() == 130,
                11,
            );
            require(
                UnmapViewOfFile(other.cast()) != 0 && UnmapViewOfFile(copy.cast()) != 0,
                12,
            );
        }
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
