//! Current-drive paths and inheritable file handles with a default security descriptor.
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

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut profile = [0u16; 260];
        let length =
            GetEnvironmentVariableW(wide(b"LOCALAPPDATA\0").as_ptr(), profile.as_mut_ptr(), 260);
        require(
            (3..240).contains(&length) && SetCurrentDirectoryW(profile.as_ptr()) != 0,
            10,
        );
        let mut path = [0u16; 260];
        let drive = [profile[0], 58, 0];
        let mut failures = 0;
        if GetFullPathNameW(drive.as_ptr(), 260, path.as_mut_ptr(), null_mut()) != length
            || lstrcmpiW(path.as_ptr(), profile.as_ptr()) != 0
            || GetFileAttributesW(drive.as_ptr()) == u32::MAX
        {
            failures |= 1;
        }
        let mut unique = [0; 260];
        require(
            GetTempFileNameW(
                profile.as_ptr(),
                wide(b"dos\0").as_ptr(),
                0,
                unique.as_mut_ptr(),
            ) != 0,
            11,
        );
        for inherit in [1, 0] {
            let security = SecurityAttributes {
                length: size_of::<SecurityAttributes>() as u32,
                descriptor: null_mut(),
                inherit,
            };
            let h = CreateFileW(
                unique.as_ptr(),
                0x40000000,
                3,
                (&raw const security).cast(),
                4,
                128,
                null_mut(),
            );
            if h == usize::MAX as Handle {
                failures |= 2;
                continue;
            }
            let mut flags = 0;
            if GetLastError() != 183
                || GetHandleInformation(h, &mut flags) == 0
                || flags & 1 != inherit as u32
            {
                failures |= 4;
            }
            require(CloseHandle(h) != 0, 12);
        }
        require(DeleteFileW(unique.as_ptr()) != 0, 13);
        ExitProcess(failures)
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
