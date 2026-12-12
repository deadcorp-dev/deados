//! Change permissions on a dedicated writable image page without losing its contents.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[repr(C, align(4096))]
struct Page([u8; 4096]);
#[unsafe(link_section = ".state")]
static mut PAGE: Page = Page([77; 4096]);

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let p = (&raw mut PAGE).cast::<u8>();
        require(p != null_mut() && GetModuleHandleW(null()) != null_mut(), 8);
        require(p as usize & 4095 == 0, 1);
        let mut q: MemoryBasicInformation = core::mem::zeroed();
        let bytes = size_of::<MemoryBasicInformation>();
        require(
            VirtualQuery(p.cast(), &mut q, bytes) == bytes
                && q.kind == 0x1000000
                && matches!(q.protect, 4 | 8),
            2,
        );
        let mut old = 0;
        require(VirtualProtect(p.add(2).cast(), 5, 2, &mut old) != 0, 3);
        require(matches!(old, 4 | 8) && p.read_volatile() == 77, 4);
        require(
            VirtualQuery(p.cast(), &mut q, bytes) == bytes && q.protect == 2 && q.kind == 0x1000000,
            5,
        );
        require(
            VirtualProtect(p.cast(), 4096, 4, &mut old) != 0 && old == 2,
            6,
        );
        p.write_volatile(19);
        require(
            VirtualProtect(p.cast(), 4096, 2, &mut old) != 0 && old == 4 && p.read_volatile() == 19,
            7,
        );
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
