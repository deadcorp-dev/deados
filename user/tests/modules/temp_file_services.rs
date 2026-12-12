//! Compare temporary name, directory and legacy seek behavior with Windows.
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
const MAX_PATH: usize = 260;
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

unsafe fn cwd() {
    unsafe {
        let line = GetCommandLineW();
        let count = lstrlenW(line);
        if count >= 2 && *line.add(count as usize - 1) == u16::from(b'+') {
            let mut profile = [0; MAX_PATH];
            let length = GetEnvironmentVariableW(
                wide(b"LOCALAPPDATA\0").as_ptr(),
                profile.as_mut_ptr(),
                MAX_PATH as u32,
            ) as usize;
            require(
                (3..MAX_PATH).contains(&length) && SetCurrentDirectoryW(profile.as_ptr()) != 0,
                9,
            );
        }
    }
}

unsafe fn paths() {
    unsafe {
        let tmp = wide(b"TMP\0");
        let temp = wide(b"TEMP\0");
        let profile = wide(b"USERPROFILE\0");
        let plain = wide(b"C:\\TMPX\0");
        let mut output = [GUARD; MAX_PATH + 5];
        let buffer = output.as_mut_ptr();
        require(
            SetEnvironmentVariableW(profile.as_ptr(), wide(b"C:\\ProfileXYZ\0").as_ptr()) != 0,
            10,
        );
        require(
            SetEnvironmentVariableW(temp.as_ptr(), wide(b"C:\\TempXYZ\0").as_ptr()) != 0,
            11,
        );
        require(
            SetEnvironmentVariableW(tmp.as_ptr(), plain.as_ptr()) != 0,
            12,
        );

        SetLastError(SENTINEL);
        require(
            GetTempPathW(0, null_mut()) == 9 && GetLastError() == SENTINEL,
            13,
        );
        require(
            GetTempPathW(5, buffer) == 9
                && output[..6] == [0, 0, 0, 0, 0, GUARD]
                && GetLastError() == SENTINEL,
            14,
        );
        require(
            GetTempPathW(8, buffer) == 9 && output[..8] == plain && output[8] == GUARD,
            15,
        );
        require(
            GetTempPathW(12, buffer) == 8
                && output[..9] == wide(b"C:\\TMPX\\\0")
                && output[9..13] == [0, 0, 0, GUARD],
            16,
        );
        require(
            SetEnvironmentVariableW(tmp.as_ptr(), wide(b"\0").as_ptr()) != 0,
            17,
        );
        output.fill(GUARD);
        SetLastError(SENTINEL);
        require(
            GetTempPathW(12, buffer) == 1 && output[0] == GUARD && GetLastError() == SENTINEL,
            18,
        );

        require(SetEnvironmentVariableW(tmp.as_ptr(), null()) != 0, 19);
        require(
            GetTempPathW(40, buffer) == 11 && output[..12] == wide(b"C:\\TempXYZ\\\0"),
            20,
        );
        require(SetEnvironmentVariableW(temp.as_ptr(), null()) != 0, 21);
        require(
            GetTempPathW(40, buffer) == 14 && output[..15] == wide(b"C:\\ProfileXYZ\\\0"),
            22,
        );
        require(SetEnvironmentVariableW(profile.as_ptr(), null()) != 0, 23);
        let length = GetTempPathW(100, buffer) as usize;
        require(
            length == 11
                && output[..length]
                    .iter()
                    .zip(b"C:\\WINDOWS\\")
                    .all(|(&unit, byte)| {
                        u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(byte))
                    }),
            24,
        );

        require(
            SetEnvironmentVariableW(tmp.as_ptr(), wide(b"c:/A/B/../C//\0").as_ptr()) != 0
                && GetTempPathW(50, buffer) == 7
                && output[..8] == wide(b"c:\\A\\C\\\0"),
            25,
        );
        require(
            SetEnvironmentVariableW(tmp.as_ptr(), wide(b"C:\\missing??\0").as_ptr()) != 0
                && GetTempPathW(50, buffer) == 13
                && output[..14] == wide(b"C:\\missing??\\\0"),
            26,
        );
        require(
            SetEnvironmentVariableW(tmp.as_ptr(), wide(b".\\cancel\\..\\missing\0").as_ptr()) != 0,
            27,
        );
        let mut current = [0u16; MAX_PATH];
        let mut count = GetCurrentDirectoryW(MAX_PATH as u32, current.as_mut_ptr()) as usize;
        require((3..MAX_PATH - 9).contains(&count), 28);
        if current[count - 1] != u16::from(b'\\') {
            current[count] = u16::from(b'\\');
            count += 1;
        }
        let tail = wide(b"missing\\\0");
        current[count..count + tail.len()].copy_from_slice(&tail);
        SetLastError(SENTINEL);
        require(
            GetTempPathW(MAX_PATH as u32, buffer) as usize == count + 8
                && output[..count + 9] == current[..count + 9]
                && GetLastError() == SENTINEL,
            29,
        );
    }
}

fn generated_name(name: &[u16], unique: u32) -> bool {
    if !(1..=0xffff).contains(&unique) || name[..5] != wide(b".\\dEa") {
        return false;
    }
    let mut parsed = 0;
    let mut at = 5;
    while let Ok(byte) = u8::try_from(name[at]) {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'A'..=b'F' => byte - b'A' + 10,
            _ => break,
        };
        parsed = parsed * 16 + u32::from(digit);
        at += 1;
        if at > 9 {
            return false;
        }
    }
    parsed == unique && name[at..at + 5] == wide(b".tmp\0")
}

unsafe fn seek(file: Handle) {
    unsafe {
        let mut written = 0;
        require(
            WriteFile(file, b"abcdef".as_ptr().cast(), 6, &mut written, null_mut()) != 0
                && written == 6,
            60,
        );
        SetLastError(SENTINEL);
        require(
            SetFilePointer(file, 2, null_mut(), 0) == 2 && GetLastError() == SENTINEL,
            61,
        );
        require(
            SetFilePointer(file, 1, null_mut(), 1) == 3 && GetLastError() == SENTINEL,
            62,
        );
        require(
            SetFilePointer(file, -1, null_mut(), 2) == 5 && GetLastError() == SENTINEL,
            63,
        );
        require(
            SetFilePointer(file, -7, null_mut(), 2) == u32::MAX && GetLastError() == 131,
            64,
        );
        let mut position = -1;
        require(
            SetFilePointerEx(file, 0, &mut position, 1) != 0 && position == 5,
            65,
        );
        let mut value = 0;
        let mut received = 0;
        require(
            ReadFile(file, (&raw mut value).cast(), 1, &mut received, null_mut()) != 0
                && received == 1
                && value == b'f',
            66,
        );

        let mut high = 0;
        SetLastError(SENTINEL);
        require(
            SetFilePointer(file, -1, &mut high, 0) == u32::MAX && high == 0 && GetLastError() == 0,
            67,
        );
        require(
            SetFilePointer(file, 1, null_mut(), 1) == u32::MAX && GetLastError() == 87,
            68,
        );
        require(
            SetFilePointerEx(file, 0, &mut position, 1) != 0 && position == i64::from(u32::MAX),
            69,
        );
        SetLastError(SENTINEL);
        require(
            SetFilePointer(file, 0, null_mut(), 1) == u32::MAX && GetLastError() == 0,
            70,
        );
        high = 1;
        SetLastError(SENTINEL);
        require(
            SetFilePointer(file, 0, &mut high, 0) == 0 && high == 1 && GetLastError() == SENTINEL,
            71,
        );
        require(
            SetFilePointer(file, 77, &mut high, 3) == u32::MAX && high == 1 && GetLastError() == 87,
            72,
        );
        require(
            SetFilePointerEx(file, 0, &mut position, 1) != 0 && position == 1i64 << 32,
            73,
        );
        require(
            SetFilePointerEx(file, -1, &mut position, 0) == 0
                && position == 1i64 << 32
                && GetLastError() == 131,
            74,
        );
        let mut size = -1;
        require(GetFileSizeEx(file, &mut size) != 0 && size == 6, 75);
    }
}

unsafe fn names() {
    unsafe {
        let mut first = [GUARD; MAX_PATH];
        let mut second = [GUARD; MAX_PATH];
        let dot = wide(b".\0");
        let prefix = wide(b"dEados\0");
        let result = first.as_mut_ptr();
        SetLastError(SENTINEL);
        require(
            GetTempFileNameW(dot.as_ptr(), prefix.as_ptr(), 0x1234001a, result) == 0x1a
                && first[..12] == wide(b".\\dEa1A.tmp\0")
                && first[12] == GUARD
                && GetLastError() == SENTINEL,
            40,
        );
        require(
            GetFileAttributesW(first.as_ptr()) == u32::MAX && GetLastError() == 2,
            41,
        );
        require(
            GetTempFileNameW(dot.as_ptr(), null(), 1, result) == 1
                && first[..8] == wide(b".\\1.tmp\0"),
            42,
        );
        require(
            GetTempFileNameW(wide(b"./\0").as_ptr(), prefix.as_ptr(), 1, result) == 1
                && first[..12] == wide(b"./\\dEa1.tmp\0"),
            43,
        );
        require(
            GetTempFileNameW(
                wide(b"missing-directory\0").as_ptr(),
                prefix.as_ptr(),
                1,
                result,
            ) == 0
                && GetLastError() == 267
                && first[..18] == wide(b"missing-directory\0"),
            44,
        );
        let mut too_long = [u16::from(b'a'); 249];
        too_long[248] = 0;
        first.fill(GUARD);
        require(
            GetTempFileNameW(too_long.as_ptr(), prefix.as_ptr(), 1, result) == 0
                && GetLastError() == 111
                && first[0] == GUARD,
            45,
        );
        require(
            GetTempFileNameW(dot.as_ptr(), wide(b"a?b\0").as_ptr(), 0, result) == 0
                && GetLastError() == 123
                && first[..5] == wide(b".\\a?b"),
            46,
        );

        SetLastError(SENTINEL);
        let a = GetTempFileNameW(dot.as_ptr(), prefix.as_ptr(), 0, result);
        if a == 0 {
            ExitProcess(0x10000 | GetLastError());
        }
        require(generated_name(&first, a) && GetLastError() == 0, 47);
        let file = CreateFileW(first.as_ptr(), 0xc0000000, 0, null(), 3, 0x80, null_mut());
        require(file as usize != usize::MAX, 48);
        let mut size = -1;
        require(GetFileSizeEx(file, &mut size) != 0 && size == 0, 49);
        seek(file);
        require(CloseHandle(file) != 0, 50);

        require(
            GetTempFileNameW(dot.as_ptr(), prefix.as_ptr(), a, second.as_mut_ptr()) == a
                && lstrcmpW(first.as_ptr(), second.as_ptr()) == 0,
            51,
        );
        let b = GetTempFileNameW(dot.as_ptr(), prefix.as_ptr(), 0x10000, second.as_mut_ptr());
        require(
            generated_name(&second, b) && a != b && GetLastError() == 0,
            52,
        );
        let file = CreateFileW(first.as_ptr(), 0x80000000, 0, null(), 3, 0x80, null_mut());
        require(
            file as usize != usize::MAX
                && GetFileSizeEx(file, &mut size) != 0
                && size == 6
                && CloseHandle(file) != 0,
            53,
        );
        require(
            DeleteFileW(first.as_ptr()) != 0 && DeleteFileW(second.as_ptr()) != 0,
            54,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        cwd();
        paths();
        names();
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
