//! Check event and section isolation, lifetime, and reuse under load.
#![no_std]
#![no_main]
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

// Keep this independent of executable code and mutable program data.
// A plain COFF data definition avoids writing into a Rust immutable static.
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".section .fixture,\"dr\"",
    ".balign 4096",
    ".globl probe_page",
    "probe_page:",
    ".fill 4096,1,0x56",
);
#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    static mut probe_page: [u8; 4096];
}

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    // Use static storage to avoid relying on a CRT stack probing helper.
    static mut EVENTS: [Handle; 640] = [null_mut(); 640];
    unsafe {
        let slots = (&raw mut EVENTS).cast::<Handle>();
        for _ in 0..2 {
            for i in 0..640 {
                let h = CreateEventW(null(), 1, 0, null());
                require(!h.is_null(), 1000 + i as u32);
                slots.add(i).write(h);
            }
            for i in (0..640).step_by(2) {
                require(SetEvent(slots.add(i).read()) != 0, 2)
            }
            for i in 0..640 {
                let h = slots.add(i).read();
                require(
                    WaitForSingleObject(h, 0) == if i % 2 == 0 { 0 } else { 258 },
                    3,
                );
                require(CloseHandle(h) != 0, 4)
            }
        }
        for _ in 0..2 {
            for i in 0..140 {
                let h = CreateFileMappingW(usize::MAX as Handle, null(), 4, 0, 4096, null());
                require(!h.is_null(), 2000 + i as u32);
                slots.add(i).write(h);
                let view = MapViewOfFile(h, 2, 0, 0, 4096);
                require(!view.is_null(), 3000 + i as u32);
                slots.add(140 + i).write(view);
                view.cast::<u32>().write_volatile(i as u32);
            }
            for i in 0..140 {
                require(CloseHandle(slots.add(i).read()) != 0, 5);
                let view = slots.add(140 + i).read();
                require(view.cast::<u32>().read_volatile() == i as u32, 6);
                require(UnmapViewOfFile(view) != 0, 7);
            }
        }
        #[cfg(target_arch = "x86_64")]
        {
            let p = (&raw mut probe_page).cast::<u8>();
            let mut old = 0;
            require(
                VirtualProtect(p.cast(), 4096, 4, &mut old) != 0 && old == 2,
                8,
            );
            // Verify the initial bytes before changing the private copy.
            require(
                p.read_volatile() == 0x56 && p.add(4095).read_volatile() == 0x56,
                9,
            );
            p.write_volatile(0x82);
            require(VirtualProtect(p.cast(), 4096, 2, &mut old) != 0, 10);
            require(old == 4, 4000 + old);
            require(p.read_volatile() == 0x82, 11);
        }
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
