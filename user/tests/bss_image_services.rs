//! Large virtual image with little on-disk data and a real Win32 entry.
#![no_std]
#![no_main]
extern crate deados_startup;
use win32::*;
#[cfg(feature = "huge-bss")]
const SIZE: usize = 64 * 1024 * 1024;
#[cfg(not(feature = "huge-bss"))]
const SIZE: usize = 16 * 1024 * 1024;
static mut DATA: [u8; SIZE] = [0; SIZE];
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let p = (&raw mut DATA).cast::<u8>();
        for (offset, value) in [(0, 0x37), (SIZE / 2, 0x52), (SIZE - 1, 0x79)] {
            if p.add(offset).read_volatile() != 0 {
                ExitProcess(1);
            }
            p.add(offset).write_volatile(value);
        }
        if K32EmptyWorkingSet(GetCurrentProcess()) == 0 {
            ExitProcess(2);
        }
        for (offset, value) in [(0, 0x37), (SIZE / 2, 0x52), (SIZE - 1, 0x79)] {
            if p.add(offset).read_volatile() != value {
                ExitProcess(3);
            }
        }
        ExitProcess(0);
    }
}
