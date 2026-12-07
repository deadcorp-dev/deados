//! Authored PE stack-growth probe; runs unchanged on native Windows and DeadOS.
#![no_std]
#![no_main]
use core::{
    arch::{asm, global_asm},
    ffi::c_void,
    ptr,
};
global_asm!(include_str!("../../win32/src/stack.S"));
global_asm!(include_str!("stack_probe.S"));
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetEnvironmentVariableW(name: *const u16, output: *mut u16, capacity: u32) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn WriteFile(
        file: *mut c_void,
        data: *const c_void,
        bytes: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn FlushFileBuffers(file: *mut c_void) -> i32;
    fn CloseHandle(file: *mut c_void) -> i32;
}
unsafe extern "system" {
    fn exercise_stack() -> u32;
}
unsafe fn bounds() -> [u64; 2] {
    let top: u64;
    let limit: u64;
    unsafe {
        asm!("mov {}, gs:[8]", "mov {}, gs:[16]", out(reg) top, out(reg) limit,
        options(nostack, readonly, preserves_flags));
    }
    [top, limit]
}
#[inline(never)]
unsafe fn trace(values: &[u64; 4]) -> bool {
    let key: [u16; 19] = [
        68, 69, 65, 68, 79, 83, 95, 83, 84, 65, 67, 75, 95, 84, 82, 65, 67, 69, 0,
    ];
    let mut path = [0u16; 260];
    unsafe {
        let length = GetEnvironmentVariableW(key.as_ptr(), path.as_mut_ptr(), path.len() as u32);
        if length == 0 || length >= path.len() as u32 {
            return false;
        }
        let file = CreateFileW(
            path.as_ptr(),
            0x40000000,
            7,
            ptr::null(),
            2,
            0x80,
            ptr::null_mut(),
        );
        if file as usize == usize::MAX {
            return false;
        }
        let mut written = 0;
        let ok = WriteFile(
            file,
            values.as_ptr().cast(),
            32,
            &mut written,
            ptr::null_mut(),
        ) != 0
            && written == 32
            && FlushFileBuffers(file) != 0;
        CloseHandle(file) != 0 && ok
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let before = bounds();
        let status = exercise_stack();
        let after = bounds();
        if status != 0 {
            ExitProcess(status);
        }
        if before[0] != after[0] || before[1] <= after[1] {
            ExitProcess(1501);
        }
        if !trace(&[before[0], before[1], after[1], 65536]) {
            ExitProcess(1502);
        }
        ExitProcess(0);
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1503) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(destination: *mut c_void, byte: i32, bytes: usize) -> *mut c_void {
    for i in 0..bytes {
        unsafe {
            destination.cast::<u8>().add(i).write_volatile(byte as u8);
        }
    }
    destination
}
