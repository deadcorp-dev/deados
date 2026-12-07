//! Authored unloadable image with a real non-leaf function table entry.
#![no_std]
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn ExitProcess(code: u32) -> !;
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnwindTarget() -> u32 {
    unsafe { GetCurrentProcessId() }.wrapping_add(1)
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1998) }
}
