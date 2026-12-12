//! Runtime locale, code page and process text comparison.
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
static mut SEEN: u32 = 0;
unsafe extern "system" fn visit(name: *mut u16) -> i32 {
    unsafe {
        if core::slice::from_raw_parts(name, 9) == wide(b"00000409\0") {
            SEEN += 1;
            return 0;
        }
    }
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let locale = wide(b"en-US\0");
        let mut info = CpInfo::default();
        require(
            GetCPInfo(65001, &mut info) != 0
                && info.max_char_size == 4
                && info.default_char == [63, 0]
                && info.lead_byte == [0; 12],
            1,
        );
        require(GetCPInfo(0, &mut info) != 0 && info.max_char_size == 1, 2);
        require(GetCPInfo(999999, &mut info) == 0 && GetLastError() == 87, 3);
        require(
            IsValidCodePage(0) == 0
                && IsValidCodePage(437) != 0
                && IsValidCodePage(1252) != 0
                && IsValidCodePage(65001) != 0,
            4,
        );
        require(
            GetOEMCP() == 437
                && GetUserDefaultLCID() == 0x409
                && IsValidLocale(0x409, 1) != 0
                && IsValidLocale(0x409, 3) == 0,
            5,
        );
        require(EnumSystemLocalesW(Some(visit), 1) != 0 && SEEN == 1, 6);
        require(
            EnumSystemLocalesW(Some(visit), 3) == 0 && GetLastError() == 1004,
            7,
        );
        let a = wide(b"aBc\0");
        let b = wide(b"ABC\0");
        require(
            CompareStringEx(
                locale.as_ptr(),
                1,
                a.as_ptr(),
                -1,
                b.as_ptr(),
                -1,
                null(),
                null_mut(),
                0,
            ) == 2,
            8,
        );
        let mut buf = [0u16; 16];
        require(
            LCMapStringEx(
                locale.as_ptr(),
                0x200,
                a.as_ptr(),
                -1,
                null_mut(),
                0,
                null(),
                null_mut(),
                0,
            ) == 4,
            9,
        );
        require(
            LCMapStringEx(
                locale.as_ptr(),
                0x200,
                a.as_ptr(),
                -1,
                buf.as_mut_ptr(),
                4,
                null(),
                null_mut(),
                0,
            ) == 4
                && buf[..4] == b,
            10,
        );
        require(
            LCMapStringW(0x409, 0x100, buf.as_ptr(), 3, buf.as_mut_ptr(), 3) == 3
                && buf[..4] == wide(b"abc\0"),
            11,
        );
        require(
            LCMapStringW(0x409, 0x200, a.as_ptr(), -1, buf.as_mut_ptr(), 2) == 0
                && GetLastError() == 122,
            12,
        );
        require(
            GetLocaleInfoEx(locale.as_ptr(), 1, buf.as_mut_ptr(), 16) == 5
                && buf[..5] == wide(b"0409\0"),
            13,
        );
        require(GetConsoleCP() == 0 && AreFileApisANSI() != 0, 14);
        let command = GetCommandLineA();
        require(
            !command.is_null()
                && command == GetCommandLineA()
                && *command != 0
                && u16::from(*command) == *GetCommandLineW(),
            15,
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
