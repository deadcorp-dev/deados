//! Executable whose source and image both exceed the previous fixed arenas.
#![no_std]
#![no_main]
extern crate deados_startup;
use win32::*;
const SIZE: usize = 3 * 1024 * 1024;
#[repr(align(4096))]
struct Aligned([u8; SIZE]);
static DATA: Aligned = Aligned([0x79; SIZE]);
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let p = DATA.0.as_ptr();
        for i in [0, SIZE / 2, SIZE - 1] {
            if p.add(i).read_volatile() != 0x79 {
                ExitProcess(1);
            }
        }
        if K32EmptyWorkingSet(GetCurrentProcess()) == 0 {
            ExitProcess(2);
        }
        for i in [SIZE - 1, SIZE / 2, 0] {
            if p.add(i).read_volatile() != 0x79 {
                ExitProcess(3);
            }
        }
        ExitProcess(0);
    }
}
