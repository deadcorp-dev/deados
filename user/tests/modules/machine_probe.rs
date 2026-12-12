//! Compile the same freestanding executable for i686, x86_64 and aarch64.
#![no_std]
#![no_main]

#[cfg(large_image)]
static DATA: [u8; 1536 * 1024] = [0x7b; 1536 * 1024];

#[unsafe(no_mangle)]
pub extern "C" fn start() -> u32 {
    #[cfg(large_image)]
    {
        // Real distant source pages, not just padding appended to a PE.
        for index in [0, DATA.len() / 2, DATA.len() - 1] {
            if unsafe { DATA.as_ptr().add(index).read_volatile() } != 0x7b {
                return 1;
            }
        }
    }
    42
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
