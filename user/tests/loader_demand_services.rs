//! Eager loader admission and rollback while clean file-cache PFNs are live.
//! Pressure modes use the disposable 80 MiB guest's 65,535 paging slots.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const PAGE: usize = 4096;
const CACHE: usize = 1024 * 1024;
const INVALID: Handle = usize::MAX as Handle;
fn require(ok: bool, code: u32) {
    if !ok { unsafe { ExitProcess(code) } }
}
fn path(stem: &[u16], n: usize) -> Vec<u16> {
    let mut p = stem.to_vec();
    p.extend(["-a.bin","-b.bin","-c.bin"][n].encode_utf16());
    p.push(0);
    p
}
fn byte(i: usize, n: usize) -> u8 {
    ((i * 17 + i / PAGE * 31 + n * 13) % 251) as u8
}
unsafe fn buffer(len: usize) -> *mut u8 {
    let p = unsafe { VirtualAlloc(null_mut(), len, 0x3000, 4).cast::<u8>() };
    require(!p.is_null(), 1);
    p
}
unsafe fn process() {
    unsafe {
        let mut exe = [0u16; 512];
        let n = GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) as usize;
        require(n != 0 && n < exe.len(), 20);
        let mut line: Vec<u16> = "\"".encode_utf16().collect();
        line.extend_from_slice(&exe[..n]);
        line.extend("\" child".encode_utf16());
        line.push(0);
        let mut child = ProcessInformation::new();
        require(CreateProcessW(exe.as_ptr(), line.as_mut_ptr(), null(), null(), 0, 0,
            null(), null(), &StartupInfo::new(), &mut child) != 0, 21);
        require(CloseHandle(child.thread) != 0 && WaitForSingleObject(child.process, 30000) == 0, 22);
        let mut code = 0;
        require(GetExitCodeProcess(child.process, &mut code) != 0 && code == 0x5a, 23);
        require(CloseHandle(child.process) != 0, 24);
    }
}
unsafe fn library() {
    unsafe {
        let name = wide("loader-pressure.dll");
        for _ in 0..2 {
            let dll = LoadLibraryExW(name.as_ptr(), null_mut(), 0);
            require(!dll.is_null(), 30);
            type Probe = unsafe extern "system" fn() -> u32;
            let address = GetProcAddress(dll, b"Probe\0".as_ptr().cast());
            require(!address.is_null(), 31);
            let probe: Probe = core::mem::transmute(address);
            require(probe() == 0 && probe() == 0x6237, 32);
            require(FreeLibrary(dll) != 0, 33);
            require(GetModuleHandleW(name.as_ptr()).is_null(), 34);
        }
    }
}
unsafe fn rejected() {
    unsafe {
        let name = wide("loader-fail.dll");
        require(LoadLibraryExW(name.as_ptr(), null_mut(), 0).is_null() && GetLastError() == 1114, 40);
        require(GetModuleHandleW(name.as_ptr()).is_null(), 41);
        // A valid image with the same footprint must load after rollback.
        library();
    }
}
unsafe fn resource() {
    unsafe {
        let name = wide("loader-resource.dll");
        let data = LoadLibraryExW(name.as_ptr(), null_mut(), 0x60);
        require(!data.is_null(), 50);
        require(GetModuleHandleW(name.as_ptr()).is_null(), 51);
        let base = (data as usize & !3) as *const u8;
        require(base.read_volatile() == b'M' && base.add(1).read_volatile() == b'Z', 52);
        require(FreeLibrary(data) != 0, 53);
    }
}
unsafe fn run(stem: &[u16], mode: &[u16]) {
    unsafe {
        Sleep(500);
        let p = buffer(CACHE);
        let mut files = [null_mut(); 3];
        for (n, f) in files.iter_mut().enumerate() {
            *f = CreateFileW(path(stem,n).as_ptr(), 0xc0000000, 7, null(), 1, 0x80, null_mut());
            require(!f.is_null() && *f != INVALID, 2);
            for i in 0..CACHE { p.add(i).write(byte(i,n)); }
            let mut done = 0;
            require(WriteFile(*f,p.cast(),CACHE as u32,&mut done,null_mut()) != 0
                && done == CACHE as u32, 3);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 4);
        let common = mode.iter().copied().eq("common".encode_utf16());
        let retry_library = mode.iter().copied().eq("retry-library".encode_utf16());
        let retry_process = mode.iter().copied().eq("retry-process".encode_utf16());
        let mut pressure = null_mut::<u8>();
        if !common {
            let mut info = PerformanceInformation::default();
            require(K32GetPerformanceInfo(&mut info,size_of::<PerformanceInformation>() as u32) != 0, 5);
            // This fixture has not issued disk commitments yet. The fixed
            // paging image reserves 65,535 slots, not ordinary RAM.
            let available = info.commit_limit.saturating_sub(info.commit_total).saturating_sub(65535);
            // The retry modes leave the image data lower bound available
            // but deliberately short of its additional mapping metadata.
            let leave = if retry_library { 394 } else if retry_process { 536 } else { 96 };
            require(available > leave && info.physical_total < 32768, 6);
            pressure = buffer((available - leave) * PAGE);
            pressure.write_volatile(0x4a);
        }
        if common || retry_process || mode.iter().copied().eq("process".encode_utf16()) { process(); }
        if common || retry_library || mode.iter().copied().eq("library".encode_utf16()) { library(); }
        if common || mode.iter().copied().eq("rollback".encode_utf16()) { rejected(); }
        if common || mode.iter().copied().eq("resource".encode_utf16()) { resource(); }
        if !pressure.is_null() {
            require(pressure.read_volatile() == 0x4a && VirtualFree(pressure.cast(),0,0x8000) != 0, 7);
        }
        let p = buffer(CACHE);
        for (n, f) in files.into_iter().enumerate() {
            require(SetFilePointerEx(f,0,null_mut(),0) != 0, 8);
            let mut done = 0;
            require(ReadFile(f,p.cast(),CACHE as u32,&mut done,null_mut()) != 0
                && done == CACHE as u32, 9);
            for i in 0..CACHE { require(p.add(i).read() == byte(i,n), 10); }
            require(CloseHandle(f) != 0 && DeleteFileW(path(stem,n).as_ptr()) != 0, 11);
        }
        require(VirtualFree(p.cast(),0,0x8000) != 0, 12);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (stem, rest) = command::argument(tail);
    if stem.iter().copied().eq("child".encode_utf16()) {
        unsafe { ExitProcess(0x5a) }
    }
    let (mode, _) = command::argument(&tail[rest..]);
    require(!stem.is_empty() && !mode.is_empty(), 90);
    unsafe { run(&stem,&mode); ExitProcess(0) }
}
