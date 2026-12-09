//! A small disk image with 16 MiB of ordinary writable virtual BSS.
#![no_std]
#[cfg(huge_bss)]
const SIZE: usize = 64 * 1024 * 1024;
#[cfg(not(huge_bss))]
const SIZE: usize = 16 * 1024 * 1024;
#[repr(align(4096))]
struct Aligned([u8; SIZE]);
static mut DATA: Aligned = Aligned([0; SIZE]);
#[unsafe(no_mangle)]
pub extern "system" fn Buffer() -> *mut u8 {
    // Return the raw address without creating a reference to the static.
    unsafe { (&raw mut DATA.0).cast() }
}
#[unsafe(no_mangle)]
pub extern "system" fn Probe() -> u32 {
    unsafe {
        let p = Buffer();
        let a = p.read_volatile();
        let b = p.add(SIZE / 2).read_volatile();
        let c = p.add(SIZE - 1).read_volatile();
        p.write_volatile(0x37);
        p.add(SIZE / 2).write_volatile(0x52);
        p.add(SIZE - 1).write_volatile(0x79);
        u32::from(a) | (u32::from(b) << 8) | (u32::from(c) << 16)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
