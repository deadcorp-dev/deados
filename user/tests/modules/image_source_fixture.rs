//! Independently authored source backing fixture, with distinct file versions.
#![no_std]
#[cfg(fragment_image)]
const SIZE: usize = 768 * 1024;
#[cfg(all(not(fragment_image), small_image))]
const SIZE: usize = 256 * 1024;
#[cfg(not(any(fragment_image, small_image)))]
const SIZE: usize = 3 * 1024 * 1024;
#[cfg(alternate)]
const VALUE: u8 = 0x62;
#[cfg(not(alternate))]
const VALUE: u8 = 0x37;
#[repr(align(4096))]
struct Aligned([u8; SIZE]);
static DATA: Aligned = Aligned([VALUE; SIZE]);
static mut STATE: u32 = 0;
#[unsafe(no_mangle)]
pub extern "system" fn Probe() -> u32 {
    unsafe {
        let data = DATA.0.as_ptr();
        if data.read_volatile() != VALUE
            || data.add(SIZE / 2).read_volatile() != VALUE
            || data.add(SIZE - 1).read_volatile() != VALUE
        {
            return u32::MAX;
        }
        let old = (&raw const STATE).read_volatile();
        (&raw mut STATE).write_volatile(old + 1);
        ((old + 1) << 8) | u32::from(VALUE)
    }
}
#[cfg(fragment_image)]
#[unsafe(no_mangle)]
pub extern "system" fn Payload() -> *const u8 {
    DATA.0.as_ptr()
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
