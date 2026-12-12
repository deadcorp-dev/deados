//! Same import-free PE32 fault probe on NT 10 WoW64 and DeadOS: an
//! unhandled write to the reserved first page ends the process with
//! STATUS_ACCESS_VIOLATION (0xC0000005) as its exit code.
#![no_std]
#![no_main]
#![cfg(target_arch = "x86")]

#[unsafe(no_mangle)]
pub extern "C" fn start() -> u32 {
    unsafe { core::ptr::with_exposed_provenance_mut::<u32>(16).write_volatile(1) };
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
