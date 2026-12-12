//! Repeated module load and release with a non-administrator token.
#![no_std]
#![no_main]

use core::{ffi::c_void, ptr::null_mut};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let names: &[&[u8]] = &[
            b"shell32.dll\0",
            b"advapi32.dll\0",
            b"rpcrt4.dll\0",
            b"shlwapi.dll\0",
            b"user32.dll\0",
            b"gdi32.dll\0",
            b"comdlg32.dll\0",
            b"comctl32.dll\0",
            b"cfgmgr32.dll\0",
            b"iphlpapi.dll\0",
            b"api-ms-win-core-processthreads-l1-1-0.dll\0",
            b"api-ms-win-core-synch-l1-2-0.dll\0",
            b"api-ms-win-core-profile-l1-1-0.dll\0",
            b"api-ms-win-core-sysinfo-l1-1-0.dll\0",
            b"api-ms-win-core-errorhandling-l1-1-0.dll\0",
        ];
        let mut handles = [null_mut(); 15];
        for _ in 0..2 {
            for (i, name) in names.iter().enumerate() {
                handles[i] = LoadLibraryA(name.as_ptr());
                require(!handles[i].is_null(), 20 + i as u32);
            }
            let admin = GetProcAddress(handles[0], c"IsUserAnAdmin".as_ptr().cast());
            require(
                !admin.is_null() && admin == GetProcAddress(handles[0], 680 as *const u8),
                40,
            );
            let is_admin: unsafe extern "system" fn() -> i32 = core::mem::transmute(admin);
            require(is_admin() == 0, 41);
            for handle in handles.iter().rev() {
                require(FreeLibrary(*handle) != 0, 42);
            }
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
