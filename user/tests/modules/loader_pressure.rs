//! Small PE source with a sizeable, eagerly initialized image BSS.
#![no_std]
#[cfg(loader_resource)]
const SIZE: usize = 960 * 1024;
#[cfg(not(loader_resource))]
const SIZE: usize = 1536 * 1024;
static mut PAYLOAD: [u8; SIZE] = [0; SIZE];

#[unsafe(no_mangle)]
pub extern "system" fn Probe() -> u32 {
    unsafe {
        let first = (&raw mut PAYLOAD).cast::<u8>();
        let last = first.add(SIZE - 1);
        let value = u32::from(first.read_volatile()) | (u32::from(last.read_volatile()) << 8);
        first.write_volatile(0x37);
        last.write_volatile(0x62);
        value
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn initialize(_: usize, reason: u32, _: usize) -> i32 {
    if cfg!(loader_fail) && reason == 1 { 0 } else { 1 }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop { core::hint::spin_loop() }
}
