//! Initialized writable PE data, deliberately spanning independent pages.
#![no_std]
const SIZE: usize = 768 * 1024;
#[repr(align(4096))]
struct Aligned([u8; SIZE]);
static mut DATA: Aligned = Aligned([0x37; SIZE]);
#[unsafe(no_mangle)]
pub extern "system" fn Payload() -> *mut u8 {
    (&raw mut DATA).cast()
}
#[unsafe(no_mangle)]
pub extern "system" fn Probe() -> u32 {
    unsafe {
        let data = Payload();
        let old = data.read_volatile();
        let middle = data.add(SIZE / 2);
        let last = data.add(SIZE - 1);
        if !matches!(old, 0x37 | 0x38)
            || middle.read_volatile() != old
            || last.read_volatile() != old
        {
            return u32::MAX;
        }
        for p in [data, middle, last] {
            p.write_volatile(old + 1);
        }
        (u32::from(old - 0x36) << 8) | 0x37
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
