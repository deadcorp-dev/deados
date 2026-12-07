//! The file trace proves callback ordering before main and through process exit.
#![no_std]
#![no_main]
#[cfg_attr(init_fail, link(name = "init_fail", kind = "raw-dylib"))]
#[cfg_attr(not(init_fail), link(name = "init_front", kind = "raw-dylib"))]
unsafe extern "system" {
    fn Ready() -> u32;
}
#[link(name = "init_sink", kind = "raw-dylib")]
unsafe extern "system" {
    fn Record(id: u32, reason: u32, reserved: usize, module: usize, ready: u32);
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn ExitProcess(status: u32) -> !;
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> u32 {
    unsafe {
        let ready = Ready();
        Record(30, 4, 0, GetModuleHandleW(core::ptr::null()), ready);
        ExitProcess(if ready == 1 { 37 } else { 89 })
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
