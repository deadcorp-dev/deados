//! Large synchronous transfers, retained bytes, sparse growth and persistence.
//! "limit" and "fault" are DeadOS-specific admission/transport checks.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};

const MIB: usize = 1024 * 1024;
const PAGE: usize = 4096;
const LENGTH: usize = 2 * MIB + 123;
const PATCH_AT: usize = PAGE - 3;
const PATCH_LEN: usize = MIB + 7;
const FINAL: usize = LENGTH + 8201;
const INVALID: Handle = usize::MAX as Handle;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn pattern(i: usize) -> u8 {
    ((i * 17 + i / PAGE * 37 + 11) % 251) as u8
}
fn expected(i: usize) -> u8 {
    if (PATCH_AT..PATCH_AT + PATCH_LEN).contains(&i) {
        pattern(i - PATCH_AT) ^ 0xa7
    } else if i < LENGTH {
        pattern(i)
    } else if i == FINAL - 1 {
        0x52
    } else {
        0
    }
}
unsafe fn buffer(n: usize) -> *mut u8 {
    let p = unsafe { VirtualAlloc(null_mut(), n, 0x3000, 4).cast::<u8>() };
    require(!p.is_null(), 1);
    p
}
unsafe fn open(path: &[u16], mode: u32) -> Handle {
    let h = unsafe { CreateFileW(path.as_ptr(), 0xc0000000, 7, null(), mode, 0x80, null_mut()) };
    require(h != INVALID && !h.is_null(), 2);
    h
}
unsafe fn seek(h: Handle, at: usize, code: u32) {
    require(
        unsafe { SetFilePointerEx(h, at as i64, null_mut(), 0) } != 0,
        code,
    );
}
unsafe fn position(h: Handle, at: usize, code: u32) {
    let mut actual = 0;
    require(
        unsafe { SetFilePointerEx(h, 0, &mut actual, 1) } != 0 && actual == at as i64,
        code,
    );
}
unsafe fn size(h: Handle, n: usize, code: u32) {
    let mut actual = 0;
    require(
        unsafe { GetFileSizeEx(h, &mut actual) } != 0 && actual == n as i64,
        code,
    );
}
unsafe fn put(h: Handle, p: *const u8, n: usize, code: u32) {
    let mut done = 0;
    require(
        unsafe { WriteFile(h, p.cast(), n as u32, &mut done, null_mut()) } != 0 && done == n as u32,
        code,
    );
}
unsafe fn get(h: Handle, p: *mut u8, n: usize, code: u32) {
    let mut done = 0;
    require(
        unsafe { ReadFile(h, p.cast(), n as u32, &mut done, null_mut()) } != 0 && done == n as u32,
        code,
    );
}
unsafe fn close(h: Handle, code: u32) {
    require(
        unsafe { FlushFileBuffers(h) != 0 && CloseHandle(h) != 0 },
        code,
    );
}
unsafe fn create(path: &[u16], strict: bool) {
    unsafe {
        let p = buffer(FINAL);
        for i in 0..LENGTH {
            p.add(i).write(pattern(i));
        }
        let h = open(path, 1);
        put(h, p, LENGTH, 3);
        position(h, LENGTH, 4);
        close(h, 5);
        Sleep(1000);
        let h = open(path, 3);
        size(h, LENGTH, 6);
        // Cold, single-call read; unaligned large replacement spans snapshot pages.
        get(h, p, LENGTH, 7);
        for i in 0..LENGTH {
            require(p.add(i).read() == pattern(i), 8);
        }
        for i in 0..PATCH_LEN {
            p.add(i).write(pattern(i) ^ 0xa7);
        }
        seek(h, PATCH_AT, 9);
        put(h, p, PATCH_LEN, 10);
        position(h, PATCH_AT + PATCH_LEN, 11);
        // Error admission must not advance the file pointer or publish bytes.
        seek(h, 7, 12);
        let bad = VirtualAlloc(null_mut(), LENGTH, 0x2000, 4).cast::<u8>();
        require(!bad.is_null(), 13);
        require(!VirtualAlloc(bad.cast(), PAGE, 0x1000, 4).is_null(), 13);
        // Windows can write a valid prefix before the invalid pages fail.
        // Non-strict mode supplies the unchanged prefix; the DeadOS-specific
        // strict probe additionally requires failure-atomic capture.
        if !strict {
            for i in 0..PAGE {
                bad.add(i).write(expected(i + 7));
            }
        }
        let mut done = 0;
        require(
            WriteFile(h, bad.cast(), LENGTH as u32, &mut done, null_mut()) == 0,
            14,
        );
        position(h, 7, 15);
        require(
            ReadFile(h, bad.cast(), LENGTH as u32, &mut done, null_mut()) == 0,
            16,
        );
        position(h, 7, 17);
        require(VirtualFree(bad.cast(), 0, 0x8000) != 0, 18);
        seek(h, FINAL - 1, 19);
        put(h, &0x52, 1, 20);
        size(h, FINAL, 21);
        seek(h, 0, 22);
        get(h, p, FINAL, 23);
        for i in 0..FINAL {
            require(p.add(i).read() == expected(i), 24);
        }
        close(h, 25);
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 26);
    }
}
unsafe fn verify(path: &[u16]) {
    unsafe {
        let p = buffer(FINAL);
        let h = open(path, 3);
        size(h, FINAL, 30);
        get(h, p, FINAL, 31);
        for i in 0..FINAL {
            require(p.add(i).read() == expected(i), 32);
        }
        seek(h, 123, 33);
        require(SetEndOfFile(h) != 0, 34);
        close(h, 35);
        let h = open(path, 3);
        size(h, 123, 36);
        get(h, p, 123, 37);
        for i in 0..123 {
            require(p.add(i).read() == expected(i), 38);
        }
        close(h, 39);
        require(
            VirtualFree(p.cast(), 0, 0x8000) != 0 && DeleteFileW(path.as_ptr()) != 0,
            40,
        );
    }
}
unsafe fn limit(path: &[u16], cap: usize) {
    unsafe {
        let h = open(path, 1);
        seek(h, cap - 1, 50);
        put(h, &0x5d, 1, 51);
        size(h, cap, 52);
        let mut done = 0;
        require(
            WriteFile(h, (&0x7au8 as *const u8).cast(), 1, &mut done, null_mut()) == 0,
            53,
        );
        position(h, cap, 54);
        seek(h, cap + 1, 55);
        require(SetEndOfFile(h) == 0, 56);
        size(h, cap, 57);
        seek(h, cap - 2, 58);
        let mut p = [1u8; 2];
        get(h, p.as_mut_ptr(), 2, 59);
        require(p == [0, 0x5d], 60);
        close(h, 61);
        require(DeleteFileW(path.as_ptr()) != 0, 62);
    }
}
unsafe fn fault(path: &[u16]) {
    unsafe {
        let p = buffer(LENGTH);
        for i in 0..LENGTH {
            p.add(i).write(pattern(i));
        }
        let h = open(path, 1);
        put(h, p, LENGTH, 70);
        close(h, 71);
        Sleep(2000);
        let h = open(path, 3);
        p.write_bytes(0x96, LENGTH);
        let mut done = 0;
        require(
            ReadFile(h, p.cast(), LENGTH as u32, &mut done, null_mut()) == 0
                && GetLastError() == 1117,
            72,
        );
        position(h, 0, 73);
        for i in 0..LENGTH {
            require(p.add(i).read() == 0x96, 74);
        }
        get(h, p, LENGTH, 75);
        for i in 0..LENGTH {
            require(p.add(i).read() == pattern(i), 76);
        }
        close(h, 77);
        require(
            VirtualFree(p.cast(), 0, 0x8000) != 0 && DeleteFileW(path.as_ptr()) != 0,
            78,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    require(!arg.is_empty(), 90);
    let (mode, _) = command::argument(&tail[rest..]);
    let path = command::terminated(&arg);
    unsafe {
        if mode.iter().copied().eq("verify".encode_utf16()) {
            verify(&path);
        } else if mode.iter().copied().eq("fault".encode_utf16()) {
            fault(&path);
        } else if mode.iter().copied().eq("limit".encode_utf16()) {
            limit(&path, 8 * MIB);
        } else if mode.iter().copied().eq("dos-limit".encode_utf16()) {
            limit(&path, MIB);
        } else {
            create(&path, mode.iter().copied().eq("strict".encode_utf16()));
        }
        ExitProcess(0)
    }
}
