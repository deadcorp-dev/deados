//! Authored public heap policy probe; unsafe double-free is isolated in a child.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetProcessHeap() -> usize;
    fn HeapSetInformation(heap: usize, class: u32, data: *const c_void, size: usize) -> i32;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut c_void;
    fn HeapReAlloc(heap: usize, flags: u32, address: *mut c_void, size: usize) -> *mut c_void;
    fn HeapFree(heap: usize, flags: u32, address: *mut c_void) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, value: *mut u16, size: u32) -> u32;
    fn ExitProcess(code: u32) -> !;
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) };
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        require(HeapSetInformation(0, 1, ptr::null(), 0) != 0, 2100);
        let heap = GetProcessHeap();
        require(HeapSetInformation(heap, 1, ptr::null(), 0) != 0, 2101);
        let first = HeapAlloc(heap, 8, 4096);
        let second = HeapAlloc(heap, 0, 4096);
        require(!first.is_null() && !second.is_null(), 2102);
        first.cast::<u64>().write(0x12345678);
        let key = [
            68, 69, 65, 68, 79, 83, 95, 72, 69, 65, 80, 95, 70, 65, 84, 65, 76, 0,
        ];
        let mut mode = [0u16; 2];
        if GetEnvironmentVariableW(key.as_ptr(), mode.as_mut_ptr(), 2) == 1 && mode[0] == 49 {
            require(HeapFree(heap, 0, first) != 0, 2103);
            HeapFree(heap, 0, first); // intentionally invalid input, isolated process
            ExitProcess(2104);
        }
        require(HeapAlloc(heap, 0, usize::MAX).is_null(), 2105); // ordinary OOM is not corruption
        let grown = HeapReAlloc(heap, 8, first, 8192);
        require(
            !grown.is_null() && grown.cast::<u64>().read() == 0x12345678,
            2106,
        );
        require(
            HeapFree(heap, 0, grown) != 0 && HeapFree(heap, 0, second) != 0,
            2107,
        );
        ExitProcess(0);
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(2108) }
}
