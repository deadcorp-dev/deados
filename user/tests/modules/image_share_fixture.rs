//! Real read-only data, a relocated function pointer, and private writable data.
#![no_std]
#[cfg(image_conflict)]
const SIZE: usize = 4096;
#[cfg(not(image_conflict))]
const SIZE: usize = 512 * 1024;
const fn byte(at: usize) -> u8 { ((at / 4096 * 31 + at % 251 + 113) % 251) as u8 }
const fn payload() -> [u8; SIZE] {
    let mut data = [0; SIZE];
    let mut at = 0;
    while at < SIZE {
        data[at] = byte(at);
        at += 1;
    }
    data
}
#[repr(align(4096))]
struct Aligned([u8; SIZE]);
static DATA: Aligned = Aligned(payload());
#[unsafe(no_mangle)]
pub extern "system" fn Payload() -> *const u8 { DATA.0.as_ptr() }
static mut STATE: u32 = 0;
fn check() -> bool {
    unsafe {
        let p = (&raw const DATA).cast::<u8>();
        p.read_volatile() == byte(0) && p.add(SIZE - 1).read_volatile() == byte(SIZE - 1)
    }
}
static PROCEDURE: fn() -> bool = check;
#[unsafe(no_mangle)]
pub extern "system" fn Probe() -> u32 {
    if !(unsafe { core::ptr::read_volatile(&PROCEDURE) })() {
        return u32::MAX;
    }
    unsafe {
        let old = (&raw const STATE).read_volatile();
        (&raw mut STATE).write_volatile(old + 1);
        old + 1
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop { core::hint::spin_loop() }
}
