//! Retain a startup dependency during TLS attach and release it after entry.
#![no_std]
#![no_main]

use core::{ffi::c_void, ptr::null_mut};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}

type Callback = unsafe extern "system" fn(Handle, u32, Handle);
#[repr(C)]
pub struct Directory {
    start: *const u8,
    end: *const u8,
    index: *mut u32,
    callbacks: *const Option<Callback>,
    zero: u32,
    flags: u32,
}
const _: () = assert!(size_of::<Directory>() == 4 * size_of::<usize>() + 8);
static mut INDEX: u32 = 0;
static INITIAL: u8 = 1;
static CALLBACKS: [Option<Callback>; 2] = [Some(attach), None];
#[unsafe(no_mangle)]
pub static mut _tls_used: Directory = Directory {
    start: &INITIAL,
    end: (&INITIAL as *const u8).wrapping_add(1),
    index: &raw mut INDEX,
    callbacks: CALLBACKS.as_ptr(),
    zero: 0,
    flags: 0,
};
static mut COUNT: u32 = 0;
static mut SAVED: Handle = null_mut();
unsafe extern "system" fn attach(_: Handle, reason: u32, _: Handle) {
    if reason == 1 {
        unsafe {
            COUNT += 1;
            SAVED = LoadLibraryExW(wide(b"kernel32\0").as_ptr(), null_mut(), 0x800);
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        require(COUNT == 1, 1);
        require(!SAVED.is_null(), 2);
        let kernel = wide(b"kernel32.dll\0");
        require(SAVED == GetModuleHandleW(kernel.as_ptr()), 3);
        require(
            !GetProcAddress(SAVED, c"GetCurrentThreadId".as_ptr().cast()).is_null(),
            4,
        );
        require(FreeLibrary(SAVED) != 0, 5);
        require(SAVED == GetModuleHandleW(kernel.as_ptr()), 6);
        for dll in [
            c"api-ms-win-core-fibers-l1-1-2.dll",
            c"api-ms-win-core-datetime-l1-1-1.dll",
            c"api-ms-win-core-localization-l1-2-1.dll",
            c"api-ms-win-core-localization-obsolete-l1-2-0.dll",
        ] {
            let m = LoadLibraryA(dll.as_ptr().cast());
            require(!m.is_null(), 7);
            require(FreeLibrary(m) != 0, 8);
        }
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
