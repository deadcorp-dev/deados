//! Minimal ordinary PE DLL used by mounted-launch-services on both systems.
#![no_std]

#[unsafe(no_mangle)]
pub extern "system" fn Probe() -> u32 {
    0x137
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
