//! Mandatory transfer and section admission with live clean cache pressure.
//! The "section" mode additionally selects a low-RAM-specific commitment.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, *};

const PAGE: usize = 4096;
const CACHE: usize = 1024 * 1024;
const LARGE: usize = 2 * CACHE + 17;
const INVALID: Handle = usize::MAX as Handle;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn path(stem: &[u16], suffix: &str) -> Vec<u16> {
    let mut p = stem.to_vec();
    p.extend(suffix.encode_utf16());
    p.push(0);
    p
}
unsafe fn open(path: &[u16], mode: u32) -> Handle {
    let f = unsafe { CreateFileW(path.as_ptr(), 0xc0000000, 7, null(), mode, 0x80, null_mut()) };
    require(!f.is_null() && f != INVALID, 1);
    f
}
unsafe fn seek(f: Handle, offset: usize, code: u32) {
    require(unsafe { SetFilePointerEx(f, offset as i64, null_mut(), 0) } != 0, code);
}
unsafe fn put(f: Handle, p: *const u8, len: usize, code: u32) {
    let mut done = 0;
    require(unsafe { WriteFile(f, p.cast(), len as u32, &mut done, null_mut()) } != 0
        && done as usize == len, code);
}
unsafe fn get(f: Handle, p: *mut u8, len: usize, code: u32) {
    let mut done = 0;
    require(unsafe { ReadFile(f, p.cast(), len as u32, &mut done, null_mut()) } != 0
        && done as usize == len, code);
}
unsafe fn buffer(len: usize) -> *mut u8 {
    let p = unsafe { VirtualAlloc(null_mut(), len, 0x3000, 4).cast::<u8>() };
    require(!p.is_null(), 2);
    p
}
unsafe fn close(f: Handle, code: u32) {
    require(unsafe { CloseHandle(f) } != 0, code);
}
fn pattern(i: usize, n: usize) -> u8 {
    ((i * 17 + i / PAGE * 31 + 61 * n) % 251) as u8
}
unsafe fn mapping(f: Handle, size: usize, code: u32) -> Handle {
    let m = unsafe { CreateFileMappingW(f, null(), 4, 0, size as u32, null()) };
    require(!m.is_null(), code);
    m
}
unsafe fn run(stem: &[u16], orphan: &[u16], section: bool) {
    unsafe {
        let target_path = path(stem, "-target.bin");
        let target = open(&target_path, 1);
        seek(target, LARGE - 1, 3);
        put(target, &0x51, 1, 4);
        seek(target, 0, 5);
        put(target, &0x71, 1, 5);

        let dirty_path = path(stem, "-dirty.bin");
        let dirty_file = open(&dirty_path, 1);
        let initial = [0x33; PAGE];
        put(dirty_file, initial.as_ptr(), initial.len(), 6);
        let dirty_section = mapping(dirty_file, 0, 7);
        let dirty = MapViewOfFile(dirty_section, 2, 0, 0, PAGE).cast::<u8>();
        let copy = MapViewOfFile(dirty_section, 1, 0, 0, PAGE).cast::<u8>();
        require(!dirty.is_null() && !copy.is_null(), 8);
        copy.write_volatile(0x8a);
        dirty.write_volatile(0x72);

        // Keep an unlinked old identity alive throughout the pressure.
        // Supply a DOSFS stem for DeadOS; NT's native replacement can use
        // the same volume as the other test files.
        let old_path = path(orphan, "-old.bin");
        let replacement = path(orphan, "-replacement.bin");
        let old = open(&old_path, 1);
        put(old, initial.as_ptr(), initial.len(), 9);
        let new = open(&replacement, 1);
        put(new, b"new data".as_ptr(), 8, 10);
        close(new, 11);
        require(ReplaceFileW(old_path.as_ptr(), replacement.as_ptr(), null(), 0, null_mut(), null_mut()) != 0, 12);

        // Allow the Run launcher to retire before creating the live cache.
        Sleep(500);
        let p = buffer(CACHE);
        let mut ballast = [null_mut(); 3];
        for (n, f) in ballast.iter_mut().enumerate() {
            *f = open(&path(stem, ["-a.bin", "-b.bin", "-c.bin"][n]), 1);
            for i in 0..CACHE {
                p.add(i).write(pattern(i, n));
            }
            put(*f, p, CACHE, 13);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 14);

        if section {
            let mut info = PerformanceInformation::default();
            require(K32GetPerformanceInfo(&mut info, size_of::<PerformanceInformation>() as u32) != 0, 15);
            // Select more than ordinary free RAM but less than raw free
            // PFNs, leaving the bounded paging pool out of the commitment.
            let pages = info.physical_available.saturating_sub(64).min(2048);
            require(pages >= LARGE.div_ceil(PAGE), 16);
            let size = pages * PAGE;
            let s = mapping(target, size, 20);
            let view = MapViewOfFile(s, 2, 0, 0, size).cast::<u8>();
            require(!view.is_null(), 21);
            require(view.read_volatile() == 0x71 && view.add(LARGE-1).read_volatile() == 0x51, 22);
            require(view.add(size-1).read_volatile() == if size == LARGE { 0x51 } else { 0 }, 23);
            require(UnmapViewOfFile(view.cast()) != 0, 24);
            close(s, 25);
        } else {
            // The mandatory snapshot is larger than the 1 MiB arena.
            // Holding otherwise reloadable cache frames must not prevent
            // admission when those frames can satisfy the deficit.
            let out = buffer(LARGE);
            seek(target, 0, 17);
            get(target, out, LARGE, 20);
            for i in 0..LARGE {
                let expected = if i == 0 { 0x71 } else if i == LARGE-1 { 0x51 } else { 0 };
                require(out.add(i).read() == expected, 21);
            }
            require(VirtualFree(out.cast(), 0, 0x8000) != 0, 22);
        }

        require(dirty.read_volatile() == 0x72 && copy.read_volatile() == 0x8a, 30);
        require(FlushViewOfFile(dirty.cast(), PAGE) != 0 && FlushFileBuffers(dirty_file) != 0, 31);
        require(UnmapViewOfFile(copy.cast()) != 0 && UnmapViewOfFile(dirty.cast()) != 0, 32);
        close(dirty_section, 33);
        close(dirty_file, 34);
        let mut old_bytes = [0; PAGE];
        seek(old, 0, 35);
        get(old, old_bytes.as_mut_ptr(), PAGE, 35);
        require(old_bytes == initial, 36);
        close(old, 37);
        let current = open(&old_path, 3);
        let mut current_bytes = [0; 8];
        get(current, current_bytes.as_mut_ptr(), 8, 38);
        require(&current_bytes == b"new data", 39);
        close(current, 40);

        let p = buffer(CACHE);
        for (n, f) in ballast.into_iter().enumerate() {
            seek(f, 0, 41);
            get(f, p, CACHE, 42);
            for i in 0..CACHE {
                require(p.add(i).read() == pattern(i, n), 43);
            }
            close(f, 44);
            require(DeleteFileW(path(stem, ["-a.bin", "-b.bin", "-c.bin"][n]).as_ptr()) != 0, 45);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 46);
        close(target, 47);
        require(DeleteFileW(target_path.as_ptr()) != 0 && DeleteFileW(dirty_path.as_ptr()) != 0
            && DeleteFileW(old_path.as_ptr()) != 0, 48);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (stem, used) = command::argument(tail);
    let tail = &tail[used..];
    let (mode, used) = command::argument(tail);
    let (orphan, _) = command::argument(&tail[used..]);
    require(!stem.is_empty() && !orphan.is_empty(), 90);
    unsafe {
        run(&stem, &orphan, mode.iter().copied().eq("section".encode_utf16()));
        ExitProcess(0)
    }
}
