//! An entry callback must run once before its exports become usable.
#![no_std]
static mut READY: u64 = 0;
static mut ATTACHES: u64 = 0;
#[unsafe(no_mangle)]
pub extern "system" fn initialize(module: usize, reason: u32, reserved: usize) -> i32 {
    unsafe {
        if reason == 1 {
            ATTACHES += 1;
            READY = u64::from(module != 0) | u64::from(reserved != 0) << 8;
        }
        if reason == 0 {
            READY = 0;
        }
    }
    1
}
#[unsafe(no_mangle)]
pub extern "system" fn Ready() -> u64 {
    unsafe { ATTACHES << 32 | READY }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
