//! Two private DLLs built from this source. Only the top DLL's directory
//! contains the dependency. Neither library needs an entry callback.
#![no_std]
#[cfg(dependency)]
#[unsafe(no_mangle)]
pub extern "system" fn PrivateValue() -> u32 {
    41
}
#[cfg(not(dependency))]
#[link(name = "deados_private_dep", kind = "raw-dylib")]
unsafe extern "system" {
    fn PrivateValue() -> u32;
}
#[cfg(not(dependency))]
#[unsafe(no_mangle)]
pub extern "system" fn ReadPrivateValue() -> u32 {
    unsafe { PrivateValue() + 1 }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
