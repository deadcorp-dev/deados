//! Compare ANSI file names, GetFileSize, GetSystemDirectoryW and
//! RemoveDirectoryW with Windows. With `+`, the probe works under
//! LOCALAPPDATA; otherwise under the current directory.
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

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn GetFileAttributesExW(name: *const u16, level: u32, output: *mut c_void) -> i32;
}

const SENTINEL: u32 = 0x711;
const MAX_PATH: usize = 260;
const FILL: u16 = 0x7777;
const INVALID: Handle = usize::MAX as Handle;
const GENERIC_RW: u32 = 0xc000_0000;
const BACKUP: u32 = 0x0200_0000;

const PATH_NOT_FOUND: u32 = 3;
const FILE_NOT_FOUND: u32 = 2;
const INVALID_PARAMETER: u32 = 87;
const INVALID_NAME: u32 = 123;
const RANGE: u32 = 206;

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

/// Runs `f` with the last error preset and returns its result and the last
/// error afterwards.
fn call<T>(f: impl FnOnce() -> T) -> (T, u32) {
    unsafe { SetLastError(SENTINEL) };
    let value = f();
    (value, unsafe { GetLastError() })
}

fn attributes(name: &[u16]) -> (u32, u32) {
    call(|| unsafe { GetFileAttributesW(name.as_ptr()) })
}

fn remove(name: &[u16]) -> (i32, u32) {
    call(|| unsafe { RemoveDirectoryW(name.as_ptr()) })
}

fn make(name: &[u16]) -> bool {
    unsafe { CreateDirectoryW(name.as_ptr(), null()) != 0 }
}

fn create(name: &[u16], bytes: usize) -> bool {
    static DATA: [u8; 4099] = [0x5a; 4099];
    unsafe {
        let file = CreateFileW(name.as_ptr(), GENERIC_RW, 0, null(), 1, 0x80, null_mut());
        let mut written = 0;
        let ok = file != INVALID
            && WriteFile(
                file,
                DATA.as_ptr().cast(),
                bytes as u32,
                &mut written,
                null_mut(),
            ) != 0
            && written as usize == bytes;
        CloseHandle(file);
        ok
    }
}

fn current_directory(output: &mut [u16; MAX_PATH]) -> usize {
    unsafe { GetCurrentDirectoryW(MAX_PATH as u32, output.as_mut_ptr()) as usize }
}

/// Moves into LOCALAPPDATA when the command line ends with `+`, then into a
/// fresh work directory.
unsafe fn enter() {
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
                1,
            );
        }
        require(make(&wide(b"fnsv\0")), 2);
        require(SetCurrentDirectoryW(wide(b"fnsv\0").as_ptr()) != 0, 3);
    }
}

static mut LONG: [u8; 70001] = [0; 70001];

/// An ANSI name of `length` bytes.
fn long_name(length: usize) -> *const u8 {
    let name = &raw mut LONG;
    unsafe {
        let bytes = &mut *name;
        bytes[..length].fill(b'a');
        bytes[length] = 0;
        bytes.as_ptr()
    }
}

/// NULL and empty names, conversion limits and decoding.
unsafe fn names() {
    unsafe {
        let empty_a = b"\0";
        let empty_w = [0u16];
        let missing = (u32::MAX, PATH_NOT_FOUND);
        require(call(|| GetFileAttributesA(null())) == missing, 10);
        require(call(|| GetFileAttributesA(empty_a.as_ptr())) == missing, 11);
        require(call(|| GetFileAttributesW(null())) == missing, 12);
        require(call(|| GetFileAttributesW(empty_w.as_ptr())) == missing, 13);
        let open = (INVALID, PATH_NOT_FOUND);
        require(
            call(|| CreateFileA(null(), 0x80, 7, null(), 3, 0x80, null_mut())) == open,
            14,
        );
        require(
            call(|| CreateFileA(empty_a.as_ptr(), 0x80, 7, null(), 3, 0x80, null_mut())) == open,
            15,
        );
        require(
            call(|| CreateFileW(null(), 0x80, 7, null(), 3, 0x80, null_mut())) == open,
            16,
        );
        require(
            call(|| CreateFileW(empty_w.as_ptr(), 0x80, 7, null(), 3, 0x80, null_mut())) == open,
            17,
        );
        require(
            call(|| SetCurrentDirectoryA(null())) == (0, INVALID_PARAMETER),
            18,
        );
        require(
            call(|| SetCurrentDirectoryA(empty_a.as_ptr())) == (0, INVALID_NAME),
            19,
        );
        require(
            call(|| SetCurrentDirectoryW(null())) == (0, INVALID_PARAMETER),
            20,
        );
        require(
            call(|| SetCurrentDirectoryW(empty_w.as_ptr())) == (0, INVALID_NAME),
            21,
        );
        for name in [null(), empty_w.as_ptr()] {
            let failed = (0, PATH_NOT_FOUND);
            require(call(|| RemoveDirectoryW(name)) == failed, 22);
            require(call(|| DeleteFileW(name)) == failed, 23);
            require(call(|| CreateDirectoryW(name, null())) == failed, 24);
            let mut data = [0u8; 36];
            require(
                call(|| GetFileAttributesExW(name, 0, data.as_mut_ptr().cast())) == failed,
                25,
            );
        }
        // An existing source with a NULL or empty target; ReplaceFileW checks
        // its two required names for NULL first.
        require(create(&wide(b"src.tmp\0"), 1), 26);
        let source = wide(b"src.tmp\0");
        for target in [null(), empty_w.as_ptr()] {
            require(
                call(|| MoveFileExW(source.as_ptr(), target, 0)) == (0, PATH_NOT_FOUND),
                27,
            );
        }
        let replace = |destination: *const u16, replacement: *const u16| {
            call(|| ReplaceFileW(destination, replacement, null(), 0, null_mut(), null_mut()))
        };
        require(
            replace(null(), source.as_ptr()) == (0, INVALID_PARAMETER),
            28,
        );
        require(
            replace(source.as_ptr(), null()) == (0, INVALID_PARAMETER),
            29,
        );
        require(
            replace(source.as_ptr(), empty_w.as_ptr()) == (0, PATH_NOT_FOUND),
            30,
        );
        require(call(|| DeleteFileW(source.as_ptr())) == (1, SENTINEL), 31);

        // Conversion limits apply before the Unicode entry point is called.
        for (length, error) in [
            (32767, INVALID_PARAMETER),
            (65534, INVALID_PARAMETER),
            (65535, RANGE),
            (70000, RANGE),
        ] {
            let name = long_name(length);
            require(call(|| GetFileAttributesA(name)) == (u32::MAX, error), 32);
            require(
                call(|| CreateFileA(name, 0x80, 7, null(), 3, 0x80, null_mut()))
                    == (INVALID, error),
                33,
            );
            require(call(|| SetCurrentDirectoryA(name)) == (0, error), 34);
        }
        // Absolute names that do not exist, just below and at MAX_PATH.
        let mut name = [0u8; 301];
        name[..3].copy_from_slice(b"C:\\");
        for index in 3..300 {
            name[index] = if index % 9 == 2 { b'\\' } else { b'q' };
        }
        name[299] = b'q';
        let mut name_w = [0u16; 301];
        for (index, byte) in name.iter().enumerate() {
            name_w[index] = u16::from(*byte);
        }
        for (length, error) in [(259, PATH_NOT_FOUND), (260, RANGE)] {
            let (a, w) = (name[length], name_w[length]);
            name[length] = 0;
            name_w[length] = 0;
            require(
                call(|| SetCurrentDirectoryA(name.as_ptr())) == (0, error),
                35,
            );
            require(
                call(|| SetCurrentDirectoryW(name_w.as_ptr())) == (0, error),
                36,
            );
            name[length] = a;
            name_w[length] = w;
        }
        name[300] = 0;
        require(call(|| GetFileAttributesA(name.as_ptr())) == missing, 37);

        // Bytes above 0x7f decode through the ANSI code page; the component
        // they form is removed again by `..`.
        let windows = attributes(&wide(b"C:\\Windows\0"));
        require(windows.0 != u32::MAX && windows.0 & 0x10 != 0, 38);
        let high = b"C:\\Windows\\\x80\xe9\x81\xff\\..\0";
        require(call(|| GetFileAttributesA(high.as_ptr())) == windows, 39);
        let mut before = [0; MAX_PATH];
        let length = current_directory(&mut before);
        require(
            call(|| SetCurrentDirectoryA(b"\x80\xe9\\..\0".as_ptr())) == (1, SENTINEL),
            40,
        );
        let mut after = [0; MAX_PATH];
        require(
            current_directory(&mut after) == length && after == before,
            41,
        );
    }
}

/// Dispositions through CreateFileA and the last error after each.
unsafe fn creation() {
    unsafe {
        let plain = b"plain.tmp\0";
        let open = |disposition: u32| {
            call(|| {
                let file = CreateFileA(
                    plain.as_ptr(),
                    GENERIC_RW,
                    0,
                    null(),
                    disposition,
                    0x80,
                    null_mut(),
                );
                if file != INVALID {
                    CloseHandle(file);
                }
                file != INVALID
            })
        };
        require(open(1) == (true, 0), 50);
        require(open(1) == (false, 80), 51);
        require(open(2) == (true, 183), 52);
        require(open(4) == (true, 183), 53);
        require(open(3) == (true, 0), 54);
        require(open(5) == (true, 0), 55);
        require(open(6) == (false, INVALID_PARAMETER), 56);
        let second = b"plain2.tmp\0";
        let file =
            call(|| CreateFileA(second.as_ptr(), GENERIC_RW, 0, null(), 4, 0x80, null_mut()));
        require(file.0 != INVALID && file.1 == 0, 57);
        CloseHandle(file.0);
        let second_w = wide(b"plain2.tmp\0");
        require(
            call(|| {
                CreateFileW(
                    second_w.as_ptr(),
                    GENERIC_RW,
                    0,
                    null(),
                    1,
                    0x80,
                    null_mut(),
                )
            }) == (INVALID, 80),
            58,
        );
        // A successful DeleteFileW leaves the last error unchanged.
        require(call(|| DeleteFileW(second_w.as_ptr())) == (1, SENTINEL), 59);
        let file = call(|| {
            CreateFileW(
                second_w.as_ptr(),
                GENERIC_RW,
                0,
                null(),
                3,
                0x80,
                null_mut(),
            )
        });
        require(file == (INVALID, FILE_NOT_FOUND), 60);
        let plain_w = wide(b"plain.tmp\0");
        let expected = attributes(&plain_w);
        require(expected.0 != u32::MAX && expected.0 & 0x10 == 0, 61);
        require(call(|| GetFileAttributesA(plain.as_ptr())) == expected, 62);
        require(
            call(|| GetFileAttributesA(b"missing.tmp\0".as_ptr())) == (u32::MAX, FILE_NOT_FOUND),
            63,
        );
        require(
            call(|| GetFileAttributesA(b"nodir\\x.tmp\0".as_ptr())) == (u32::MAX, PATH_NOT_FOUND),
            64,
        );
        require(
            call(|| SetCurrentDirectoryA(plain.as_ptr())) == (0, 267),
            65,
        );
        require(
            call(|| SetCurrentDirectoryA(b"missing\0".as_ptr())) == (0, FILE_NOT_FOUND),
            66,
        );
    }
}

unsafe fn sizes() {
    unsafe {
        let names = [
            wide(b"size0.tmp\0"),
            wide(b"size1.tmp\0"),
            wide(b"size2.tmp\0"),
        ];
        for (name, size) in names.iter().zip([0u32, 1, 4099]) {
            require(create(name, size as usize), 70);
            for access in [0x8000_0000, 0] {
                let file = CreateFileW(name.as_ptr(), access, 7, null(), 3, 0x80, null_mut());
                require(file != INVALID, 71);
                require(
                    call(|| GetFileSize(file, null_mut())) == (size, SENTINEL),
                    72,
                );
                let mut high = 0x5555_5555;
                require(
                    call(|| GetFileSize(file, &mut high)) == (size, SENTINEL),
                    73,
                );
                require(high == 0, 74);
                CloseHandle(file);
                // The handle value is no longer valid.
                let mut high = 0x5555_5555;
                require(call(|| GetFileSize(file, &mut high)) == (u32::MAX, 6), 75);
                require(high == 0x5555_5555, 76);
            }
            require(call(|| DeleteFileW(name.as_ptr())) == (1, SENTINEL), 77);
        }
        let mut high = 0x5555_5555;
        require(
            call(|| GetFileSize(null_mut(), &mut high)) == (u32::MAX, 6),
            78,
        );
        require(high == 0x5555_5555, 79);
        require(
            call(|| GetFileSize(GetCurrentProcess(), null_mut())) == (u32::MAX, 6),
            80,
        );
        let directory = CreateFileW(
            wide(b".\0").as_ptr(),
            0x80,
            7,
            null(),
            3,
            BACKUP,
            null_mut(),
        );
        require(directory != INVALID, 81);
        let mut high = 0x5555_5555;
        require(
            call(|| GetFileSize(directory, &mut high)) == (0, SENTINEL) && high == 0,
            82,
        );
        CloseHandle(directory);
    }
}

unsafe fn system_directory() {
    unsafe {
        let root = 0x7ffe_0030 as *const u16;
        let mut expected = [0u16; MAX_PATH + 12];
        let mut length = 0;
        while length < MAX_PATH && root.add(length).read() != 0 {
            expected[length] = root.add(length).read();
            length += 1;
        }
        require(length >= 3, 90);
        for unit in wide(b"\\system32") {
            expected[length] = unit;
            length += 1;
        }
        require(
            call(|| GetSystemDirectoryW(null_mut(), 0)) == (length as u32 + 1, SENTINEL),
            91,
        );
        for capacity in [0, 1, length - 1, length, length + 1, length + 2] {
            let mut output = [FILL; MAX_PATH + 12];
            let result = call(|| GetSystemDirectoryW(output.as_mut_ptr(), capacity as u32));
            if capacity <= length {
                require(result == (length as u32 + 1, SENTINEL), 92);
                require(output.iter().all(|unit| *unit == FILL), 93);
            } else {
                require(result == (length as u32, SENTINEL), 94);
                require(output[..length] == expected[..length], 95);
                require(
                    output[length] == 0 && output[length + 1..].iter().all(|u| *u == FILL),
                    96,
                );
            }
        }
    }
}

unsafe fn directories() {
    unsafe {
        let ok = (1, SENTINEL);
        let empty = wide(b"empty\0");
        require(make(&empty), 100);
        require(remove(&empty) == ok, 101);
        require(remove(&empty) == (0, FILE_NOT_FOUND), 102);
        require(
            remove(&wide(b"nothere\\child\0")) == (0, PATH_NOT_FOUND),
            103,
        );
        // Not empty, with a file and then with only a subdirectory.
        let full = wide(b"full\0");
        require(make(&full) && create(&wide(b"full\\f.tmp\0"), 1), 104);
        require(remove(&full) == (0, 145), 105);
        require(make(&wide(b"full\\sub\0")), 106);
        require(DeleteFileW(wide(b"full\\f.tmp\0").as_ptr()) != 0, 107);
        require(remove(&full) == (0, 145), 108);
        require(remove(&wide(b"full\\sub\0")) == ok, 109);
        require(remove(&full) == ok, 110);
        require(remove(&wide(b"plain.tmp\0")) == (0, 267), 111);
        // Trailing separators, dots and spaces.
        let trail = wide(b"trail\0");
        for (index, name) in [
            &wide(b"trail\\\0")[..],
            &wide(b"trail\\.\0"),
            &wide(b"trail \0"),
        ]
        .into_iter()
        .enumerate()
        {
            require(make(&trail), 112);
            require(remove(name) == ok, 113 + index as u32);
            require(attributes(&trail) == (u32::MAX, FILE_NOT_FOUND), 116);
        }
        let wild = wide(b"wild\0");
        require(make(&wild), 117);
        require(remove(&wide(b"wil*\0")) == (0, INVALID_NAME), 118);
        require(remove(&wild) == ok, 119);
        // The process's current directory, under several spellings.
        let current = wide(b"cwd\0");
        require(make(&current), 120);
        let mut absolute = [0u16; MAX_PATH];
        let length = current_directory(&mut absolute);
        require(length + 5 < MAX_PATH, 121);
        absolute[length..length + 5].copy_from_slice(&wide(b"\\cwd\0"));
        require(SetCurrentDirectoryW(current.as_ptr()) != 0, 122);
        require(remove(&absolute) == (0, 32), 123);
        require(remove(&wide(b".\0")) == (0, 32), 124);
        require(remove(&wide(b"..\\CWD\0")) == (0, 32), 125);
        require(SetCurrentDirectoryW(wide(b"..\0").as_ptr()) != 0, 126);
        require(remove(&current) == ok, 127);
        // Another handle without delete sharing blocks removal; a handle
        // that only reads attributes does not.
        let held = wide(b"held\0");
        require(make(&held), 128);
        let reader = CreateFileW(held.as_ptr(), 0x8000_0000, 3, null(), 3, BACKUP, null_mut());
        require(reader != INVALID, 129);
        require(remove(&held) == (0, 32), 130);
        CloseHandle(reader);
        let observer = CreateFileW(held.as_ptr(), 0x80, 3, null(), 3, BACKUP, null_mut());
        require(observer != INVALID, 131);
        require(remove(&held) == ok, 132);
        CloseHandle(observer);
        require(attributes(&held) == (u32::MAX, FILE_NOT_FOUND), 133);
        require(remove(&wide(b"C:\\\0")) == (0, 5), 134);
        // Extended prefix and forward slashes.
        let prefixed = wide(b"pfx\0");
        require(make(&prefixed), 135);
        let mut extended = [0u16; MAX_PATH + 8];
        extended[..4].copy_from_slice(&wide(b"\\\\?\\"));
        let length = current_directory(&mut absolute);
        extended[4..4 + length].copy_from_slice(&absolute[..length]);
        extended[4 + length..4 + length + 5].copy_from_slice(&wide(b"\\pfx\0"));
        require(remove(&extended) == ok, 136);
        require(make(&wide(b"fs\0")), 137);
        require(remove(&wide(b"./fs\0")) == ok, 138);
        require(remove(&wide(b"a/b\0")) == (0, PATH_NOT_FOUND), 139);
    }
}

unsafe fn leave() {
    unsafe {
        require(DeleteFileW(wide(b"plain.tmp\0").as_ptr()) != 0, 150);
        require(SetCurrentDirectoryW(wide(b"..\0").as_ptr()) != 0, 151);
        require(remove(&wide(b"fnsv\0")) == (1, SENTINEL), 152);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        enter();
        names();
        creation();
        sizes();
        system_directory();
        directories();
        leave();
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
