//! Fills the writable C: volume to its limits, then checks and deletes the
//! same files when run again. Restart the guest with the same disk between
//! both runs. The exit status is zero, or the failed step times 1000 plus the
//! Win32 error. The volume must have free records and no `C:\limits` folder.
#![no_std]
#![no_main]
use core::{
    fmt::{self, Write},
    ptr::{null, null_mut},
};
use win32::*;

const DISK_FULL: u32 = 112;
const MIB: usize = 1 << 20;
// Includes transfers above and below the kernel's 1 MiB staging buffer.
const PIECES: [usize; 7] = [256 << 10, 4096, 3 * MIB, 64 << 10, 512, MIB, 777];
static mut BUFFER: [u8; 3 * MIB] = [0; 3 * MIB];

struct Text([u16; 160], usize);
impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for unit in text.encode_utf16() {
            if self.1 < self.0.len() - 1 {
                self.0[self.1] = unit;
                self.1 += 1;
            }
        }
        Ok(())
    }
}
fn text(arguments: fmt::Arguments<'_>) -> Text {
    let mut text = Text([0; 160], 0);
    let _ = text.write_fmt(arguments);
    text
}
macro_rules! say {
    ($($argument:tt)*) => {
        OutputDebugStringW(text(format_args!($($argument)*)).0.as_ptr())
    };
}

/// Differs between neighboring bytes, pages and files.
fn pattern(at: usize, file: u8) -> u8 {
    ((at >> 12) as u8).wrapping_mul(31) ^ (at as u8) ^ ((at >> 20) as u8) ^ file
}

unsafe fn need(ok: bool, step: u32) {
    if !ok {
        unsafe {
            let error = GetLastError();
            say!("limits: step {step} failed, error {error}");
            ExitProcess(step * 1000 + error.min(999));
        }
    }
}

unsafe fn open(path: &Text, write: bool, disposition: u32) -> Handle {
    let access = if write { 0xc000_0000 } else { 0x8000_0000 };
    unsafe { CreateFileW(path.0.as_ptr(), access, 1, null(), disposition, 0x80, null_mut()) }
}

unsafe fn length(file: Handle) -> usize {
    let mut length = 0;
    unsafe { need(GetFileSizeEx(file, &mut length) != 0, 1) };
    length as usize
}

/// Total and free bytes of C:.
unsafe fn space() -> (u64, u64) {
    let (mut available, mut total, mut free) = (0, 0, 0);
    let root = text(format_args!("C:\\"));
    unsafe {
        need(
            GetDiskFreeSpaceExW(root.0.as_ptr(), &mut available, &mut total, &mut free) != 0,
            2,
        );
    }
    (total, free)
}

unsafe fn check(path: &Text, expected: usize, id: u8, step: u32) {
    unsafe {
        let buffer = &mut *(&raw mut BUFFER);
        let file = open(path, false, 3);
        need(file as isize != -1, step);
        need(length(file) == expected, step + 1);
        let mut at = 0;
        for piece in PIECES.into_iter().cycle() {
            let count = piece.min(expected - at);
            if count == 0 {
                break;
            }
            let mut done = 0;
            buffer[..count].fill(0);
            let read = ReadFile(
                file,
                buffer.as_mut_ptr().cast(),
                count as u32,
                &mut done,
                null_mut(),
            );
            need(read != 0 && done as usize == count, step + 2);
            let same = (0..count).all(|i| buffer[i] == pattern(at + i, id));
            need(same, step + 3);
            at += count;
        }
        CloseHandle(file);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        // Let the desktop finish its own files before counting free records.
        Sleep(3000);
        let (total, free) = space();
        // C: also reports the read-only system files, well under 1 GiB.
        let limit = if total >= 5 << 30 { 8 * MIB } else { MIB };
        let folder = text(format_args!("C:\\limits"));
        let large = text(format_args!("C:\\limits\\large.bin"));
        let mapped = text(format_args!("C:\\limits\\mapped.bin"));
        let small = |index: u64| text(format_args!("C:\\limits\\{index}"));
        say!("limits: total {total}, free {free}, file limit {limit}");

        let previous = open(&large, false, 3);
        if previous as isize != -1 {
            CloseHandle(previous);
            check(&large, limit, 0, 10);
            check(&mapped, limit / 2, 1, 20);
            let mut files = 0;
            while DeleteFileW(small(files).0.as_ptr()) != 0 {
                files += 1;
            }
            need(DeleteFileW(large.0.as_ptr()) != 0, 30);
            need(DeleteFileW(mapped.0.as_ptr()) != 0, 31);
            need(RemoveDirectoryW(folder.0.as_ptr()) != 0, 32);
            let returned = (space().1 - free) / limit as u64;
            say!("limits: second run deleted {files} small files, {returned} records returned");
            need(returned == files + 3, 33);
            ExitProcess(0)
        }

        need(CreateDirectoryW(folder.0.as_ptr(), null()) != 0, 40);
        let buffer = &mut *(&raw mut BUFFER);
        let file = open(&large, true, 1);
        need(file as isize != -1, 41);
        let mut at = 0;
        for piece in PIECES.into_iter().cycle() {
            let count = piece.min(limit - at);
            if count == 0 {
                break;
            }
            for (i, byte) in buffer[..count].iter_mut().enumerate() {
                *byte = pattern(at + i, 0);
            }
            let mut done = 0;
            let data = buffer.as_ptr().cast();
            let written = WriteFile(file, data, count as u32, &mut done, null_mut());
            need(written != 0 && done as usize == count, 42);
            at += count;
        }
        // Neither a write nor a new end of file can pass the limit.
        let mut done = 0;
        let written = WriteFile(file, buffer.as_ptr().cast(), 1, &mut done, null_mut());
        need(written == 0 && GetLastError() == DISK_FULL, 43);
        need(SetFilePointerEx(file, limit as i64 + 1, null_mut(), 0) != 0, 44);
        need(SetEndOfFile(file) == 0 && GetLastError() == DISK_FULL, 45);
        need(length(file) == limit, 46);
        CloseHandle(file);
        check(&large, limit, 0, 10);

        let file = open(&mapped, true, 1);
        need(file as isize != -1, 50);
        let section = CreateFileMappingW(file, null(), 4, 0, limit as u32 + 4096, null());
        need(section.is_null() && length(file) == 0, 51);
        let section = CreateFileMappingW(file, null(), 4, 0, limit as u32 / 2, null());
        need(!section.is_null(), 52);
        let view = MapViewOfFile(section, 2, 0, 0, 0);
        need(!view.is_null(), 53);
        for i in 0..limit / 2 {
            view.cast::<u8>().add(i).write(pattern(i, 1));
        }
        need(FlushViewOfFile(view, 0) != 0, 54);
        need(UnmapViewOfFile(view) != 0, 55);
        CloseHandle(section);
        CloseHandle(file);
        check(&mapped, limit / 2, 1, 20);

        let mut files = 0;
        let error = loop {
            let file = open(&small(files), true, 1);
            if file as isize == -1 {
                break GetLastError();
            }
            CloseHandle(file);
            files += 1;
        };
        let left = space().1;
        say!("limits: first run created {files} small files, {left} bytes left");
        need(error == DISK_FULL && left == 0, 56);
        need(free / limit as u64 == files + 3, 57);
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
