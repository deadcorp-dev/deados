//! Module lifetime, pointer and frame capture, message formatting and link errors.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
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
unsafe extern "system" fn worker(module: *mut c_void) -> u32 {
    unsafe { FreeLibraryAndExitThread(module, 73) }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut h = null_mut();
        require(
            GetModuleHandleExW(2, null(), &mut h) != 0 && h == GetModuleHandleW(null()),
            1,
        );
        require(
            GetModuleHandleExW(6, worker as *const u16, &mut h) != 0
                && h == GetModuleHandleW(null()),
            2,
        );
        require(
            GetModuleHandleExW(3, null(), &mut h) == 0 && GetLastError() == 87,
            3,
        );
        let name = wide(b"shlwapi.dll\0");
        let dll = LoadLibraryA(c"shlwapi.dll".as_ptr().cast());
        require(
            !dll.is_null() && GetModuleHandleExW(0, name.as_ptr(), &mut h) != 0 && h == dll,
            4,
        );
        require(
            FreeLibrary(dll) != 0 && GetModuleHandleW(name.as_ptr()) == h,
            5,
        );
        let thread = CreateThread(null(), 0, Some(worker), h, 0, null_mut());
        let mut code = 0;
        require(
            !thread.is_null()
                && WaitForSingleObject(thread, 5000) == 0
                && GetExitCodeThread(thread, &mut code) != 0
                && code == 73
                && CloseHandle(thread) != 0,
            6,
        );
        let dll = LoadLibraryA(c"shlwapi.dll".as_ptr().cast());
        require(
            !dll.is_null()
                && GetModuleHandleExW(1, name.as_ptr(), &mut h) != 0
                && h == dll
                && FreeLibrary(dll) != 0
                && FreeLibrary(h) != 0
                && GetModuleHandleW(name.as_ptr()) == h,
            7,
        );
        for p in [null_mut(), thread, usize::MAX as *mut c_void] {
            let e = EncodePointer(p);
            require(e != p && EncodePointer(p) == e && DecodePointer(e) == p, 8);
        }
        let mut frames = [null_mut(); 4];
        let mut hash = 0;
        let count = RtlCaptureStackBackTrace(0, 1, frames.as_mut_ptr(), &mut hash);
        require(
            count == 1 && !frames[0].is_null() && frames[1].is_null() && hash == frames[0] as u32,
            9,
        );
        require(
            GetModuleHandleExW(6, frames[0].cast(), &mut h) != 0 && h == GetModuleHandleW(null()),
            10,
        );
        let mut out = [0u8; 96];
        let msg = c"Access is denied.\r\n";
        let n = FormatMessageA(0x1200, null(), 5, 0x409, out.as_mut_ptr(), 96, null());
        require(
            n as usize == msg.to_bytes().len() && out.starts_with(msg.to_bytes_with_nul()),
            11,
        );
        require(
            FormatMessageA(0x1200, null(), 5, 0x409, out.as_mut_ptr(), 2, null()) == 0
                && GetLastError() == 122,
            12,
        );
        let mut result: *mut u16 = null_mut();
        let src = wide(b"Test %1!s!%%%n%0end\0");
        let param = wide(b"text\0");
        let a = [param.as_ptr().cast::<u8>()];
        let n = FormatMessageW(
            0x2500,
            src.as_ptr().cast(),
            0,
            0,
            (&raw mut result).cast(),
            0,
            a.as_ptr(),
        );
        require(
            n == 12
                && !result.is_null()
                && core::slice::from_raw_parts(result, 13) == wide(b"Test text%\r\n\0"),
            13,
        );
        require(LocalFree(result.cast()).is_null(), 14);
        let missing = wide(b"no-such-source-file.bin\0");
        let dest = wide(b"trace-link.tmp\0");
        require(
            CreateHardLinkW(dest.as_ptr(), missing.as_ptr(), null_mut()) == 0
                && GetLastError() == 2,
            15,
        );
        require(
            CreateSymbolicLinkW(dest.as_ptr(), missing.as_ptr(), 0) == 0 && GetLastError() == 1314,
            16,
        );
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
