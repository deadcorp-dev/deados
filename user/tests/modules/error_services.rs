//! Authored process error-mode/filter contracts, with an optional UI-only run.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
#[path = "../../bindings/src/exception.rs"]
#[allow(dead_code)]
mod types;
use types::{Context, ExceptionFilter, ExceptionPointers, ExceptionRecord};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[repr(C)]
struct Process {
    process: usize,
    thread: usize,
    pid: u32,
    tid: u32,
}
#[repr(C, align(8))]
struct Startup([u8; 104]);
#[link(name = "api-ms-win-core-errorhandling-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetUnhandledExceptionFilter(filter: Option<ExceptionFilter>) -> Option<ExceptionFilter>;
    fn UnhandledExceptionFilter(exception: *mut ExceptionPointers) -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
    fn GetErrorMode() -> u32;
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineW() -> *const u16;
    fn GetEnvironmentVariableW(name: *const u16, value: *mut u16, size: u32) -> u32;
    fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    fn CreateProcessW(
        application: *const u16,
        command: *mut u16,
        pa: *const c_void,
        ta: *const c_void,
        inherit: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u16,
        startup: *const Startup,
        process: *mut Process,
    ) -> i32;
    fn WaitForSingleObject(handle: usize, timeout: u32) -> u32;
    fn GetExitCodeProcess(handle: usize, code: *mut u32) -> i32;
    fn CloseHandle(handle: usize) -> i32;
}
static mut CALLS: u32 = 0;
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) };
    }
}
unsafe extern "system" fn first(exception: *mut ExceptionPointers) -> i32 {
    unsafe {
        require((*(*exception).record).code == 0xe0420001, 2000);
        CALLS += 1;
        (*(*exception).context).gpr[0] = 0x1234;
    }
    -1
}
unsafe extern "system" fn second(exception: *mut ExceptionPointers) -> i32 {
    unsafe {
        CALLS += 1;
        (*(*exception).context).gpr[1] = 0x5678;
    }
    1
}
unsafe extern "system" fn third(_: *mut ExceptionPointers) -> i32 {
    unsafe {
        CALLS += 1;
    };
    0
}
fn address(callback: Option<ExceptionFilter>) -> usize {
    callback.map_or(0, |f| f as usize)
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let key = [
            68, 69, 65, 68, 79, 83, 95, 69, 82, 82, 79, 82, 95, 67, 72, 73, 76, 68, 0,
        ];
        let mut mode = [0u16; 2];
        if GetEnvironmentVariableW(key.as_ptr(), mode.as_mut_ptr(), 2) == 1 && mode[0] == 49 {
            require(
                GetErrorMode() == 0x8003 && SetUnhandledExceptionFilter(None).is_none(),
                2001,
            );
            ExitProcess(0);
        }
        let mut context: Context = core::mem::zeroed();
        let mut record: ExceptionRecord = core::mem::zeroed();
        record.code = 0xe0420001;
        let mut exception = ExceptionPointers {
            record: &mut record,
            context: &mut context,
        };
        if cfg!(error_ui) {
            SetErrorMode(0);
            SetUnhandledExceptionFilter(None);
            require(UnhandledExceptionFilter(&mut exception) == 1, 2002);
            ExitProcess(0);
        }
        let original_mode = GetErrorMode();
        require(
            SetErrorMode(0x8003) == original_mode && GetErrorMode() == 0x8003,
            2003,
        );
        require(SetUnhandledExceptionFilter(Some(first)).is_none(), 2004);
        require(
            UnhandledExceptionFilter(&mut exception) == -1
                && context.gpr[0] == 0x1234
                && CALLS == 1,
            2005,
        );
        require(
            address(SetUnhandledExceptionFilter(Some(second))) == first as *const () as usize,
            2006,
        );
        require(
            UnhandledExceptionFilter(&mut exception) == 1 && context.gpr[1] == 0x5678 && CALLS == 2,
            2007,
        );
        require(
            address(SetUnhandledExceptionFilter(Some(third))) == second as *const () as usize,
            2008,
        );
        require(
            UnhandledExceptionFilter(&mut exception) == 1 && CALLS == 3,
            2009,
        ); // continue-search reaches suppressed default handling
        // Child inherits mode, but never inherits the parent's callback address.
        let one = [49, 0];
        require(
            SetEnvironmentVariableW(key.as_ptr(), one.as_ptr()) != 0,
            2010,
        );
        let mut line = [0u16; 512];
        let source = GetCommandLineW();
        let mut count = 0;
        while count < 511 && *source.add(count) != 0 {
            line[count] = *source.add(count);
            count += 1;
        }
        require(count > 0 && count < 511, 2011);
        let mut startup = Startup([0; 104]);
        startup.0[0] = 104;
        let mut process: Process = core::mem::zeroed();
        require(
            CreateProcessW(
                ptr::null(),
                line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                0,
                ptr::null(),
                ptr::null(),
                &startup,
                &mut process,
            ) != 0,
            2012,
        );
        require(WaitForSingleObject(process.process, 10000) == 0, 2013);
        let mut status = 0xffff;
        require(
            GetExitCodeProcess(process.process, &mut status) != 0 && status == 0,
            2014,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            2015,
        );
        require(
            SetEnvironmentVariableW(key.as_ptr(), ptr::null()) != 0,
            2016,
        );
        require(
            address(SetUnhandledExceptionFilter(None)) == third as *const () as usize
                && UnhandledExceptionFilter(&mut exception) == 1
                && CALLS == 3,
            2017,
        );
        require(
            SetErrorMode(original_mode) == 0x8003 && GetErrorMode() == original_mode,
            2018,
        );
        ExitProcess(0);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe { dst.cast::<u8>().add(i).write_volatile(value as u8) };
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe {
            dst.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile())
        };
    }
    dst
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(2019) }
}
