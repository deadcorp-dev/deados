//! Large untouched immutable payload plus initialized writable data and a
//! real relocated function pointer for streamed eager-page regression.
#![no_std]
const SIZE: usize = 512 * 1024;
#[repr(align(4096))]
struct Aligned<const N: usize>([u8; N]);
static DATA: Aligned<SIZE> = Aligned([0x37; SIZE]);
static mut PRIVATE: Aligned<16384> = Aligned([0x51; 16384]);
fn verify() -> bool {
    unsafe {
        let p = DATA.0.as_ptr();
        p.read_volatile() == 0x37
            && p.add(SIZE / 2).read_volatile() == 0x37
            && p.add(SIZE - 1).read_volatile() == 0x37
    }
}
static CHECK: fn() -> bool = verify;
#[unsafe(no_mangle)]
pub extern "system" fn Payload() -> *const u8 {
    DATA.0.as_ptr()
}
#[unsafe(no_mangle)]
pub extern "system" fn Probe() -> u32 {
    unsafe {
        if !core::ptr::read_volatile(&CHECK)() {
            return u32::MAX;
        }
        let p = (&raw mut PRIVATE).cast::<u8>();
        let old = p.read_volatile();
        if p.add(8192).read_volatile() != 0x51
            || p.add(16383).read_volatile() != 0x51
            || !(0x51..=0x52).contains(&old)
        {
            return u32::MAX;
        }
        p.write_volatile(old + 1);
        (u32::from(old - 0x50) << 8) | 0x37
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
