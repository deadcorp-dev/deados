//! Authored process/startup/sleep contract probe using API-set imports.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[repr(C)]
struct Startup {
    size: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    x_count: u32,
    y_count: u32,
    fill: u32,
    flags: u32,
    show: u16,
    reserved_bytes: u16,
    reserved_data: *mut u8,
    input: usize,
    output: usize,
    error: usize,
}
#[link(name = "api-ms-win-core-processthreads-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentProcess() -> usize;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetStartupInfoW(output: *mut Startup);
    fn TerminateProcess(process: usize, code: u32) -> i32;
}
#[link(name = "api-ms-win-core-synch-l1-2-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn Sleep(milliseconds: u32);
}
#[link(name = "init_front", kind = "raw-dylib")]
unsafe extern "system" {
    fn Ready() -> u32;
}
#[link(name = "init_sink", kind = "raw-dylib")]
unsafe extern "system" {
    fn Record(id: u32, reason: u32, reserved: usize, module: usize, ready: u32);
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetTickCount64() -> u64;
    fn GetExitCodeProcess(process: usize, code: *mut u32) -> i32;
    fn WaitForSingleObject(handle: usize, milliseconds: u32) -> u32;
    fn GetEnvironmentVariableW(name: *const u16, output: *mut u16, count: u32) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: usize,
    ) -> usize;
    fn WriteFile(
        file: usize,
        data: *const c_void,
        bytes: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn FlushFileBuffers(file: usize) -> i32;
    fn CloseHandle(file: usize) -> i32;
}
fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0; N];
    for (p, b) in out.iter_mut().zip(text.bytes()) {
        *p = b as u16;
    }
    out
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        require(GetCurrentProcess() == usize::MAX, 1720);
        let pid = GetCurrentProcessId();
        let tid = GetCurrentThreadId();
        require(pid != 0 && tid != 0, 1721);
        let mut status = 0;
        require(
            GetExitCodeProcess(GetCurrentProcess(), &mut status) != 0 && status == 259,
            1722,
        );
        require(WaitForSingleObject(GetCurrentProcess(), 0) == 258, 1723);
        let mut info: Startup = core::mem::zeroed();
        GetStartupInfoW(&mut info);
        require(info.size == 104 && info.flags == 0, 1724);
        let start = GetTickCount64();
        Sleep(25);
        let elapsed = GetTickCount64() - start;
        require(elapsed >= 10 && elapsed < 10000, 1725);
        Sleep(0);
        Record(30, 4, 0, GetModuleHandleW(ptr::null()), Ready());
        let key = wide::<32>("DEADOS_PROCESS_READY");
        let mut path = [0u16; 260];
        let length = GetEnvironmentVariableW(key.as_ptr(), path.as_mut_ptr(), 260);
        require(length > 0 && length < 260, 1726);
        let file = CreateFileW(path.as_ptr(), 0x40000000, 7, ptr::null(), 2, 0x80, 0);
        require(file != usize::MAX, 1727);
        let values = [0x50524f43u64, u64::from(pid), u64::from(tid), elapsed];
        let mut written = 0;
        require(
            WriteFile(
                file,
                values.as_ptr().cast(),
                32,
                &mut written,
                ptr::null_mut(),
            ) != 0
                && written == 32
                && FlushFileBuffers(file) != 0
                && CloseHandle(file) != 0,
            1728,
        );
        let mode_key = wide::<32>("DEADOS_PROCESS_SELF");
        let mut mode = [0u16; 2];
        if GetEnvironmentVariableW(mode_key.as_ptr(), mode.as_mut_ptr(), 2) == 1 && mode[0] == 49 {
            TerminateProcess(GetCurrentProcess(), 0x4321);
            ExitProcess(1729);
        }
        Sleep(u32::MAX);
        ExitProcess(1730);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe {
            dst.cast::<u8>().add(i).write_volatile(value as u8);
        }
    }
    dst
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1731) }
}
