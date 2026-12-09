//! Sequential mapped-file and cold buffered-read regression.
//! The same PE runs on NT and DeadOS; strict mode checks DeadOS grouping.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};
const PAGE: usize = 4096;
const LEN: usize = 2 * 1024 * 1024 + 17;
const INVALID: Handle = usize::MAX as Handle;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn byte(i: usize) -> u8 {
    ((i * 17 + i / PAGE * 31 + 7) % 251) as u8
}
unsafe fn file(path: &[u16], access: u32, mode: u32) -> Handle {
    let h = unsafe { CreateFileW(path.as_ptr(), access, 7, null(), mode, 0x80, null_mut()) };
    require(h != INVALID && !h.is_null(), 1);
    h
}
unsafe fn alloc() -> *mut u8 {
    let p = unsafe { VirtualAlloc(null_mut(), LEN, 0x3000, 4).cast::<u8>() };
    require(!p.is_null(), 2);
    p
}
unsafe fn seed(path: &[u16]) {
    unsafe {
        let h = file(path, 0xc0000000, 1);
        let p = alloc();
        for i in 0..LEN {
            p.add(i).write(byte(i));
        }
        let mut done = 0;
        require(
            WriteFile(h, p.cast(), LEN as u32, &mut done, null_mut()) != 0 && done == LEN as u32,
            3,
        );
        require(FlushFileBuffers(h) != 0 && CloseHandle(h) != 0, 4);
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 5);
    }
}
unsafe fn working_set() -> usize {
    let mut m: ProcessMemory = unsafe { core::mem::zeroed() };
    let len = size_of::<ProcessMemory>() as u32;
    m.size = len;
    require(
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, len) } != 0,
        6,
    );
    m.working_set
}
unsafe fn scan(path: &[u16], strict: bool) {
    unsafe {
        let h = file(path, 0x80000000, 3);
        let s = CreateFileMappingW(h, null(), 2, 0, 0, null());
        require(!s.is_null(), 10);
        let p = MapViewOfFile(s, 4, 0, 0, 0).cast::<u8>();
        require(!p.is_null(), 11);
        let before = working_set();
        require(
            p.read_volatile() == byte(0) && p.add(PAGE).read_volatile() == byte(PAGE),
            12,
        );
        if strict {
            require(working_set().saturating_sub(before) >= 9 * PAGE, 13);
        }
        for i in 0..LEN {
            require(p.add(i).read_volatile() == byte(i), 14);
        }
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 15);
        for i in (0..LEN).step_by(PAGE).rev() {
            let last = (i + PAGE).min(LEN) - 1;
            require(
                p.add(i).read_volatile() == byte(i) && p.add(last).read_volatile() == byte(last),
                16,
            );
        }
        require(
            UnmapViewOfFile(p.cast()) != 0 && CloseHandle(s) != 0 && CloseHandle(h) != 0,
            17,
        );
        Sleep(500);
        let h = file(path, 0x80000000, 3);
        let out = alloc();
        let mut done = 0;
        require(
            ReadFile(h, out.cast(), LEN as u32, &mut done, null_mut()) != 0 && done == LEN as u32,
            18,
        );
        for i in 0..LEN {
            require(out.add(i).read() == byte(i), 19);
        }
        require(
            VirtualFree(out.cast(), 0, 0x8000) != 0 && CloseHandle(h) != 0,
            20,
        );
    }
}
/// One-shot storage error in a later page of a required cold group. The
/// ordinary read must not expose partially verified candidate bytes.
unsafe fn fault_buffered(path: &[u16]) {
    unsafe {
        seed(path);
        Sleep(1000);
        let h = file(path, 0x80000000, 3);
        let out = alloc();
        out.write_bytes(0x91, LEN);
        let mut done = 0;
        require(
            ReadFile(h, out.cast(), LEN as u32, &mut done, null_mut()) == 0 && done == 0,
            21,
        );
        for i in 0..LEN {
            require(out.add(i).read() == 0x91, 22);
        }
        require(SetFilePointerEx(h, 0, null_mut(), 0) != 0, 23);
        require(
            ReadFile(h, out.cast(), LEN as u32, &mut done, null_mut()) != 0 && done == LEN as u32,
            24,
        );
        for i in 0..LEN {
            require(out.add(i).read() == byte(i), 25);
        }
        require(
            VirtualFree(out.cast(), 0, 0x8000) != 0
                && CloseHandle(h) != 0
                && DeleteFileW(path.as_ptr()) != 0,
            26,
        );
    }
}
/// Disposable FAT16 image only: arm a one-shot write failure in the new
/// candidate extent. The first page is overwritten; the next page requires
/// a cold read of the old extent, which must retire the queued write first.
unsafe fn fault_write(path: &[u16]) {
    unsafe {
        let h = file(path, 0xc0000000, 3);
        let patch = [0x6d; PAGE];
        let mut done = 0;
        require(
            WriteFile(h, patch.as_ptr().cast(), PAGE as u32, &mut done, null_mut()) == 0
                && done == 0
                && GetLastError() == 1117,
            30,
        );
        let mut position = -1;
        require(SetFilePointerEx(h, 0, &mut position, 1) != 0 && position == 0, 31);
        let mut size = 0;
        require(GetFileSizeEx(h, &mut size) != 0 && size == LEN as i64, 32);
        // Candidate completion failure is not a recoverable source refusal.
        require(FlushFileBuffers(h) == 0 && GetLastError() == 1117, 33);
        require(CloseHandle(h) != 0, 34);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    let (mode, _) = command::argument(&tail[rest..]);
    require(!arg.is_empty(), 90);
    let path = command::terminated(&arg);
    unsafe {
        if mode.iter().copied().eq("seed".encode_utf16()) {
            seed(&path);
        } else if mode.iter().copied().eq("cleanup".encode_utf16()) {
            require(DeleteFileW(path.as_ptr()) != 0, 91);
        } else if mode.iter().copied().eq("fault-buffered".encode_utf16()) {
            fault_buffered(&path);
        } else if mode.iter().copied().eq("fault-write".encode_utf16()) {
            fault_write(&path);
        } else if mode.iter().copied().eq("fault-speculative".encode_utf16()) {
            seed(&path);
            scan(&path, false);
            require(DeleteFileW(path.as_ptr()) != 0, 27);
        } else {
            scan(&path, mode.iter().copied().eq("strict".encode_utf16()));
        }
        ExitProcess(0)
    }
}
