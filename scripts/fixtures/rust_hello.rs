//! Compile to a COFF object with rustc and link against kernel32.lib.
#![no_std]
#![no_main]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, bytes: *const u8, size: u32, written: *mut u32, ov: usize) -> i32;
    fn ExitProcess(code: u32) -> !;
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let line = b"Hello from Rust\r\n";
    let mut written = 0;
    unsafe {
        let handle = GetStdHandle(-11i32 as u32);
        let ok = WriteFile(handle, line.as_ptr(), line.len() as u32, &mut written, 0);
        ExitProcess(u32::from(ok == 0 || written != line.len() as u32))
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(101) }
}
