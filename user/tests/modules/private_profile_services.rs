//! Identical Win32 profile fixture for Windows and a disposable DeadOS disk.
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
const SECTION: [u16; 6] = wide("Alpha");
const NAME: [u16; 5] = wide("Name");
const NUMBER: [u16; 7] = wide("Number");
const PERSIST: [u16; 8] = wide("Persist");
const WIDE: [u16; 5] = wide("Wide");
const BINARY: [u8; 4] = [0, 127, 128, 255];

const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut buffer = [0; N];
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        buffer[index] = bytes[index] as u16;
        index += 1;
    }
    buffer
}

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

fn same<T: PartialEq>(first: &[T], second: &[T]) -> bool {
    first.len() == second.len() && first.iter().zip(second).all(|(a, b)| a == b)
}

fn paths(name: &[u16]) -> ([u16; 512], [u8; 512]) {
    let mut w = [0u16; 512];
    let custom = wide::<24>("DEADOS_PROFILE_TEST_DIR");
    let local = wide::<13>("LOCALAPPDATA");
    let mut count = unsafe { GetEnvironmentVariableW(custom.as_ptr(), w.as_mut_ptr(), 512) };
    if count == 0 {
        count = unsafe { GetEnvironmentVariableW(local.as_ptr(), w.as_mut_ptr(), 512) };
    }
    let count = count as usize;
    require(count > 0 && count + name.len() + 2 < 508, 1);
    w[count] = b'\\' as u16;
    w[count + 1..count + 1 + name.len()].copy_from_slice(name);
    let mut a = [0; 512];
    for (out, &unit) in a.iter_mut().zip(w.iter()).take(count + 1 + name.len()) {
        require(unit < 128, 2);
        *out = unit as u8;
    }
    (w, a)
}

fn seed(path: *const u16, bytes: &[u8], code: u32) {
    unsafe {
        let file = CreateFileW(path, 0x40000000, 0, null(), 1, 0x80, null_mut());
        require(file.addr() != usize::MAX, code);
        let mut written = 0;
        require(
            WriteFile(
                file,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                &mut written,
                null_mut(),
            ) != 0
                && written as usize == bytes.len()
                && CloseHandle(file) != 0,
            code + 1,
        );
    }
}

fn raw(path: *const u16, output: &mut [u8]) -> usize {
    unsafe {
        let file = CreateFileW(path, 0x80000000, 7, null(), 3, 0x80, null_mut());
        require(file.addr() != usize::MAX, 87);
        let mut read = 0;
        require(
            ReadFile(
                file,
                output.as_mut_ptr().cast(),
                output.len() as u32,
                &mut read,
                null_mut(),
            ) != 0
                && CloseHandle(file) != 0,
            88,
        );
        read as usize
    }
}

fn verify_only() -> bool {
    let mut at = unsafe { GetCommandLineW() };
    loop {
        match unsafe { at.read() } {
            0 => return false,
            32 if unsafe { at.add(1).read() } == u16::from(b'+') => return true,
            _ => at = unsafe { at.add(1) },
        }
    }
}

fn persist(w: *const u16, a: *const u8) {
    unsafe {
        require(
            GetPrivateProfileIntW(SECTION.as_ptr(), PERSIST.as_ptr(), 0, w) == 64,
            89,
        );
        let mut data = [1u8; 4];
        require(
            GetPrivateProfileStructA(
                b"Binary\0".as_ptr(),
                b"Value\0".as_ptr(),
                data.as_mut_ptr().cast(),
                4,
                a,
            ) != 0
                && same(&data, &BINARY),
            90,
        );
    }
}

unsafe extern "system" fn worker(path: *mut c_void) -> u32 {
    let key = wide::<7>("Worker");
    let data = wide::<3>("42");
    if unsafe {
        WritePrivateProfileStringW(SECTION.as_ptr(), key.as_ptr(), data.as_ptr(), path.cast())
    } == 0
    {
        1
    } else {
        0
    }
}

fn check_edge() {
    let (path, _) = paths(&wide::<30>("deados-profile-7bf5c0.eof.ini")[..29]);
    let tail = wide::<5>("Tail");
    let section = wide::<10>("Number=7\0\0");
    let rejected = wide::<3>("10");
    let file = path.as_ptr();
    seed(file, b"[Tail]", 51);
    unsafe {
        require(
            WritePrivateProfileSectionW(tail.as_ptr(), section.as_ptr(), file) != 0
                && GetPrivateProfileIntW(tail.as_ptr(), NUMBER.as_ptr(), 0, file) == 7,
            53,
        );
        let held = CreateFileW(file, 0x80000000, 1, null(), 3, 0x80, null_mut());
        require(held.addr() != usize::MAX, 54);
        require(
            WritePrivateProfileStringW(tail.as_ptr(), NUMBER.as_ptr(), rejected.as_ptr(), file)
                == 0
                && GetLastError() == 32,
            55,
        );
        require(
            CloseHandle(held) != 0
                && GetPrivateProfileIntW(tail.as_ptr(), NUMBER.as_ptr(), 0, file) == 7,
            56,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    let (path, ansi) = paths(&wide::<26>("deados-profile-7bf5c0.ini")[..25]);
    let w = path.as_ptr();
    let a = ansi.as_ptr();
    if verify_only() {
        persist(w, a);
        unsafe { ExitProcess(0) };
    }
    let mut text = [0x58u16; 80];
    let out = text.as_mut_ptr();
    let default = wide::<10>("Default  ");
    unsafe {
        let found = GetPrivateProfileStringW(
            SECTION.as_ptr(),
            NAME.as_ptr(),
            default.as_ptr(),
            out,
            80,
            w,
        );
        require(
            found == 7 && GetLastError() == 2 && same(&text[..8], &wide::<8>("Default")),
            10,
        );
    }
    seed(
        w,
        b"; keep comment\r\n[ Alpha ]\r\nName = 'first value' \r\nNumber=0x2a\r\n\
          Negative=-12\r\nEmpty=\r\nGarbage=none\r\nPartial=17x\r\n\
          [ALPHA]\r\nName=duplicate\r\n[Other]\r\nUnchanged=1\r\n",
        11,
    );
    unsafe {
        SetLastError(SENTINEL);
        require(
            GetPrivateProfileStringW(SECTION.as_ptr(), NAME.as_ptr(), null(), out, 80, w) == 11
                && GetLastError() == 0
                && same(&text[..12], &wide::<12>("first value")),
            13,
        );
        require(
            GetPrivateProfileStringW(SECTION.as_ptr(), NAME.as_ptr(), null(), out, 5, w) == 4
                && GetLastError() == 234
                && same(&text[..5], &wide::<5>("firs")),
            14,
        );
        require(
            GetPrivateProfileStringW(null(), null(), null(), out, 80, w) == 18
                && same(&text[..19], &wide::<19>("Alpha\0ALPHA\0Other\0\0")),
            15,
        );
        require(
            GetPrivateProfileStringW(null(), null(), null(), out, 4, w) == 2
                && GetLastError() == 234
                && same(&text[..4], &wide::<4>("Al\0\0")),
            16,
        );
        require(
            GetPrivateProfileStringW(SECTION.as_ptr(), null(), null(), out, 80, w) == 43
                && same(
                    &text[..44],
                    &wide::<44>("Name\0Number\0Negative\0Empty\0Garbage\0Partial\0"),
                ),
            17,
        );
        require(
            GetPrivateProfileIntW(SECTION.as_ptr(), NUMBER.as_ptr(), -4, w) == 42,
            18,
        );
        require(
            GetPrivateProfileIntA(b"alpha\0".as_ptr(), b"Negative\0".as_ptr(), 4, a)
                == (-12i32) as u32,
            19,
        );
        require(
            GetPrivateProfileIntA(b"alpha\0".as_ptr(), b"Partial\0".as_ptr(), 4, a) == 17,
            20,
        );
        require(
            GetPrivateProfileIntA(b"alpha\0".as_ptr(), b"Empty\0".as_ptr(), 4, a) == 4
                && GetLastError() == 0,
            21,
        );
        require(
            GetPrivateProfileIntA(b"alpha\0".as_ptr(), b"Garbage\0".as_ptr(), 4, a) == 0,
            22,
        );
        require(
            GetPrivateProfileIntA(b"alpha\0".as_ptr(), b"Missing\0".as_ptr(), 4, a) == 4
                && GetLastError() == 2,
            23,
        );

        SetLastError(SENTINEL);
        let updated = wide::<8>("updated");
        require(
            WritePrivateProfileStringW(SECTION.as_ptr(), NAME.as_ptr(), updated.as_ptr(), w) != 0
                && GetLastError() == SENTINEL,
            24,
        );
        let euro = wide::<5>("Euro");
        require(
            WritePrivateProfileStringA(
                b"Alpha\0".as_ptr(),
                b"Euro\0".as_ptr(),
                b"\x80 caf\xe9\0".as_ptr(),
                a,
            ) != 0,
            25,
        );
        require(
            GetPrivateProfileStringW(SECTION.as_ptr(), euro.as_ptr(), null(), out, 80, w) == 6
                && same(&text[..7], &[0x20ac, 32, 99, 97, 102, 233, 0]),
            26,
        );
        require(
            WritePrivateProfileStringW(SECTION.as_ptr(), NAME.as_ptr(), null(), w) != 0,
            27,
        );
        require(
            GetPrivateProfileIntW(SECTION.as_ptr(), NUMBER.as_ptr(), 0, w) == 42,
            28,
        );
        require(
            GetPrivateProfileStringW(
                SECTION.as_ptr(),
                NAME.as_ptr(),
                default.as_ptr(),
                out,
                80,
                w,
            ) == 7
                && GetLastError() == 2,
            29,
        );
        let replacement = wide::<21>("Name=next\0Number=21\0\0");
        require(
            WritePrivateProfileSectionW(SECTION.as_ptr(), replacement.as_ptr(), w) != 0
                && GetPrivateProfileIntW(SECTION.as_ptr(), NUMBER.as_ptr(), 0, w) == 21,
            30,
        );
        let mut bytes = [0u8; 512];
        let length = raw(w, &mut bytes);
        require(
            bytes[..length]
                .windows(14)
                .any(|line| same(line, b"; keep comment"))
                && bytes[..length]
                    .windows(11)
                    .any(|line| same(line, b"Unchanged=1")),
            31,
        );

        let bsec = b"Binary\0".as_ptr();
        let bkey = b"Value\0".as_ptr();
        require(
            WritePrivateProfileStructA(bsec, bkey, BINARY.as_ptr().cast(), 4, a) != 0,
            32,
        );
        let mut encoded = [0u8; 16];
        require(
            GetPrivateProfileStringA(bsec, bkey, null(), encoded.as_mut_ptr(), 16, a) == 10
                && same(&encoded[..11], b"007F80FFFE\0"),
            33,
        );
        let mut data = [0u8; 4];
        require(
            GetPrivateProfileStructA(bsec, bkey, data.as_mut_ptr().cast(), 3, a) == 0
                && GetLastError() == 24,
            34,
        );
        require(
            WritePrivateProfileStringA(bsec, bkey, b"007F80FFFF\0".as_ptr(), a) != 0,
            35,
        );
        require(
            GetPrivateProfileStructA(bsec, bkey, data.as_mut_ptr().cast(), 4, a) == 0
                && GetLastError() == 13
                && same(&data, &BINARY),
            36,
        );
        let bin = wide::<7>("Binary");
        let val = wide::<6>("Value");
        require(
            WritePrivateProfileStructW(bin.as_ptr(), val.as_ptr(), BINARY.as_ptr().cast(), 4, w)
                != 0,
            37,
        );
        require(
            GetPrivateProfileStructW(bin.as_ptr(), val.as_ptr(), data.as_mut_ptr().cast(), 4, w)
                != 0,
            38,
        );

        let two = wide::<3>("64");
        let thread = CreateThread(null(), 0, Some(worker), w.cast_mut().cast(), 0, null_mut());
        require(!thread.is_null(), 39);
        require(
            WritePrivateProfileStringW(SECTION.as_ptr(), PERSIST.as_ptr(), two.as_ptr(), w) != 0,
            40,
        );
        let mut code = 1;
        let work_key = wide::<7>("Worker");
        require(
            WaitForSingleObject(thread, 10000) == 0
                && GetExitCodeThread(thread, &mut code) != 0
                && code == 0
                && CloseHandle(thread) != 0,
            41,
        );
        require(
            GetPrivateProfileIntW(SECTION.as_ptr(), work_key.as_ptr(), 0, w) == 42,
            42,
        );
    }
    let (unicode, _) = paths(&wide::<27>("deados-profile-7bf5c0.wini")[..26]);
    seed(
        unicode.as_ptr(),
        b"\xff\xfe[\0W\0i\0d\0e\0]\0\r\0\n\0N\0a\0m\0e\0=\0x\0\r\0\n\0",
        44,
    );
    unsafe {
        let value = [0x3a9u16, 0xd83d, 0xde03, 0];
        require(
            WritePrivateProfileStringW(
                WIDE.as_ptr(),
                NAME.as_ptr(),
                value.as_ptr(),
                unicode.as_ptr(),
            ) != 0,
            46,
        );
        require(
            GetPrivateProfileStringW(
                WIDE.as_ptr(),
                NAME.as_ptr(),
                null(),
                out,
                80,
                unicode.as_ptr(),
            ) == 3
                && same(&text[..4], &value),
            47,
        );
        let mut bytes = [0u8; 256];
        require(
            raw(unicode.as_ptr(), &mut bytes) > 2 && same(&bytes[..2], &[0xff, 0xfe]),
            48,
        );
        let (created, created_a) = paths(&wide::<30>("deados-profile-7bf5c0.new.ini")[..29]);
        require(
            WritePrivateProfileStringA(
                b"A\0".as_ptr(),
                b"one\0".as_ptr(),
                b"1\0".as_ptr(),
                created_a.as_ptr(),
            ) != 0
                && GetPrivateProfileIntW(
                    wide::<2>("A").as_ptr(),
                    wide::<4>("one").as_ptr(),
                    0,
                    created.as_ptr(),
                ) == 1,
            49,
        );
        require(
            WritePrivateProfileSectionA(b"A\0".as_ptr(), null(), created_a.as_ptr()) != 0
                && GetPrivateProfileIntA(b"A\0".as_ptr(), b"one\0".as_ptr(), 6, created_a.as_ptr())
                    == 6,
            50,
        );
        persist(w, a);
        check_edge();
        ExitProcess(0)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, byte: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe { dst.cast::<u8>().add(i).write_volatile(byte as u8) };
    }
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, count: usize) -> *mut c_void {
    for i in 0..count {
        let byte = unsafe { src.cast::<u8>().add(i).read_volatile() };
        unsafe { dst.cast::<u8>().add(i).write_volatile(byte) };
    }
    dst
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
