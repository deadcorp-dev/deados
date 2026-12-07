//! Authored dynamic CRT state, math callback, fatal output and lifetime probe.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[unsafe(no_mangle)]
static _fltused: i32 = 0;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> *const c_void;
    fn FreeLibrary(module: usize) -> i32;
    fn GetStdHandle(kind: u32) -> usize;
    fn SetStdHandle(kind: u32, handle: usize) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, value: *mut u16, size: u32) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const c_void,
        creation: u32,
        flags: u32,
        template: usize,
    ) -> usize;
    fn CloseHandle(handle: usize) -> i32;
}
#[link(name = "init_front", kind = "raw-dylib")]
unsafe extern "system" {
    fn Ready() -> u32;
}
#[link(name = "init_sink", kind = "raw-dylib")]
unsafe extern "system" {
    fn Record(id: u32, reason: u32, reserved: usize, module: usize, ready: u32);
}
#[repr(C)]
struct MathException {
    kind: i32,
    name: *const u8,
    arg1: f64,
    arg2: f64,
    result: f64,
}
type MathHandler = unsafe extern "C" fn(*mut MathException) -> i32;
type TermHandler = unsafe extern "C" fn();
type SetTerm = unsafe extern "C" fn(Option<TermHandler>) -> Option<TermHandler>;
type Mode = unsafe extern "C" fn(i32) -> i32;
static mut MATH_CALLS: u32 = 0;
static mut MATH_RETURN: i32 = 1;
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) };
    }
}
unsafe fn symbol<T: Copy>(module: usize, name: &core::ffi::CStr) -> T {
    let address = unsafe { GetProcAddress(module, name.as_ptr().cast()) };
    unsafe { require(!address.is_null(), 2120) };
    unsafe { core::mem::transmute_copy(&address) }
}
unsafe extern "C" fn math(exception: *mut MathException) -> i32 {
    unsafe {
        let e = &mut *exception;
        require(
            e.kind == 1 && e.arg1 == -1.0 && e.arg2 == 0.0 && e.result.is_nan(),
            2121,
        );
        require(core::slice::from_raw_parts(e.name, 5) == b"sqrt\0", 2122);
        MATH_CALLS += 1;
        e.result = 42.5;
        MATH_RETURN
    }
}
unsafe extern "C" fn on_exit() {
    unsafe { Record(73, 4, 0, GetModuleHandleW(ptr::null()), Ready()) };
}
unsafe extern "C" fn returning() {
    unsafe { Record(71, 4, 0, GetModuleHandleW(ptr::null()), Ready()) };
}
unsafe extern "C" fn exiting() {
    unsafe {
        Record(72, 4, 0, GetModuleHandleW(ptr::null()), Ready());
        ExitProcess(77)
    };
}
fn wide(text: &str) -> [u16; 40] {
    let mut out = [0; 40];
    for (p, b) in out.iter_mut().zip(text.bytes()) {
        *p = u16::from(b);
    }
    out
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let old = GetStdHandle((-12i32) as u32);
        let file = if cfg!(any(policy_ui, policy_forced_ui, policy_default_ui)) {
            usize::MAX
        } else {
            let mut path = [0u16; 512];
            let key = wide("DEADOS_POLICY_STDERR");
            let length = GetEnvironmentVariableW(key.as_ptr(), path.as_mut_ptr(), 512);
            require(length > 0 && length < 512, 2123);
            let file = CreateFileW(path.as_ptr(), 0x40000000, 7, ptr::null(), 2, 0x80, 0);
            require(file != usize::MAX, 2124);
            require(
                SetStdHandle((-12i32) as u32, file) != 0 && GetStdHandle((-12i32) as u32) == file,
                2125,
            );
            file
        };
        let crt = wide("msvcrt.dll");
        let module = LoadLibraryExW(crt.as_ptr(), 0, 0);
        require(module != 0, 2126);
        let app: unsafe extern "C" fn(i32) = symbol(module, c"__set_app_type");
        let error: Mode = symbol(module, c"_set_error_mode");
        let sqrt: unsafe extern "C" fn(f64) -> f64 = symbol(module, c"sqrt");
        let matherr: unsafe extern "C" fn(Option<MathHandler>) =
            symbol(module, c"__setusermatherr");
        let errno: unsafe extern "C" fn() -> *mut i32 = symbol(module, c"_errno");
        let set_term: SetTerm = symbol(module, c"?set_terminate@@YAP6AXXZP6AXXZ@Z");
        let term: unsafe extern "C" fn() -> ! = symbol(module, c"?terminate@@YAXXZ");
        let amsg: unsafe extern "C" fn(i32) -> ! = symbol(module, c"_amsg_exit");
        let atexit: unsafe extern "C" fn(Option<TermHandler>) -> i32 = symbol(module, c"atexit");
        let key = wide("DEADOS_POLICY_MODE");
        let mut buffer = [0u16; 2];
        let mode = if cfg!(policy_default_ui) {
            1
        } else if cfg!(policy_ui) {
            6
        } else if cfg!(policy_forced_ui) {
            7
        } else {
            if GetEnvironmentVariableW(key.as_ptr(), buffer.as_mut_ptr(), 2) == 1 {
                buffer[0].saturating_sub(48)
            } else {
                0
            }
        };
        if mode == 0 {
            require(
                error(3) == 0 && error(1) == 0 && error(3) == 1 && error(0) == 1,
                2127,
            );
            errno().write(1234);
            matherr(Some(math));
            require(
                sqrt(-1.0) == 42.5 && errno().read() == 1234 && MATH_CALLS == 1,
                2128,
            );
            MATH_RETURN = 0;
            require(
                sqrt(-1.0) == 42.5 && errno().read() == 33 && MATH_CALLS == 2,
                2129,
            );
            matherr(None);
            require(
                sqrt(-1.0).is_nan()
                    && errno().read() == 33
                    && sqrt(4.0) == 2.0
                    && sqrt(-0.0).to_bits() == (-0.0f64).to_bits(),
                2130,
            );
            let default = set_term(Some(returning));
            require(
                set_term(Some(exiting)).map(|f| f as usize)
                    == Some(returning as *const () as usize),
                2131,
            );
            set_term(default);
            app(2);
            error(2);
            require(FreeLibrary(module) != 0, 2132);
            let module = LoadLibraryExW(crt.as_ptr(), 0, 0);
            require(module != 0, 2133);
            let error: Mode = symbol(module, c"_set_error_mode");
            let sqrt: unsafe extern "C" fn(f64) -> f64 = symbol(module, c"sqrt");
            require(
                error(3) == 0 && sqrt(-1.0).is_nan() && MATH_CALLS == 2,
                2134,
            );
            require(
                FreeLibrary(module) != 0
                    && SetStdHandle((-12i32) as u32, old) != 0
                    && CloseHandle(file) != 0,
                2135,
            );
            ExitProcess(0);
        }
        require(atexit(Some(on_exit)) == 0, 2136);
        match mode {
            1 => {
                app(1);
                error(0);
                amsg(31)
            }
            2 => {
                app(2);
                error(1);
                amsg(8)
            }
            3 => {
                app(1);
                error(1);
                set_term(None);
                term()
            }
            4 => {
                app(1);
                error(1);
                set_term(Some(returning));
                term()
            }
            5 => {
                set_term(Some(exiting));
                term()
            }
            6 => {
                app(2);
                error(0);
                amsg(31)
            }
            7 => {
                app(1);
                error(2);
                amsg(31)
            }
            8 => {
                app(1);
                error(0);
                amsg(8)
            }
            _ => ExitProcess(2137),
        }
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
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, count: usize) -> i32 {
    for i in 0..count {
        let a = unsafe { a.cast::<u8>().add(i).read_volatile() };
        let b = unsafe { b.cast::<u8>().add(i).read_volatile() };
        if a != b {
            return i32::from(a) - i32::from(b);
        }
    }
    0
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(2138) }
}
