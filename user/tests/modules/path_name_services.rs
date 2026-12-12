//! Short and long path name checks on matching Windows and DeadOS alias fixtures.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

type PathName = unsafe extern "system" fn(*const u16, *mut u16, u32) -> u32;
const SENTINEL: u32 = 0x711;
const LONG: &[u8] = b"Project Documents\\Quarterly report.txt\0";
const SHORT: &[u8] = b"PROJEC~1\\QUARTE~1.TXT\0";
const NO_ALIAS: &[u8] = b"Project Documents\\Index entry 00 abcdefghijklmnopqrstuvwxyz.txt\0";
const NO_ALIAS_SHORT: &[u8] = b"PROJEC~1\\Index entry 00 abcdefghijklmnopqrstuvwxyz.txt\0";
const CONTENTS: &[u8] = b"Native NTFS DOS alias contents\r\n";

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

fn wide(input: &[u8]) -> [u16; 128] {
    let mut buffer = [0; 128];
    for (unit, &byte) in buffer.iter_mut().zip(input) {
        *unit = u16::from(byte);
    }
    buffer
}

unsafe fn check(api: PathName, input: &[u8], expected: &[u8], code: u32) {
    let mut output = [0x5a5a; 128];
    let input = wide(input);
    unsafe {
        SetLastError(SENTINEL);
        let length = api(input.as_ptr(), output.as_mut_ptr(), output.len() as u32);
        require(
            length as usize == expected.len() - 1 && GetLastError() == SENTINEL,
            code,
        );
    }
    require(
        output[..expected.len()] == wide(expected)[..expected.len()]
            && output[expected.len()] == 0x5a5a,
        code,
    );
}

unsafe fn failure(input: &[u8], error: u32, code: u32) {
    let input = wide(input);
    let mut output = [0x5a5a; 128];
    unsafe {
        SetLastError(SENTINEL);
        require(
            GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), output.len() as u32) == 0
                && GetLastError() == error
                && output[0] == 0x5a5a,
            code,
        );
    }
}

unsafe fn setup() {
    unsafe {
        let line = GetCommandLineW();
        let len = lstrlenW(line);
        if len >= 2 && *line.add(len as usize - 1) == u16::from(b'+') {
            require(SetCurrentDirectoryW(wide(b"D:\\\0").as_ptr()) != 0, 9);
        }
    }
}

unsafe fn forms() {
    unsafe {
        check(GetShortPathNameW, LONG, SHORT, 10);
        check(
            GetShortPathNameW,
            b"projec~1\\Quarte~1.txt\0",
            b"projec~1\\Quarte~1.txt\0",
            11,
        );
        check(GetLongPathNameW, SHORT, LONG, 12);
        check(GetLongPathNameW, b"projec~1\\Quarte~1.txt\0", LONG, 13);
        check(GetShortPathNameW, NO_ALIAS, NO_ALIAS_SHORT, 14);
        check(GetLongPathNameW, NO_ALIAS_SHORT, NO_ALIAS, 15);
        check(
            GetShortPathNameW,
            b".\\Project Documents//.\\Quarterly report.txt\0",
            b".\\PROJEC~1//.\\QUARTE~1.TXT\0",
            16,
        );
        check(
            GetShortPathNameW,
            b"Project Documents\\\0",
            b"PROJEC~1\\\0",
            17,
        );
        check(
            GetShortPathNameW,
            b"Project Documents\\plain.txt\0",
            b"PROJEC~1\\plain.txt\0",
            18,
        );
        check(
            GetShortPathNameW,
            b"Project Documents\\Quarterly report.txt.\0",
            SHORT,
            19,
        );
        check(
            GetShortPathNameW,
            b"Project Documents\\..\0",
            b"PROJEC~1\\..\0",
            20,
        );
        check(GetShortPathNameW, b".\0", b".\0", 21);
        check(
            GetLongPathNameW,
            b"PROJECT DOCUMENTS/quarterly report.txt\0",
            b"PROJECT DOCUMENTS/quarterly report.txt\0",
            22,
        );

        let mut current = [0; 128];
        let count = GetCurrentDirectoryW(current.len() as u32, current.as_mut_ptr()) as usize;
        require((3..current.len()).contains(&count), 23);
        let drive = current[0] as u8;
        let root = [drive, b':', b'\\', 0];
        check(GetShortPathNameW, &root, &root, 24);
        let mut input = [0u8; 128];
        input[..2].copy_from_slice(&[drive, b':']);
        input[2..2 + LONG.len()].copy_from_slice(LONG);
        let mut expected = [0u8; 128];
        expected[..2].copy_from_slice(&input[..2]);
        expected[2..2 + SHORT.len()].copy_from_slice(SHORT);
        check(
            GetShortPathNameW,
            &input[..2 + LONG.len()],
            &expected[..2 + SHORT.len()],
            25,
        );
        check(
            GetShortPathNameW,
            b"Missing\\..\\Project Documents\\Quarterly report.txt\0",
            b"Missing\\..\\PROJEC~1\\QUARTE~1.TXT\0",
            26,
        );
    }
}

unsafe fn buffers() {
    unsafe {
        let mut input = wide(LONG);
        let mut output = [0x5a5a; 128];
        let required = SHORT.len() as u32;
        SetLastError(SENTINEL);
        require(
            GetShortPathNameW(input.as_ptr(), null_mut(), 0) == required
                && GetShortPathNameW(input.as_ptr(), null_mut(), 128) == required
                && GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), 8) == required
                && output[0] == 0x5a5a
                && GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), required - 1) == required
                && output[..9] == wide(b"PROJEC~1\\")[..9]
                && output[9] == 0x5a5a
                && GetLastError() == SENTINEL,
            30,
        );
        require(
            GetShortPathNameW(input.as_ptr(), input.as_mut_ptr(), required - 1) == required
                && input[..LONG.len()] == wide(LONG)[..LONG.len()],
            41,
        );
        require(
            GetShortPathNameW(input.as_ptr(), input.as_mut_ptr(), required) == required - 1
                && input[..SHORT.len()] == wide(SHORT)[..SHORT.len()],
            31,
        );
        output.fill(0x5a5a);
        require(
            GetLongPathNameW(input.as_ptr(), output.as_mut_ptr(), 20) == LONG.len() as u32
                && output[..18] == wide(b"Project Documents\\")[..18]
                && output[18] == 0x5a5a,
            42,
        );
        require(
            GetLongPathNameW(input.as_ptr(), input.as_mut_ptr(), LONG.len() as u32)
                == LONG.len() as u32 - 1
                && input[..LONG.len()] == wide(LONG)[..LONG.len()],
            32,
        );
        let mut ansi = [0x5a; 128];
        ansi[..LONG.len()].copy_from_slice(LONG);
        require(
            GetShortPathNameA(ansi.as_ptr(), null_mut(), 0) == required
                && GetShortPathNameA(ansi.as_ptr(), ansi.as_mut_ptr(), required - 1) == required
                && ansi[..LONG.len()] == *LONG
                && GetLastError() == SENTINEL,
            33,
        );
        require(
            GetShortPathNameA(ansi.as_ptr(), ansi.as_mut_ptr(), required) == required - 1
                && ansi[..SHORT.len()] == *SHORT
                && ansi[LONG.len()] == 0x5a,
            34,
        );

        failure(b"\0", 3, 35);
        failure(b"missing.txt\0", 2, 36);
        failure(b"missing directory\\plain.txt\0", 3, 37);
        failure(b"Project Documents\\*\0", 123, 38);
        failure(b"Project Documents\\PLAIN.TXT\\\0", 267, 39);
        require(
            GetShortPathNameW(null(), output.as_mut_ptr(), 128) == 0 && GetLastError() == 87,
            40,
        );
    }
}

unsafe fn handles() {
    unsafe {
        let short = wide(SHORT);
        let long = wide(LONG);
        require(GetFileAttributesW(long.as_ptr()) != u32::MAX, 50);
        for _ in 0..48 {
            require(
                GetShortPathNameW(long.as_ptr(), null_mut(), 0) == SHORT.len() as u32,
                51,
            );
            require(
                GetLongPathNameW(short.as_ptr(), null_mut(), 0) == LONG.len() as u32,
                52,
            );
        }
        let mut entry = core::mem::MaybeUninit::<FindData>::uninit();
        let found = FindFirstFileW(long.as_ptr(), entry.as_mut_ptr());
        require(found as usize != usize::MAX && FindClose(found) != 0, 53);
        let h = CreateFileW(short.as_ptr(), 0x80000000, 7, null(), 3, 0x80, null_mut());
        require(h as usize != usize::MAX, 54);
        let mut data = [0u8; 64];
        let mut count = 0;
        require(
            ReadFile(h, data.as_mut_ptr().cast(), 64, &mut count, null_mut()) != 0,
            55,
        );
        require(
            count as usize == CONTENTS.len() && data[..count as usize] == *CONTENTS,
            56,
        );
        require(CloseHandle(h) != 0, 57);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        setup();
        forms();
        buffers();
        handles();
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
