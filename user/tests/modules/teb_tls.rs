//! AMD64 Windows SDK TEB.TlsSlots and kernel32 TLS interoperability.
#![no_std]
#![no_main]
use core::ptr;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn TlsAlloc() -> u32;
    fn TlsGetValue(index: u32) -> usize;
    fn TlsSetValue(index: u32, value: usize) -> i32;
    fn TlsFree(index: u32) -> i32;
    fn CreateThread(
        attributes: usize,
        size: usize,
        start: unsafe extern "system" fn(usize) -> u32,
        arg: usize,
        flags: u32,
        id: usize,
    ) -> usize;
    fn GetExitCodeThread(thread: usize, code: *mut u32) -> i32;
    fn WaitForSingleObject(handle: usize, timeout: u32) -> u32;
    fn CloseHandle(handle: usize) -> i32;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn verify(index: u32, tag: usize) {
    let teb: usize;
    unsafe {
        core::arch::asm!("mov {}, gs:[0x30]",out(reg)teb,options(nostack,readonly,preserves_flags));
        let p = (teb + 0x1480 + index as usize * 8) as *mut usize;
        check(TlsGetValue(index) == 0, 10 + tag as u32);
        check(TlsSetValue(index, tag) != 0, 20 + tag as u32);
        check(ptr::read_volatile(p) == tag, 30 + tag as u32);
        ptr::write_volatile(p, tag + 5);
        check(TlsGetValue(index) == tag + 5, 40 + tag as u32);
    }
}
unsafe extern "system" fn worker(index: usize) -> u32 {
    unsafe {
        verify(index as u32, 2);
    }
    0
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let index = TlsAlloc();
        check(index < 64, 1);
        verify(index, 1);
        let thread = CreateThread(0, 0, worker, index as usize, 0, 0);
        check(thread != 0, 2);
        check(WaitForSingleObject(thread, 10000) == 0, 3);
        let mut code = 99;
        check(GetExitCodeThread(thread, &mut code) != 0 && code == 0, 4);
        check(CloseHandle(thread) != 0, 5);
        check(TlsGetValue(index) == 6, 6);
        check(TlsFree(index) != 0, 7);
        let next = TlsAlloc();
        check(next < 64 && TlsGetValue(next) == 0, 8);
        check(TlsFree(next) != 0, 9);
        ExitProcess(0)
    }
}
