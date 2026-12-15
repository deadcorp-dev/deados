//! Guest-only x64 and x86 probe for verify_usb_write.py --unicode.
#![no_std]
#![no_main]

// The freestanding i386 build lowers array operations to C byte primitives.
#[cfg(target_arch = "x86")]
#[path = "../../user/msvcrt/src/memory.rs"]
mod memory;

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

fn path(text: &str) -> [u16; 64] {
    let mut name = [0; 64];
    let mut units = text.encode_utf16();
    for out in &mut name[..63] {
        let Some(unit) = units.next() else { break };
        *out = unit;
    }
    check(units.next().is_none(), 51);
    name
}

fn exists(name: &[u16; 64]) -> bool {
    unsafe { GetFileAttributesW(name.as_ptr()) != u32::MAX }
}

fn check_content(name: &[u16; 64], expected: &[u8; 5], code: u32) {
    unsafe {
        let file = CreateFileW(name.as_ptr(), 0x80000000, 7, null(), 3, 0, null_mut());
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

fn check_conversion(
    convert: unsafe extern "system" fn(*const u16, *mut u16, u32) -> u32,
    input: &[u16],
    expected: &[u16],
    code: u32,
) {
    let count = expected.iter().take_while(|&&u| u != 0).count() as u32;
    let mut buffer = [0; 260];
    for (out, &unit) in buffer.iter_mut().zip(input) {
        *out = unit;
    }
    unsafe {
        check(convert(input.as_ptr(), null_mut(), 0) == count + 1, code);
        check(
            convert(buffer.as_ptr(), buffer.as_mut_ptr(), count) == count + 1,
            code + 1,
        );
        check(buffer.iter().zip(input).all(|(a, b)| a == b), code + 2);
        check(
            convert(buffer.as_ptr(), buffer.as_mut_ptr(), count + 1) == count,
            code + 3,
        );
        check(
            buffer
                .iter()
                .zip(expected)
                .take(count as usize + 1)
                .all(|(a, b)| a == b),
            code + 4,
        );
    }
}

fn check_maximum_name(create: bool) {
    // 251 letters and an extension fill one VFAT component.
    let mut long = [120u16; 259];
    long[..3].copy_from_slice(&[68, 58, 92]);
    long[254..].copy_from_slice(&[46, 116, 120, 116, 0]);
    let short = path("D:\\XXXXXX~1.TXT");
    unsafe {
        if create {
            let f = CreateFileW(long.as_ptr(), 0x40000000, 7, null(), 1, 0, null_mut());
            check(f as isize != -1 && CloseHandle(f) != 0, 79);
        }
        check_conversion(GetShortPathNameW, &long, &short, 80);
        check_conversion(GetLongPathNameW, &short, &long, 85);
        for wildcard in [false, true] {
            if wildcard {
                long[253] = 63;
            }
            let mut data = core::mem::MaybeUninit::<FindData>::uninit();
            let search = FindFirstFileW(long.as_ptr(), data.as_mut_ptr());
            check(search as isize != -1, 90);
            long[253] = 120;
            let data = data.assume_init_ref();
            check(
                data.file_name.starts_with(&long[3..])
                    && data.alternate_name.starts_with(&short[3..16]),
                91,
            );
            check(FindClose(search) != 0, 92);
        }
    }
}

fn check_ansi_path(create: bool) {
    // Windows-1252 accented letters occupy one byte apiece.
    let long = b"D:\\r\xe9sum\xe9 final.txt\0";
    let short = b"D:\\R_SUM_~1.TXT\0";
    let mut buffer = [0u8; 64];
    unsafe {
        if create {
            let name = path("D:\\r\u{e9}sum\u{e9} final.txt");
            let file = CreateFileW(name.as_ptr(), 0x40000000, 7, null(), 1, 0, null_mut());
            check(file as isize != -1 && CloseHandle(file) != 0, 111);
        }
        let needed = long.len() as u32;
        check(
            GetShortPathNameA(long.as_ptr(), buffer.as_mut_ptr(), 64) == short.len() as u32 - 1
                && buffer.starts_with(short),
            112,
        );
        check(
            GetLongPathNameA(buffer.as_ptr(), null_mut(), 0) == needed,
            113,
        );
        check(
            GetLongPathNameA(buffer.as_ptr(), buffer.as_mut_ptr(), needed - 1) == needed
                && buffer.starts_with(short),
            114,
        );
        check(
            GetLongPathNameA(buffer.as_ptr(), buffer.as_mut_ptr(), needed) == needed - 1
                && buffer.starts_with(long),
            115,
        );
        let plain = b"D:\\NOTE.TXT\0";
        check(
            GetLongPathNameA(plain.as_ptr(), buffer.as_mut_ptr(), 64) == plain.len() as u32 - 1
                && buffer.starts_with(plain),
            116,
        );
        check(
            GetLongPathNameA(null(), buffer.as_mut_ptr(), 64) == 0 && GetLastError() == 87,
            117,
        );
        check(
            GetLongPathNameA(b"D:\\MISSING.TXT\0".as_ptr(), buffer.as_mut_ptr(), 64) == 0
                && GetLastError() == 2,
            118,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let imported = path("D:\\source-日本語.txt");
    let folder = path("D:\\Café 東京");
    let temp = path("D:\\Café 東京\\résumé.txt");
    // Split a surrogate pair across the first two VFAT records.
    let saved = path("D:\\Café 東京\\abcdefghijkl😀-Δelta.txt");
    let other = path("D:\\CAFÉ 東京\\ABCDEFGHIJKL😀-δELTA.TXT");
    let mask = path("D:\\CAFÉ 東京\\*-δelta.txt");
    let create = path("D:\\caf___~1\\r\u{e9}sum\u{e9}.txt");
    let old_alias = path("D:\\CAF___~1\\R_SUM_~1.TXT");
    let alias = path("D:\\caf___~1\\abcdef~1.txt");
    let short_mask = path("D:\\CAF___~1\\ABC*~1.TXT");
    check_content(&imported, b"input", 10);
    unsafe {
        let first = !exists(&folder);
        if first {
            check(CreateDirectoryW(folder.as_ptr(), null()) != 0, 20);
            let f = CreateFileW(create.as_ptr(), 0x40000000, 7, null(), 1, 0, null_mut());
            check(f as isize != -1, 21);
            let mut done = 0;
            check(
                WriteFile(f, b"hello".as_ptr().cast(), 5, &mut done, null_mut()) != 0,
                22,
            );
            check(done == 5 && CloseHandle(f) != 0, 23);
            check_content(&temp, b"hello", 60);
            check_content(&old_alias, b"hello", 63);
            check(MoveFileExW(old_alias.as_ptr(), saved.as_ptr(), 8) != 0, 24);
        }
        let short = path("D:\\CAF___~1\\ABCDEF~1.TXT");
        check_conversion(GetShortPathNameW, &saved, &short, 100);
        check_conversion(GetLongPathNameW, &alias, &saved, 105);
        check(
            GetLongPathNameW(old_alias.as_ptr(), null_mut(), 0) == 0 && GetLastError() == 2,
            110,
        );
        check_maximum_name(first);
        check_ansi_path(first);
        check(!exists(&temp) && !exists(&old_alias), 25);
        check_content(&alias, b"hello", 66);
        let held = CreateFileW(saved.as_ptr(), 0x80000000, 0, null(), 3, 0, null_mut());
        check(held as isize != -1, 69);
        let blocked = CreateFileW(alias.as_ptr(), 0x80000000, 7, null(), 3, 0, null_mut());
        check(blocked as isize == -1 && GetLastError() == 32, 70);
        check(CloseHandle(held) != 0, 71);
        check_content(&other, b"hello", 30);
        let duplicate = CreateFileW(other.as_ptr(), 0x40000000, 7, null(), 1, 0, null_mut());
        check(duplicate as isize == -1, 33);
        for mask in [mask, short_mask, alias] {
            let mut data = core::mem::MaybeUninit::<FindData>::uninit();
            let search = FindFirstFileW(mask.as_ptr(), data.as_mut_ptr());
            check(search as isize != -1, 40);
            let data = data.assume_init_ref();
            let actual = data.file_name.iter().copied().take_while(|&unit| unit != 0);
            let expected = saved
                .iter()
                .copied()
                .skip(folder.iter().take_while(|&&unit| unit != 0).count() + 1)
                .take_while(|&unit| unit != 0);
            check(data.size_low == 5 && actual.eq(expected), 41);
            let short = path("ABCDEF~1.TXT");
            check(data.alternate_name.starts_with(&short[..13]), 43);
            let mut next = core::mem::MaybeUninit::<FindData>::uninit();
            check(
                FindNextFileW(search, next.as_mut_ptr()) == 0 && GetLastError() == 18,
                44,
            );
            check(FindClose(search) != 0, 42);
        }
        ExitProcess(0)
    }
}
