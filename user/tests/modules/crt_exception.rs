//! Authored legacy CRT filter inputs and callback/lifetime observations.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
#[path = "../../bindings/src/exception.rs"]
#[allow(dead_code)]
mod types;
use types::{Context, ExceptionPointers, ExceptionRecord};
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn FreeLibrary(module: usize) -> i32;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
    fn GetEnvironmentVariableW(name: *const u16, value: *mut u16, size: u32) -> u32;
}
type Signal = unsafe extern "C" fn(i32, usize) -> usize;
type Filter = unsafe extern "C" fn(u32, *mut ExceptionPointers) -> i32;
type Fpe = unsafe extern "C" fn() -> *mut i32;
type Pointers = unsafe extern "C" fn() -> *mut *mut ExceptionPointers;
static mut SIGNAL: Option<Signal> = None;
static mut FILTER: Option<Filter> = None;
static mut FP: *mut i32 = ptr::null_mut();
static mut PX: *mut *mut ExceptionPointers = ptr::null_mut();
static mut EXPECT: *mut ExceptionPointers = ptr::null_mut();
static mut SIG: i32 = 0;
static mut SUB: i32 = 0;
static mut CALLS: u32 = 0;
static mut PREVIOUS: usize = 0;
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn symbol(module: usize, name: &[u8]) -> usize {
    let result = unsafe { GetProcAddress(module, name.as_ptr()) };
    unsafe { require(result != 0, 2200) };
    result
}
unsafe extern "C" fn callback(sig: i32, sub: i32) {
    unsafe {
        require(sig == SIG && *PX == EXPECT, 2201);
        if sig == 8 {
            require(sub == SUB && *FP == SUB, 2202);
        }
        PREVIOUS = SIGNAL.unwrap_unchecked()(sig, 0);
        CALLS += 1;
        (*(*EXPECT).context).gpr[0] = 0x12345678;
        // Nonfloating callbacks leave fpecode changes visible. Floating callbacks
        // temporarily replace it and restore the caller's prior value.
        *FP = 0x5678;
    }
}
unsafe extern "C" fn aborting(sig: i32) {
    unsafe {
        require(sig == 22 && SIGNAL.unwrap_unchecked()(22, 0) == 0, 2203);
        ExitProcess(77)
    }
}
unsafe extern "C" fn nested(_: i32) {
    unsafe {
        let outer = *PX;
        let mut context: Context = core::mem::zeroed();
        let mut record: ExceptionRecord = core::mem::zeroed();
        record.code = 0xc0000005;
        let mut ep = ExceptionPointers {
            record: &mut record,
            context: &mut context,
        };
        EXPECT = &mut ep;
        SIG = 11;
        SIGNAL.unwrap_unchecked()(11, callback as *const () as usize);
        require(
            FILTER.unwrap_unchecked()(record.code, &mut ep) == -1 && *PX == outer,
            2204,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let name = [109, 115, 118, 99, 114, 116, 46, 100, 108, 108, 0];
        let module = LoadLibraryExW(name.as_ptr(), 0, 0);
        require(module != 0, 2205);
        let signal: Signal = core::mem::transmute(symbol(module, b"signal\0"));
        SIGNAL = Some(signal);
        let filter: Filter = core::mem::transmute(symbol(module, b"_XcptFilter\0"));
        FILTER = Some(filter);
        let fp: Fpe = core::mem::transmute(symbol(module, b"__fpecode\0"));
        FP = fp();
        let px: Pointers = core::mem::transmute(symbol(module, b"__pxcptinfoptrs\0"));
        PX = px();
        let err: unsafe extern "C" fn() -> *mut i32 =
            core::mem::transmute(symbol(module, b"_errno\0"));
        let key = [
            68, 69, 65, 68, 79, 83, 95, 67, 82, 84, 95, 69, 88, 67, 69, 80, 84, 73, 79, 78, 95, 77,
            79, 68, 69, 0,
        ];
        let mut mode = [0u16; 4];
        GetEnvironmentVariableW(key.as_ptr(), mode.as_mut_ptr(), 4);
        if mode[0] == 49 {
            let sink: unsafe extern "C" fn(i32) -> i32 =
                core::mem::transmute(symbol(module, b"_set_error_mode\0"));
            sink(1);
            require(signal(6, aborting as *const () as usize) == 0, 2206);
            let abort: unsafe extern "C" fn() -> ! =
                core::mem::transmute(symbol(module, b"abort\0"));
            abort();
        }
        let mut context: Context = core::mem::zeroed();
        let mut record: ExceptionRecord = core::mem::zeroed();
        let mut ep = ExceptionPointers {
            record: &mut record,
            context: &mut context,
        };
        let sentinel = 0x4568usize as *mut ExceptionPointers;
        require(filter(0xe0420001, &mut ep) == 0, 2207);
        let cases = [
            (0xc0000005, 11, 0),
            (0xc000001d, 4, 0),
            (0xc0000096, 4, 0),
            (0xc000008d, 8, 0x82),
            (0xc000008e, 8, 0x83),
            (0xc000008f, 8, 0x86),
            (0xc0000090, 8, 0x81),
            (0xc0000091, 8, 0x84),
            (0xc0000092, 8, 0x8a),
            (0xc0000093, 8, 0x85),
        ];
        for (code, sig, sub) in cases {
            (&raw mut record.code).write_volatile(code);
            SIG = sig;
            SUB = sub;
            EXPECT = &mut ep;
            *PX = sentinel;
            *FP = 0x1234;
            signal(sig, 0);
            require(filter(code, &mut ep) == 0 && *PX == sentinel, 2208);
            require(signal(sig, 1) == 0, 2209);
            let calls = CALLS;
            require(
                filter(code, &mut ep) == -1 && CALLS == calls && signal(sig, 0) == 1,
                2210,
            );
            signal(sig, callback as *const () as usize);
            context.gpr[0] = 0;
            require(
                filter(code, &mut ep) == -1 && CALLS == calls + 1 && context.gpr[0] == 0x12345678,
                2211,
            );
            // Illegal and privileged instructions keep separate actions; signal()
            // returns the previous action of the first mapping while replacing both.
            require(
                PREVIOUS
                    == if code == 0xc0000096 {
                        callback as *const () as usize
                    } else {
                        0
                    },
                2212,
            );
            require(
                *PX == sentinel && *FP == if sig == 8 { 0x1234 } else { 0x5678 },
                2213,
            );
        }
        for code in [0xc0000094, 0xc0000095, 0xe0420001] {
            signal(8, callback as *const () as usize);
            let calls = CALLS;
            require(
                filter(code, &mut ep) == 0
                    && calls == CALLS
                    && signal(8, 0) == callback as *const () as usize,
                2214,
            );
        }
        // Nested filter calls restore the enclosing public exception pointer.
        signal(4, nested as *const () as usize);
        *PX = sentinel;
        require(filter(0xc000001d, &mut ep) == -1 && *PX == sentinel, 2215);
        *err() = 123;
        require(signal(0, 0) == usize::MAX && *err() == 123, 2216);
        require(signal(6, 1) == 0 && signal(22, 0) == 1, 2217);
        signal(11, 1);
        *PX = ptr::null_mut();
        require(FreeLibrary(module) != 0, 2218);
        let module = LoadLibraryExW(name.as_ptr(), 0, 0);
        require(module != 0, 2219);
        let signal: Signal = core::mem::transmute(symbol(module, b"signal\0"));
        require(signal(11, 0) == 0, 2220);
        require(FreeLibrary(module) != 0, 2221);
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe { dst.cast::<u8>().add(i).write_volatile(value as u8) }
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
        }
    }
    dst
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(2222) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, count: usize) -> i32 {
    for i in 0..count {
        let x = unsafe { a.cast::<u8>().add(i).read_volatile() };
        let y = unsafe { b.cast::<u8>().add(i).read_volatile() };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}
