//! Guest-only x64 probe for verify_usb_write.py --move.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use deados_bindings::*;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn path<const N: usize>(bytes: &[u8; N]) -> [u16; N] {
    bytes.map(u16::from)
}

fn terminated(name: &[u16]) -> *const u16 {
    check(name.last() == Some(&0), 51);
    name.as_ptr()
}

fn exists(name: &[u16]) -> bool {
    unsafe { GetFileAttributesW(terminated(name)) != u32::MAX }
}

fn check_content(name: &[u16], expected: &[u8; 5], code: u32) {
    unsafe {
        let file = CreateFileW(terminated(name), 0x80000000, 7, null(), 3, 0, null_mut());
        check(file as isize != -1, code);
        let mut bytes = [0; 5];
        let mut done = 0;
        check(
            ReadFile(file, bytes.as_mut_ptr().cast(), 5, &mut done, null_mut()) != 0,
            code + 1,
        );
        check(
            done == 5 && &bytes == expected && CloseHandle(file) != 0,
            code + 2,
        );
    }
}

fn move_file(from: &[u16], to: &[u16], flags: u32, code: u32) {
    unsafe {
        // Keep a shared description open across the rename, then read
        // through it after the old name has disappeared.
        let file = CreateFileW(terminated(from), 0x80000000, 7, null(), 3, 0, null_mut());
        check(file as isize != -1, code);
        check(
            MoveFileExW(terminated(from), terminated(to), flags) != 0,
            code + 1,
        );
        check(!exists(from) && exists(to), code + 2);
        let mut bytes = [0; 5];
        let mut done = 0;
        check(
            ReadFile(file, bytes.as_mut_ptr().cast(), 5, &mut done, null_mut()) != 0,
            code + 3,
        );
        check(done == 5 && &bytes == b"moved", code + 4);
        check(CloseHandle(file) != 0, code + 5);
        check_content(to, b"moved", code + 6);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let source = path(b"D:\\NOTE.TXT\0");
    let old = path(b"D:\\OLD.TXT\0");
    let protected = path(b"D:\\Restored\\Inner\\USED.TXT\0");
    let temp = path(b"D:\\Inbox\\intermediate name.txt\0");
    let saved = path(b"D:\\Archive\\Inner\\final report.txt\0");
    let used = path(b"D:\\Archive\\Inner\\USED.TXT\0");
    let back = path(b"D:\\BACK.TXT\0");
    let archive = path(b"D:\\Archive\0");
    let child = path(b"D:\\Archive\\Inner\\child\0");
    let inside = path(b"D:\\Archive\\inside\0");
    let stored = path(b"D:\\Inbox\\Stored reports\0");
    let nested = path(b"D:\\Inbox\\Stored reports\\Inner\\final report.txt\0");
    let restored = path(b"D:\\Restored\0");
    let report = path(b"D:\\Restored\\Inner\\final report.txt\0");
    unsafe {
        check(!exists(&temp), 50);
        if exists(&source) {
            check(exists(&used) && !exists(&stored), 52);
            check(MoveFileExW(source.as_ptr(), used.as_ptr(), 0) == 0, 1);
            check(GetLastError() == 183 && exists(&source) && exists(&used), 2);
            check(MoveFileExW(source.as_ptr(), archive.as_ptr(), 1) == 0, 3);
            let busy = CreateFileW(old.as_ptr(), 0x80000000, 7, null(), 3, 0, null_mut());
            check(busy as isize != -1, 4);
            check(MoveFileExW(source.as_ptr(), old.as_ptr(), 1) == 0, 5);
            check(CloseHandle(busy) != 0, 6);
            check_content(&old, b"first", 80);
            check_content(&saved, b"other", 83);
            move_file(&source, &old, 1, 90);
            move_file(&old, &temp, 8, 10);
            move_file(&temp, &saved, 9, 20);
            check(MoveFileExW(archive.as_ptr(), inside.as_ptr(), 0) == 0, 60);
            check(MoveFileExW(archive.as_ptr(), child.as_ptr(), 0) == 0, 61);
            let held = CreateFileW(saved.as_ptr(), 0x80000000, 7, null(), 3, 0, null_mut());
            check(held as isize != -1, 62);
            check(MoveFileExW(archive.as_ptr(), stored.as_ptr(), 0) == 0, 63);
            check(
                CloseHandle(held) != 0 && exists(&saved) && !exists(&stored),
                64,
            );
            check(MoveFileExW(archive.as_ptr(), stored.as_ptr(), 8) != 0, 65);
            check(!exists(&archive) && !exists(&saved) && exists(&nested), 66);
        } else if exists(&stored) {
            check(exists(&nested) && !exists(&restored), 67);
            check(MoveFileExW(stored.as_ptr(), restored.as_ptr(), 8) != 0, 68);
            check(!exists(&stored) && !exists(&nested) && exists(&report), 69);
            move_file(&report, &back, 8, 30);
        } else {
            // The final boot uses the default read-only mount.
            check(exists(&back) && exists(&restored), 40);
            check(MoveFileExW(restored.as_ptr(), stored.as_ptr(), 0) == 0, 70);
            check(exists(&restored) && !exists(&stored), 71);
            check(MoveFileExW(back.as_ptr(), temp.as_ptr(), 0) == 0, 41);
            check(exists(&back) && !exists(&temp), 42);
            check(MoveFileExW(back.as_ptr(), protected.as_ptr(), 1) == 0, 43);
            check_content(&back, b"moved", 44);
        }
        ExitProcess(0)
    }
}
