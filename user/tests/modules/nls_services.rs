//! Run the same NLS contract checks on Windows and DeadOS.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

const EN_US: u32 = 0x409;
const INVARIANT: u32 = 0x7f;
const SENTINEL: u32 = 0x711;
const NO_OVERRIDE: u32 = 0x80000000;
const RETURN_NUMBER: u32 = 0x20000000;
const PAGE: usize = 4096;

const fn wide<const N: usize>(text: &[u8; N]) -> [u16; N] {
    let mut output = [0; N];
    let mut index = 0;
    while index < N {
        output[index] = text[index] as u16;
        index += 1;
    }
    output
}

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

unsafe fn compare(code: u32, flags: u32, left: &[u16], right: &[u16], expected: i32) {
    unsafe {
        SetLastError(SENTINEL);
        let actual = CompareStringW(
            EN_US,
            flags,
            left.as_ptr(),
            left.len() as i32,
            right.as_ptr(),
            right.len() as i32,
        );
        require(actual == expected, code);
        require(GetLastError() == SENTINEL, code + 100);
    }
}

unsafe fn collation() {
    unsafe {
        let warmup = wide(b"a");
        require(
            CompareStringW(EN_US, 0, warmup.as_ptr(), 1, warmup.as_ptr(), 1) == 2,
            9,
        );
        compare(10, 0, &wide(b"Aa"), &wide(b"aA"), 3);
        compare(11, 1, &wide(b"Aa"), &wide(b"aA"), 2);
        compare(12, 0, &[0xe9], &[0x65, 0x301], 2);
        compare(13, 0, &[0xe9], &wide(b"E"), 3);
        compare(14, 2, &[0xe9], &wide(b"E"), 1);
        compare(15, 0, &[0xe1], &[0xe0], 1);
        compare(16, 0, &wide(b"co-op"), &wide(b"coop"), 3);
        compare(17, 0x1000, &wide(b"co-op"), &wide(b"coop"), 1);
        compare(18, 4, &wide(b"co-op"), &wide(b"coop"), 2);
        compare(19, 0, &wide(b"ab-c"), &wide(b"a-bc"), 1);
        compare(20, 0, &wide(b"a'b"), &wide(b"a-b"), 1);
        compare(21, 0, &wide(b"a--b"), &wide(b"a-b"), 3);
        compare(22, 0, &[0xc6], &wide(b"AE"), 2);
        compare(23, 0, &[0xff21], &wide(b"A"), 3);
        compare(24, 0x20000, &[0xff21], &wide(b"A"), 2);
        compare(25, 0, &wide(b"a\0b"), &wide(b"ab"), 2);
        compare(26, 0, &wide(b"x\0-y"), &wide(b"x-y"), 2);
        compare(27, 0, &wide(b"a-"), &wide(b"A"), 1);
        compare(28, 1, &wide(b"a-"), &wide(b"A"), 3);
        compare(64, 0, &wide(b"aB"), &[0xff41, 0x62], 1);
        compare(65, 0, &wide(b"ab"), &[0x61, 0x2013, 0x62], 1);
        compare(66, 0x1000, &wide(b"ab"), &[0x61, 0x2013, 0x62], 3);
        compare(67, 0, &[0xf8], &[0x6f, 0x338], 3);

        let terminated = wide(b"a\0b\0");
        let a = wide(b"a\0");
        let upper_a = wide(b"A\0");
        require(
            CompareStringW(EN_US, 0, terminated.as_ptr(), -2, a.as_ptr(), -3) == 2,
            29,
        );
        require(
            CompareStringA(INVARIANT, 1, b"\xe9\0".as_ptr(), -1, b"\xc9\0".as_ptr(), -1) == 2
                && CompareStringA(EN_US, 0, b"\x80\0".as_ptr(), -1, b"$\0".as_ptr(), -1) == 3,
            30,
        );
        require(
            lstrcmpW(a.as_ptr(), upper_a.as_ptr()) < 0
                && lstrcmpiW(a.as_ptr(), upper_a.as_ptr()) == 0
                && lstrcmpA(b"a\0".as_ptr(), b"A\0".as_ptr()) < 0
                && lstrcmpiA(b"\xe9\0".as_ptr(), b"\xc9\0".as_ptr()) == 0
                && GetLastError() == SENTINEL,
            31,
        );
        require(lstrcmpW(a.as_ptr(), null()) > 0 && GetLastError() == 87, 32);
        require(
            lstrcmpiA(null(), b"a\0".as_ptr()) < 0 && GetLastError() == 87,
            33,
        );
        require(lstrcmpA(null(), null()) == 0 && GetLastError() == 87, 34);
        require(
            CompareStringW(EN_US, 0, null(), 0, a.as_ptr(), 0) == 0 && GetLastError() == 87,
            35,
        );
        require(
            CompareStringW(0x9999, 0, a.as_ptr(), 1, a.as_ptr(), 1) == 0 && GetLastError() == 87,
            36,
        );
        require(
            CompareStringW(EN_US, 0x80000000, a.as_ptr(), 1, a.as_ptr(), 1) == 0
                && GetLastError() == 1004,
            37,
        );
        require(
            CompareStringA(EN_US, 8, b"1".as_ptr(), 1, b"2".as_ptr(), 1) == 0
                && GetLastError() == 1004,
            38,
        );
    }
}

unsafe fn boundary() {
    unsafe {
        let page = VirtualAlloc(null_mut(), PAGE * 2, 0x3000, 4).cast::<u8>();
        require(!page.is_null(), 40);
        let guard = page.add(PAGE);
        let edge = guard.cast::<u16>().sub(1);
        edge.write(u16::from(b'a'));
        let mut old = 0;
        require(VirtualProtect(guard.cast(), PAGE, 1, &mut old) != 0, 41);
        require(
            CompareStringW(EN_US, 0, edge, 1, wide(b"a").as_ptr(), 1) == 2
                && CompareStringW(EN_US, 0, guard.cast(), 0, guard.cast(), 0) == 2,
            42,
        );
        require(VirtualFree(page.cast(), 0, 0x8000) != 0, 43);
    }
}

unsafe fn locale_data() {
    unsafe {
        let mut wide_buffer = [0x5a5a; 32];
        let mut ansi_buffer = [0x5a; 32];
        let w = wide_buffer.as_mut_ptr();
        let a = ansi_buffer.as_mut_ptr();
        SetLastError(SENTINEL);
        require(GetACP() == 1252 && GetLastError() == SENTINEL, 50);
        require(
            GetLocaleInfoW(EN_US, 0x5c, null_mut(), 0) == 6
                && GetLocaleInfoW(EN_US, 0x5c, w, 6) == 6
                && wide_buffer[..6] == wide(b"en-US\0")
                && wide_buffer[6] == 0x5a5a
                && GetLastError() == SENTINEL,
            51,
        );
        require(
            GetLocaleInfoW(INVARIANT, 0x5c, w, 1) == 1 && wide_buffer[0] == 0,
            52,
        );
        require(
            GetLocaleInfoW(EN_US, NO_OVERRIDE | 0x2a, w, 7) == 7
                && wide_buffer[..7] == wide(b"Monday\0"),
            53,
        );
        require(
            GetLocaleInfoW(EN_US, NO_OVERRIDE | 0x1003, w, 32) == 11
                && wide_buffer[..11] == wide(b"h:mm:ss tt\0"),
            54,
        );
        require(
            GetLocaleInfoW(EN_US, RETURN_NUMBER | 0x1004, null_mut(), 0) == 2
                && GetLocaleInfoW(EN_US, RETURN_NUMBER | 0x1004, w, 2) == 2
                && wide_buffer[..2] == [1252, 0],
            55,
        );
        require(
            GetLocaleInfoA(EN_US, RETURN_NUMBER | 0x1004, null_mut(), 0) == 4
                && GetLocaleInfoA(EN_US, RETURN_NUMBER | 0x1004, a, 4) == 4
                && ansi_buffer[..5] == [0xe4, 4, 0, 0, 0x5a],
            56,
        );
        require(
            GetLocaleInfoA(INVARIANT, 0x14, a, 2) == 2 && ansi_buffer[..2] == [0xa4, 0],
            57,
        );
        require(
            GetLocaleInfoW(EN_US, 0x5c, w, 2) == 0
                && GetLastError() == 122
                && wide_buffer[..2] == [1252, 0],
            58,
        );
        require(
            GetLocaleInfoA(EN_US, 0x5c, a, 2) == 0
                && GetLastError() == 122
                && ansi_buffer[..3] == [b'e', b'n', 0],
            59,
        );
        require(
            GetLocaleInfoW(EN_US, RETURN_NUMBER | 0x1004, w, 1) == 0
                && GetLastError() == 122
                && wide_buffer[..2] == [1252, 0],
            60,
        );
        require(
            GetLocaleInfoA(EN_US, RETURN_NUMBER | 0x1004, a, 3) == 0
                && GetLastError() == 122
                && ansi_buffer[..3] == [b'e', b'n', 0],
            61,
        );
        require(
            GetLocaleInfoW(EN_US, 0x5c, null_mut(), 2) == 0 && GetLastError() == 87,
            62,
        );
        require(
            GetLocaleInfoW(EN_US, RETURN_NUMBER | 0x5c, w, 32) == 0 && GetLastError() == 1004,
            63,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        collation();
        boundary();
        locale_data();
        ExitProcess(0)
    }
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
