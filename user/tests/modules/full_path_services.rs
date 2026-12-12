//! Run the same full path and signed rounding checks on Windows and DeadOS.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

#[cfg(target_arch = "x86")]
core::arch::global_asm!(include_str!("../../win32/src/stack32.S"));
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));

const SENTINEL: u32 = 0x711;
const GUARD: u16 = 0x5a5a;

const fn wide<const N: usize>(text: &[u8; N]) -> [u16; N] {
    let mut buffer = [0; N];
    let mut index = 0;
    while index < N {
        buffer[index] = text[index] as u16;
        index += 1;
    }
    buffer
}

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

unsafe fn arithmetic() {
    unsafe {
        let x86 = cfg!(target_arch = "x86");
        for (index, (a, b, d, expected)) in [
            (3, 1, 2, 2),
            (-3, 1, 2, -2),
            (3, 1, -2, -2),
            (-3, 1, -2, 2),
            (3, -1, -2, 2),
            (1, 1, 3, 0),
            (2, 1, 3, 1),
            (-2, 1, 3, -1),
            (i32::MAX, i32::MAX, i32::MAX, i32::MAX),
            (
                i32::MAX,
                i32::MAX,
                i32::MIN,
                if x86 { -2147483647 } else { -2147483646 },
            ),
            (i32::MIN, 1, 2, if x86 { -1073741824 } else { -1 }),
            (1, i32::MIN, 2, if x86 { -1073741824 } else { -1 }),
            (i32::MIN, 0, i32::MIN, if x86 { 1 } else { 0 }),
            (0, i32::MIN, 1, 0),
            (i32::MAX, 2, 1, -1),
            (-1073741824, 2, 1, -1),
            (0, 0, 0, -1),
            (5, 6, 0, -1),
            (3, 5, i32::MIN, if x86 { -1 } else { 0 }),
        ]
        .into_iter()
        .enumerate()
        {
            SetLastError(SENTINEL);
            require(
                MulDiv(a, b, d) == expected && GetLastError() == SENTINEL,
                10 + index as u32,
            );
        }
    }
}

unsafe fn check(input: &[u16], expected: &[u16], offset: Option<usize>, code: u32) {
    let mut output = [GUARD; 512];
    let buffer = output.as_mut_ptr();
    let mut part = buffer;
    unsafe {
        SetLastError(SENTINEL);
        let length = GetFullPathNameW(input.as_ptr(), 511, buffer, &mut part);
        require(
            length as usize == expected.len() - 1 && GetLastError() == SENTINEL,
            code,
        );
        let expected_part = offset.map_or(null_mut(), |offset| buffer.add(offset));
        require(
            output[..expected.len()] == *expected
                && part == expected_part
                && output[510] == 0
                && output[511] == GUARD,
            code,
        );
    }
}

unsafe fn spellings() {
    unsafe {
        check(
            &wide(b"c:/A/B/../../x.tmp\0"),
            &wide(b"c:\\x.tmp\0"),
            Some(3),
            30,
        );
        check(
            &wide(b"C:\\folder/./\0"),
            &wide(b"C:\\folder\\\0"),
            None,
            31,
        );
        check(
            &wide(b"C:\\folder/.\0"),
            &wide(b"C:\\folder\0"),
            Some(3),
            32,
        );
        check(&wide(b"C:\\folder/..\0"), &wide(b"C:\\\0"), None, 33);
        check(&wide(b"C:\\a.\\b.. \0"), &wide(b"C:\\a\\b\0"), Some(5), 34);
        check(&wide(b"C:\\a..\\b\0"), &wide(b"C:\\a..\\b\0"), Some(7), 35);
        check(
            &wide(b"C:\\Windows\0"),
            &wide(b"C:\\Windows\0"),
            Some(3),
            36,
        );
        check(
            &wide(b"C:\\missing??\0"),
            &wide(b"C:\\missing??\0"),
            Some(3),
            37,
        );
        check(
            &wide(b"d:unmounted\0"),
            &wide(b"D:\\unmounted\0"),
            Some(3),
            38,
        );
        check(
            &wide(b"C:\\nowhere\\NUL\0"),
            &wide(b"\\\\.\\NUL\0"),
            None,
            39,
        );
        check(&wide(b"nul:\0"), &wide(b"\\\\.\\nul\0"), None, 40);
        check(
            &wide(b"\\\\server\\share\\dir\\..\0"),
            &wide(b"\\\\server\\share\0"),
            None,
            41,
        );
        check(
            &wide(b"//server/share//a/../file.tmp\0"),
            &wide(b"\\\\server\\share\\file.tmp\0"),
            Some(15),
            42,
        );
        check(
            &wide(b"\\\\?\\c:\\parent\\..\\file.tmp\0"),
            &wide(b"\\\\?\\c:\\file.tmp\0"),
            Some(7),
            43,
        );
        check(
            &wide(b"\\\\.\\PIPE\\pipe\\..\\leaf\0"),
            &wide(b"\\\\.\\PIPE\\leaf\0"),
            Some(9),
            44,
        );
        check(
            &[67, 58, 92, 0x754c, 0],
            &[67, 58, 92, 0x754c, 0],
            Some(3),
            45,
        );
        check(
            &wide(b"\\\\?\\UNC\\server\\share\\folder\\..\0"),
            &wide(b"\\\\?\\UNC\\server\\share\0"),
            Some(15),
            46,
        );
    }
}

unsafe fn current() {
    unsafe {
        let mut path = [0u16; 512];
        let length = GetCurrentDirectoryW(path.len() as u32, path.as_mut_ptr()) as usize;
        require((3..500).contains(&length), 50);
        let part = if path[length - 1] == u16::from(b'\\') {
            None
        } else {
            path[..length]
                .iter()
                .rposition(|&u| u == 92)
                .map(|pos| pos + 1)
        };
        check(&wide(b".\0"), &path[..=length], part, 51);
        check(&[path[0], 58, 0], &path[..=length], part, 52);

        let mut at = length;
        if path[at - 1] != u16::from(b'\\') {
            path[at] = u16::from(b'\\');
            at += 1;
        }
        let leaf = wide(b"leaf\0");
        path[at..at + leaf.len()].copy_from_slice(&leaf);
        check(&wide(b"leaf\0"), &path[..at + leaf.len()], Some(at), 53);
        check(
            &[path[0], 58, 108, 101, 97, 102, 0],
            &path[..at + leaf.len()],
            Some(at),
            54,
        );

        let mut buffer = [GUARD; 8];
        let mut file_part = buffer.as_mut_ptr();
        SetLastError(SENTINEL);
        require(
            GetFullPathNameW(leaf.as_ptr(), 3, buffer.as_mut_ptr(), &mut file_part)
                == (at + leaf.len()) as u32
                && file_part.is_null()
                && buffer[..4] == [0, 58, 92, GUARD]
                && GetLastError() == SENTINEL,
            55,
        );
        check(
            &wide(b"/root\0"),
            &[path[0], 58, 92, 114, 111, 111, 116, 0],
            Some(3),
            56,
        );
    }
}

unsafe fn buffers() {
    unsafe {
        let mut output = [GUARD; 32];
        let buffer = output.as_mut_ptr();
        let mut part = buffer;
        let source = wide(b"c:/long/../B\0");
        SetLastError(SENTINEL);
        require(
            GetFullPathNameW(source.as_ptr(), 0, null_mut(), &mut part) == source.len() as u32
                && part.is_null()
                && GetLastError() == SENTINEL,
            60,
        );
        part = buffer;
        require(
            GetFullPathNameW(source.as_ptr(), 5, buffer, &mut part) == source.len() as u32
                && part.is_null()
                && output[..6] == [0, 0, 0, 0, 0, GUARD]
                && GetLastError() == SENTINEL,
            61,
        );
        require(
            GetFullPathNameW(source.as_ptr(), source.len() as u32, buffer, null_mut()) == 4
                && output[..5] == wide(b"c:\\B\0")
                && output[source.len()] == GUARD,
            62,
        );
        let empty = wide(b"\0");
        let spaces = wide(b"   \0");
        for (input, code) in [(null(), 63), (empty.as_ptr(), 64), (spaces.as_ptr(), 65)] {
            output.fill(GUARD);
            part = buffer;
            SetLastError(SENTINEL);
            require(
                GetFullPathNameW(input, 32, buffer, &mut part) == 0
                    && GetLastError() == 123
                    && part.is_null()
                    && output[0] == GUARD,
                code,
            );
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        arithmetic();
        spellings();
        current();
        buffers();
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
