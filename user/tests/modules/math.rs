//! Authored DLL fixture: real code, read-only payload, mutable data and relocations.
#![no_std]
static DATA: [u8; 65536] = [127; 65536];
static mut VALUE: u64 = 100;
fn sum(a: u64, b: u64) -> u64 {
    a + b + u64::from(unsafe { (&raw const DATA).cast::<u8>().read_volatile() })
}
static PROCEDURE: fn(u64, u64) -> u64 = sum;
#[unsafe(no_mangle)]
pub extern "system" fn Add(a: u64, b: u64) -> u64 {
    (unsafe { core::ptr::read_volatile(&PROCEDURE) })(a, b)
}
#[unsafe(no_mangle)]
pub extern "system" fn Swap(value: u64) -> u64 {
    unsafe {
        let old = (&raw const VALUE).read_volatile();
        (&raw mut VALUE).write_volatile(value);
        old
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
