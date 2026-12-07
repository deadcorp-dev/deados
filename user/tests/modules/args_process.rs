//! Authored public-ABI probe. Trace only command/argv and one controlled variable.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr, slice};
static mut TRACE: [u8; 524288] = [0; 524288];
static mut TRACE_USED: usize = 0;
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[repr(C)]
struct Startup {
    new_mode: i32,
}
#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    fn __wgetmainargs(
        argc: *mut i32,
        argv: *mut *mut *mut u16,
        env: *mut *mut *mut u16,
        wildcard: i32,
        startup: *const Startup,
    ) -> i32;
    #[link_name = "?_query_new_mode@@YAHXZ"]
    fn _query_new_mode() -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineW() -> *const u16;
    fn GetEnvironmentVariableW(name: *const u16, output: *mut u16, count: u32) -> u32;
    fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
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
fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut result = [0; N];
    for (out, byte) in result.iter_mut().zip(text.bytes()) {
        *out = byte as u16;
    }
    result
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn units<'a>(s: *const u16) -> &'a [u16] {
    unsafe {
        require(!s.is_null(), 1600);
        let mut n = 0;
        while *s.add(n) != 0 {
            n += 1;
            require(n <= 32766, 1601);
        }
        slice::from_raw_parts(s, n)
    }
}
unsafe fn write(_file: *mut c_void, data: &[u8]) {
    unsafe {
        require(data.len() <= 524288 - TRACE_USED, 1602);
        for &byte in data {
            (&raw mut TRACE).cast::<u8>().add(TRACE_USED).write(byte);
            TRACE_USED += 1;
        }
    }
}
unsafe fn row(file: *mut c_void, text: &[u16]) {
    unsafe {
        write(file, &(text.len() as u32).to_le_bytes());
        write(
            file,
            slice::from_raw_parts(text.as_ptr().cast(), text.len() * 2),
        );
    }
}
unsafe fn setting(name: &str) -> i32 {
    let key = wide::<32>(name);
    let mut value = [0u16; 2];
    unsafe {
        i32::from(
            GetEnvironmentVariableW(key.as_ptr(), value.as_mut_ptr(), 2) == 1 && value[0] == 49,
        )
    }
}
unsafe fn sample<'a>(mut env: *mut *mut u16) -> &'a [u16] {
    let key = wide::<15>("DEADOS_SAMPLE=");
    unsafe {
        while !(*env).is_null() {
            let text = units(*env);
            if text.starts_with(&key[..14]) {
                return &text[14..];
            }
            env = env.add(1);
        }
    }
    &[]
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let wildcard = setting("DEADOS_ARGS_WILDCARD");
        let info = Startup {
            new_mode: setting("DEADOS_ARGS_NEWMODE"),
        };
        let sample_key = wide::<14>("DEADOS_SAMPLE");
        if setting("DEADOS_ARGS_MUTATE_FIRST") != 0 {
            let value = wide::<13>("before-first");
            require(
                SetEnvironmentVariableW(sample_key.as_ptr(), value.as_ptr()) != 0,
                1603,
            );
        }
        let mut argc = 0;
        let mut argv = ptr::null_mut();
        let mut env = ptr::null_mut();
        require(
            __wgetmainargs(&mut argc, &mut argv, &mut env, wildcard, &info) == 0
                && argc >= 1
                && argc < 16384
                && !argv.is_null()
                && !env.is_null(),
            1604,
        );
        let mut envc = 0;
        while !(*env.add(envc)).is_null() {
            envc += 1;
            require(envc < 4096, 1605);
        }
        let key = wide::<18>("DEADOS_ARGS_TRACE");
        let mut path = [0u16; 260];
        let length = GetEnvironmentVariableW(key.as_ptr(), path.as_mut_ptr(), 260);
        require(length != 0 && length < 260, 1608);
        let file = CreateFileW(
            path.as_ptr(),
            0x40000000,
            7,
            ptr::null(),
            2,
            0x80,
            ptr::null_mut(),
        );
        require(file as usize != usize::MAX, 1609);
        let command = units(GetCommandLineW());
        let header = [
            0x32524741u32,
            argc as u32,
            envc as u32,
            _query_new_mode() as u32,
            wildcard as u32,
            command.len() as u32,
            0,
            0,
        ];
        write(file, slice::from_raw_parts(header.as_ptr().cast(), 32));
        row(file, command);
        for i in 0..argc as usize {
            row(file, units(*argv.add(i)));
        }
        require((*argv.add(argc as usize)).is_null(), 1610);
        row(file, sample(env));
        // Consume the first returned arrays before calling again. Their lifetime
        // is not assumed to survive another CRT initialization call.
        let changed = wide::<12>("after-first");
        require(
            SetEnvironmentVariableW(sample_key.as_ptr(), changed.as_ptr()) != 0,
            1606,
        );
        let mut argc2 = 0;
        let mut argv2 = ptr::null_mut();
        let mut env2 = ptr::null_mut();
        require(
            __wgetmainargs(&mut argc2, &mut argv2, &mut env2, wildcard, &info) == 0,
            1607,
        );
        let repeated = u32::from(argv == argv2)
            | (u32::from(env == env2) << 1)
            | (u32::from(argc == argc2) << 2);
        let footer = [argc2 as u32, repeated, _query_new_mode() as u32];
        write(file, slice::from_raw_parts(footer.as_ptr().cast(), 12));
        row(file, sample(env2));
        for i in 0..argc2 as usize {
            row(file, units(*argv2.add(i)));
        }
        require((*argv2.add(argc2 as usize)).is_null(), 1610);
        let mut written = 0;
        require(
            WriteFile(
                file,
                (&raw const TRACE).cast(),
                TRACE_USED as u32,
                &mut written,
                ptr::null_mut(),
            ) != 0
                && written as usize == TRACE_USED
                && FlushFileBuffers(file) != 0
                && CloseHandle(file) != 0,
            1611,
        );
        ExitProcess(0);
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
    unsafe { ExitProcess(1612) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe {
            dst.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile());
        }
    }
    dst
}
