#![no_std]
#[unsafe(no_mangle)]
pub static QUERY_DATA: [u8; 512] = [0x72; 512];
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
