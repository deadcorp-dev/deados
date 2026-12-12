//! File attributes, copy and rename on a writable volume. Pass + to work
//! under LOCALAPPDATA instead of the current directory.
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
const INVALID: Handle = usize::MAX as Handle;
const GENERIC_RW: u32 = 0xc000_0000;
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
        require(make(&wide(b"attrsv\0")), 2);
        // NTFS can inherit NOT_CONTENT_INDEXED from the build directory.
        require(set(&wide(b"attrsv\0"), 0x80).0 == 1, 23);
        require(SetCurrentDirectoryW(wide(b"attrsv\0").as_ptr()) != 0, 3);
    }
}

const SRC: [u16; 6] = wide(b"a.bin\0");
const DST: [u16; 6] = wide(b"b.bin\0");
const DIR: [u16; 4] = wide(b"sub\0");
const CHILD: [u16; 10] = wide(b"sub\\b.bin\0");
const NEW: [u16; 6] = wide(b"moved\0");
const MOVED: [u16; 12] = wide(b"moved\\b.bin\0");

fn open(name: &[u16], access: u32, share: u32, disposition: u32, flags: u32) -> Handle {
    unsafe {
        CreateFileW(
            name.as_ptr(),
            access,
            share,
            null(),
            disposition,
            flags,
            null_mut(),
        )
    }
}

fn set(name: &[u16], attrs: u32) -> (i32, u32) {
    call(|| unsafe { SetFileAttributesW(name.as_ptr(), attrs) })
}

fn copy(from: &[u16], to: &[u16], fail: i32) -> (i32, u32) {
    call(|| unsafe { CopyFileW(from.as_ptr(), to.as_ptr(), fail) })
}

fn rename(from: &[u16], to: &[u16]) -> (i32, u32) {
    call(|| unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) })
}

fn basic(file: Handle) -> [u64; 5] {
    let mut io = IoStatusBlock::default();
    let mut output = [0; 5];
    require(
        unsafe { NtQueryInformationFile(file, &mut io, output.as_mut_ptr().cast(), 40, 4) } == 0,
        4,
    );
    output
}

fn write(file: Handle, data: &[u8]) {
    let mut count = 0;
    require(
        unsafe {
            WriteFile(
                file,
                data.as_ptr().cast(),
                data.len() as u32,
                &mut count,
                null_mut(),
            )
        } != 0
            && count as usize == data.len(),
        5,
    );
}

fn close(file: Handle) {
    require(unsafe { CloseHandle(file) } != 0, 6);
}

fn check_data(name: &[u16], time: u64) {
    let h = open(name, 0x80000000, 7, 3, 0);
    require(
        h != INVALID && unsafe { GetFileSize(h, null_mut()) } == 17 * 4096 + 3,
        7,
    );
    require(basic(h)[2] == time, 8);
    let mut block = [0u8; 4096];
    for i in 0..18 {
        let mut count = 0;
        require(
            unsafe { ReadFile(h, block.as_mut_ptr().cast(), 4096, &mut count, null_mut()) } != 0
                && count == if i == 17 { 3 } else { 4096 }
                && block[..count as usize].iter().all(|&b| b == i),
            9,
        );
    }
    close(h);
}

unsafe fn file_attributes() {
    unsafe {
        require(set(&SRC, 1) == (0, 2), 10);
        require(set(&wide(b"bad*\0"), 1) == (0, 123), 11);
        require(set(&wide(b"\0"), 0) == (0, 3), 12);
        let h = open(&SRC, GENERIC_RW, 0, 1, 1);
        require(h != INVALID && attributes(&SRC).0 == 0x21, 13);
        write(h, &[0; 4096]);
        for (attr, expected) in [(0, 0x80), (0x10, 0x80), (0x81, 1), (0x3127, 0x3127), (1, 1)] {
            require(
                set(&SRC, attr) == (1, SENTINEL) && attributes(&SRC).0 == expected,
                14,
            );
        }
        // An existing writer retains access after FILE_ATTRIBUTE_READONLY.
        for i in 1..17 {
            write(h, &[i; 4096]);
        }
        write(h, &[17; 3]);
        close(h);
        require(call(|| open(&SRC, 2, 7, 3, 0)) == (INVALID, 5), 15);
        require(call(|| DeleteFileW(SRC.as_ptr())) == (0, 5), 16);
        let h = open(&SRC, 0x10000, 7, 3, 0);
        let mut io = IoStatusBlock::default();
        let yes = 1u8;
        require(
            NtSetInformationFile(h, &mut io, (&raw const yes).cast(), 1, 13) as u32 == 0xc0000121,
            17,
        );
        let mut values = [0u64; 5];
        require(
            NtSetInformationFile(h, &mut io, values.as_ptr().cast(), 40, 4) as u32 == 0xc0000022,
            18,
        );
        close(h);
        let h = open(&SRC, 0x100, 7, 3, 0);
        require(
            NtSetInformationFile(h, &mut io, values.as_ptr().cast(), 36, 4) as u32 == 0xc0000004,
            19,
        );
        values[4] = 16;
        require(
            NtSetInformationFile(h, &mut io, values.as_ptr().cast(), 40, 4) as u32 == 0xc000000d,
            20,
        );
        values[4] = 0;
        values[2] = 120000000000000000;
        require(
            NtSetInformationFile(h, &mut io, values.as_ptr().cast(), 40, 4) == 0,
            21,
        );
        close(h);
        require(attributes(&SRC).0 & 1 == 1, 22);
    }
}

/// FILE_BASIC_INFORMATION can suppress and restore automatic updates for
/// one open description without changing the stored timestamp itself.
unsafe fn timestamps() {
    unsafe {
        let h = open(&DST, GENERIC_RW, 7, 1, 0);
        require(h != INVALID, 24);
        let change = |time: i64| {
            let values = [0i64, 0, time, 0, 0];
            let mut io = IoStatusBlock::default();
            NtSetInformationFile(h, &mut io, values.as_ptr().cast(), 40, 4)
        };
        let stamp = 120000000000000000;
        require(change(stamp) == 0 && change(-1) == 0, 25);
        require(change(-3) as u32 == 0xc000000d, 26);
        write(h, b"a");
        require(basic(h)[2] == stamp as u64, 27);
        require(change(-2) == 0, 28);
        write(h, b"b");
        require(basic(h)[2] != stamp as u64, 29);
        close(h);
        require(DeleteFileW(DST.as_ptr()) != 0, 48);
    }
}

unsafe fn copies() {
    unsafe {
        require(copy(&DST, &SRC, 0) == (0, 2), 30);
        require(set(&SRC, 0x2101).0 == 1, 31);
        require(
            copy(&SRC, &DST, 1) == (1, 0) && attributes(&DST).0 == 0x121,
            32,
        );
        check_data(&DST, 120000000000000000);
        require(copy(&SRC, &DST, 2) == (0, 80), 33);
        require(copy(&SRC, &DST, 0) == (0, 5), 34);
        require(set(&SRC, 0x80).0 == 1, 35);
        require(copy(&SRC, &wide(b"A.BIN\0"), 0) == (0, 32), 36);
        for attr in [2, 4] {
            require(set(&DST, attr).0 == 1 && copy(&SRC, &DST, 0) == (0, 5), 37);
        }
        check_data(&DST, 120000000000000000);
        require(set(&DST, 0x80).0 == 1, 38);
        let h = open(&DST, 0x80000000, 1, 3, 0);
        require(h != INVALID && copy(&SRC, &DST, 0) == (0, 32), 39);
        close(h);
        let h = open(&SRC, 0x80000000, 0, 3, 0);
        require(h != INVALID && copy(&SRC, &DST, 0) == (0, 32), 40);
        close(h);
        let h = open(&DST, 0x80000000, 7, 3, 0);
        require(h != INVALID && copy(&SRC, &DST, 0) == (1, 0), 41);
        close(h);
        check_data(&DST, 120000000000000000);
        require(
            set(&SRC, 2).0 == 1 && call(|| open(&SRC, GENERIC_RW, 7, 2, 0)) == (INVALID, 5),
            42,
        );
        require(call(|| open(&SRC, 2, 7, 5, 0)) == (INVALID, 87), 43);
        let h = open(&SRC, GENERIC_RW, 7, 5, 0);
        require(h != INVALID && GetFileSize(h, null_mut()) == 0, 44);
        close(h);
        require(attributes(&SRC).0 == 0x22, 45);
        require(copy(&SRC, &DST, 0) == (1, 0), 46);
        let h = open(&DST, GENERIC_RW, 7, 3, 0);
        require(h != INVALID && GetFileSize(h, null_mut()) == 0, 47);
        close(h);
    }
}

unsafe fn moves() {
    unsafe {
        require(make(&DIR), 50);
        require(
            copy(&DIR, &DST, 0) == (0, 5) && copy(&SRC, &DIR, 0) == (0, 5),
            51,
        );
        require(set(&DIR, 0x100) == (0, 87), 52);
        require(set(&DIR, 1) == (1, SENTINEL) && remove(&DIR) == (0, 5), 53);
        require(rename(&SRC, &DST) == (0, 183), 54);
        require(
            call(|| MoveFileExW(SRC.as_ptr(), DST.as_ptr(), 0)) == (0, 183),
            72,
        );
        require(rename(&wide(b".\0"), &NEW) == (0, 32), 73);
        require(rename(&SRC, &wide(b"missing\\a\0")) == (0, 3), 74);
        require(rename(&SRC, &SRC) == (1, SENTINEL), 55);
        require(set(&DST, 1).0 == 1, 56);
        require(
            call(|| MoveFileExW(SRC.as_ptr(), DST.as_ptr(), 1)) == (0, 5),
            57,
        );
        let h = open(&DST, 0x80000000, 3, 3, 0);
        require(h != INVALID && rename(&DST, &CHILD) == (0, 32), 58);
        close(h);
        require(
            rename(&DST, &CHILD) == (1, SENTINEL) && attributes(&CHILD).0 == 0x21,
            59,
        );
        require(remove(&DIR) == (0, 5), 60);
        let h = open(&CHILD, 0x80, 7, 3, 0);
        require(h != INVALID && rename(&DIR, &NEW) == (0, 5), 61);
        close(h);
        require(rename(&DIR, &wide(b"sub\\inner\0")) == (0, 87), 62);
        require(rename(&DIR, &NEW) == (1, SENTINEL), 63);
        require(
            attributes(&MOVED).0 == 0x21 && attributes(&NEW).0 == 0x11,
            64,
        );
        require(attributes(&CHILD) == (u32::MAX, 3), 65);
        require(
            set(&MOVED, 0x80).0 == 1 && DeleteFileW(MOVED.as_ptr()) != 0,
            66,
        );
        require(set(&NEW, 0).0 == 1 && remove(&NEW).0 == 1, 67);
        require(DeleteFileW(SRC.as_ptr()) != 0, 68);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        enter();
        timestamps();
        file_attributes();
        copies();
        moves();
        require(SetCurrentDirectoryW(wide(b"..\0").as_ptr()) != 0, 70);
        require(remove(&wide(b"attrsv\0")).0 == 1, 71);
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
