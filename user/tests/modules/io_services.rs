//! Anonymous pipe buffering, duplicate endpoints, byte-range locks and independent opens.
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

unsafe extern "system" fn send(p: *mut c_void) -> u32 {
    unsafe {
        Sleep(30);
        let mut n = 0;
        let ok = WriteFile(p, b"data".as_ptr().cast(), 4, &mut n, null_mut());
        u32::from(ok == 0 || n != 4)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut r = null_mut();
        let mut w = null_mut();
        require(
            CreatePipe(&mut r, &mut w, null(), 0) != 0
                && GetFileType(r) == 3
                && GetFileType(w) == 3,
            1,
        );
        let mut n = 123;
        let mut total = 99;
        let mut left = 99;
        let mut data = [0u8; 8];
        require(
            PeekNamedPipe(r, null_mut(), 0, null_mut(), &mut total, null_mut()) != 0 && total == 0,
            2,
        );
        require(
            WriteFile(w, b"hello".as_ptr().cast(), 5, &mut n, null_mut()) != 0 && n == 5,
            3,
        );
        require(
            PeekNamedPipe(
                r,
                data.as_mut_ptr().cast(),
                2,
                &mut n,
                &mut total,
                &mut left,
            ) != 0
                && n == 2
                && total == 5
                && &data[..2] == b"he",
            4,
        );
        require(
            ReadFile(r, data.as_mut_ptr().cast(), 8, &mut n, null_mut()) != 0
                && n == 5
                && &data[..5] == b"hello",
            5,
        );
        let current = GetCurrentProcess();
        let mut writer = null_mut();
        require(
            DuplicateHandle(current, w, current, &mut writer, 0, 0, 2) != 0 && CloseHandle(w) != 0,
            6,
        );
        let thread = CreateThread(null(), 0, Some(send), writer, 0, null_mut());
        require(
            !thread.is_null()
                && ReadFile(r, data.as_mut_ptr().cast(), 4, &mut n, null_mut()) != 0
                && n == 4
                && &data[..4] == b"data",
            7,
        );
        require(
            WaitForSingleObject(thread, 5000) == 0
                && CloseHandle(thread) != 0
                && CloseHandle(writer) != 0,
            8,
        );
        require(
            ReadFile(r, data.as_mut_ptr().cast(), 1, &mut n, null_mut()) == 0
                && GetLastError() == 109
                && n == 0,
            9,
        );
        require(CloseHandle(r) != 0, 10);
        let mut path = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512) != 0,
            11,
        );
        let open = || CreateFileW(path.as_ptr(), 0x80000000, 7, null(), 3, 0, null_mut());
        let a = open();
        let b = open();
        require(a as usize != usize::MAX && b as usize != usize::MAX, 12);
        let mut pos = Overlapped::default();
        require(LockFileEx(a, 3, 0, 4, 0, &mut pos) != 0, 13);
        require(
            LockFileEx(b, 3, 0, 4, 0, &mut pos) == 0 && GetLastError() == 33,
            14,
        );
        require(
            ReadFile(b, data.as_mut_ptr().cast(), 2, &mut n, null_mut()) == 0
                && GetLastError() == 33,
            15,
        );
        require(
            ReadFile(a, data.as_mut_ptr().cast(), 2, &mut n, null_mut()) != 0
                && &data[..2] == b"MZ",
            16,
        );
        require(
            UnlockFileEx(a, 0, 3, 0, &mut pos) == 0 && GetLastError() == 158,
            17,
        );
        require(UnlockFileEx(a, 0, 4, 0, &mut pos) != 0, 18);
        require(
            LockFileEx(b, 1, 0, 4, 0, &mut pos) != 0 && LockFileEx(a, 1, 0, 4, 0, &mut pos) != 0,
            19,
        );
        require(
            CloseHandle(a) != 0 && UnlockFileEx(b, 0, 4, 0, &mut pos) != 0,
            20,
        );
        require(
            LockFileEx(b, 3, 0, 4, 0, &mut pos) != 0 && CloseHandle(b) != 0,
            21,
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
