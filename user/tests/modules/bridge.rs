//! Authored DLL fixture whose callable export has a genuine DLL import.
#![no_std]
#[cfg_attr(not(missing_dependency), link(name = "dyn_math", kind = "raw-dylib"))]
#[cfg_attr(missing_dependency, link(name = "dyn_absent", kind = "raw-dylib"))]
unsafe extern "system" {
    #[cfg_attr(unresolved_symbol, link_name = "Absent")]
    fn Add(a: u64, b: u64) -> u64;
}
#[unsafe(no_mangle)]
pub extern "system" fn Triple(value: u64) -> u64 {
    unsafe { Add(value, value) + value }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
