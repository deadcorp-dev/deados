//! Large boot PE images and shared persistent source snapshots. The same
//! ordinary probe checks file lifetime and reload behavior on NT and DeadOS.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const INVALID: Handle = usize::MAX as Handle;
const READY1: &str = "Local\\DeadOS.SourceReady1";
const READY2: &str = "Local\\DeadOS.SourceReady2";
const GO: &str = "Local\\DeadOS.SourceGo";
type Probe = unsafe extern "system" fn() -> u32;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn terminated(s: &[u16]) -> Vec<u16> {
    let mut v = s.to_vec();
    v.push(0);
    v
}
fn join(folder: &[u16], name: &str) -> Vec<u16> {
    let mut v = folder.to_vec();
    if !v.last().is_some_and(|&c| c == 92 || c == 47) {
        v.push(92);
    }
    v.extend(name.encode_utf16());
    v.push(0);
    v
}
unsafe fn own_path() -> Vec<u16> {
    let mut text = [0u16; 512];
    let n = unsafe { GetModuleFileNameW(null_mut(), text.as_mut_ptr(), 512) } as usize;
    require(n != 0 && n < text.len(), 1);
    terminated(&text[..n])
}
fn sibling(exe: &[u16], name: &str) -> Vec<u16> {
    let end = exe.iter().rposition(|&c| c == 92 || c == 47).unwrap_or(0);
    join(&exe[..end], name)
}
unsafe fn open(path: &[u16], access: u32, disposition: u32) -> Handle {
    unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            7,
            null(),
            disposition,
            0x80,
            null_mut(),
        )
    }
}
unsafe fn copy(source: &[u16], destination: &[u16]) {
    unsafe {
        let from = open(source, 0x80000000, 3);
        require(from != INVALID && !from.is_null(), 2);
        let to = open(destination, 0xc0000000, 2);
        require(to != INVALID && !to.is_null(), 3);
        let buffer = VirtualAlloc(null_mut(), 65536, 0x3000, 4);
        require(!buffer.is_null(), 4);
        loop {
            let mut n = 0;
            require(ReadFile(from, buffer, 65536, &mut n, null_mut()) != 0, 5);
            if n == 0 {
                break;
            }
            let mut written = 0;
            require(
                WriteFile(to, buffer, n, &mut written, null_mut()) != 0 && n == written,
                6,
            );
        }
        require(
            CloseHandle(from) != 0 && CloseHandle(to) != 0 && VirtualFree(buffer, 0, 0x8000) != 0,
            7,
        );
    }
}
unsafe fn load(path: &[u16], code: u32) -> Handle {
    let h = unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), 0) };
    require(!h.is_null(), code);
    h
}
unsafe fn probe(module: Handle) -> Probe {
    let p = unsafe { GetProcAddress(module, b"Probe\0".as_ptr().cast()) };
    require(!p.is_null(), 8);
    unsafe { core::mem::transmute(p) }
}
fn command_line(exe: &[u16], tail: &[u16]) -> Vec<u16> {
    let mut line = Vec::new();
    line.push(34);
    line.extend_from_slice(&exe[..exe.len() - 1]);
    line.push(34);
    line.push(32);
    line.extend_from_slice(tail);
    line.push(0);
    line
}
unsafe fn spawn(exe: &[u16], tail: &[u16], code: u32) -> ProcessInformation {
    let mut output = ProcessInformation::new();
    let mut line = command_line(exe, tail);
    require(
        unsafe {
            CreateProcessW(
                exe.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut output,
            )
        } != 0,
        code,
    );
    require(unsafe { CloseHandle(output.thread) } != 0, code + 1);
    output
}
unsafe fn wait(process: Handle, code: u32) {
    unsafe {
        require(WaitForSingleObject(process, 30000) == 0, code);
        let mut status = 1;
        require(
            GetExitCodeProcess(process, &mut status) != 0 && status == 0,
            code + 1,
        );
    }
}
unsafe fn large_exe() {
    unsafe {
        let exe = sibling(&own_path(), "large-image-services.exe");
        let child = spawn(&exe, &[], 70);
        wait(child.process, 72);
        require(CloseHandle(child.process) != 0, 74);
    }
}
unsafe fn persistent_exe(folder: &[u16]) {
    unsafe {
        let source = sibling(&own_path(), "disk-executable-services.exe");
        let exe = join(folder, "diskpage.exe");
        copy(&source, &exe);
        Sleep(750);
        for _ in 0..2 {
            let child = spawn(&exe, &[], 40);
            wait(child.process, 42);
            // The image lease ends with its mappings, not the process handle.
            require(CloseHandle(child.process) != 0, 44);
        }
        require(DeleteFileW(exe.as_ptr()) != 0, 45);
    }
}
unsafe fn large_dll() {
    unsafe {
        let dll = sibling(&own_path(), "image-large.dll");
        let h = load(&dll, 80);
        let p = probe(h);
        require(p() == 0x137, 81);
        require(
            K32EmptyWorkingSet(GetCurrentProcess()) != 0 && p() == 0x237,
            82,
        );
        require(FreeLibrary(h) != 0, 83);
        let h = load(&dll, 84);
        require(probe(h)() == 0x137 && FreeLibrary(h) != 0, 85);
    }
}
unsafe fn child(dll: &[u16], second: bool) {
    unsafe {
        let h = load(dll, 90);
        let p = probe(h);
        require(p() == 0x137, 91);
        let ready = OpenEventW(2, 0, wide(if second { READY2 } else { READY1 }).as_ptr());
        let go = OpenEventW(0x100000, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 92);
        require(
            SetEvent(ready) != 0 && WaitForSingleObject(go, 30000) == 0,
            93,
        );
        require(
            K32EmptyWorkingSet(GetCurrentProcess()) != 0 && p() == 0x237,
            94,
        );
        require(
            FreeLibrary(h) != 0 && CloseHandle(ready) != 0 && CloseHandle(go) != 0,
            95,
        );
    }
}
unsafe fn persistent(folder: &[u16]) {
    unsafe {
        let own = own_path();
        let small = sibling(&own, "image-source-a.dll");
        let alternate = sibling(&own, "image-source-b.dll");
        let exe = join(folder, "dsrc.exe");
        let dll = join(folder, "dsrc.dll");
        copy(&own, &exe);
        copy(&small, &dll);
        Sleep(750);
        let h = load(&dll, 10);
        require(probe(h)() == 0x137, 11);
        let ready1 = CreateEventW(null(), 1, 0, wide(READY1).as_ptr());
        let ready2 = CreateEventW(null(), 1, 0, wide(READY2).as_ptr());
        let go = CreateEventW(null(), 1, 0, wide(GO).as_ptr());
        require(!ready1.is_null() && !ready2.is_null() && !go.is_null(), 12);
        let mut tail: Vec<u16> = "child1 \"".encode_utf16().collect();
        tail.extend_from_slice(&dll[..dll.len() - 1]);
        tail.push(34);
        let first = spawn(&exe, &tail, 13);
        require(WaitForSingleObject(ready1, 30000) == 0, 15);
        tail[5] = b'2' as u16;
        let second = spawn(&exe, &tail, 16);
        require(WaitForSingleObject(ready2, 30000) == 0, 18);
        require(FreeLibrary(h) != 0, 19);
        // Both files remain image-leased by children; an ordinary writer
        // cannot replace their source snapshots.
        for path in [&exe, &dll] {
            let writer = open(path, 0x40000000, 3);
            require(writer == INVALID || writer.is_null(), 20);
        }
        require(SetEvent(go) != 0, 21);
        wait(first.process, 22);
        wait(second.process, 24);
        // Deliberately leave terminated process handles open while replacing
        // the DLL: source lifetime belongs to mappings, not process objects.
        copy(&alternate, &dll);
        let h = load(&dll, 26);
        require(probe(h)() == 0x162 && FreeLibrary(h) != 0, 27);
        // Failed parsing must retire the tentative source, even when the
        // same namespace identity is overwritten instead of deleted.
        let f = open(&dll, 0xc0000000, 2);
        require(f != INVALID && !f.is_null(), 28);
        let mut done = 0;
        require(
            WriteFile(
                f,
                b"not an executable".as_ptr().cast(),
                17,
                &mut done,
                null_mut(),
            ) != 0
                && done == 17
                && CloseHandle(f) != 0,
            29,
        );
        require(LoadLibraryExW(dll.as_ptr(), null_mut(), 0).is_null(), 30);
        copy(&small, &dll);
        let h = load(&dll, 31);
        require(probe(h)() == 0x137 && FreeLibrary(h) != 0, 32);
        require(
            DeleteFileW(exe.as_ptr()) != 0 && DeleteFileW(dll.as_ptr()) != 0,
            33,
        );
        for handle in [first.process, second.process, ready1, ready2, go] {
            require(CloseHandle(handle) != 0, 34);
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (mode, rest) = command::argument(tail);
    let (arg, _) = command::argument(&tail[rest..]);
    let is = |s: &str| mode.iter().copied().eq(s.encode_utf16());
    unsafe {
        if is("memory") {
            Sleep(750);
            let mut data = PerformanceInformation::default();
            require(
                K32GetPerformanceInfo(&mut data, size_of::<PerformanceInformation>() as u32) != 0,
                98,
            );
            let pages = u32::try_from(data.physical_available).unwrap_or(0);
            require(pages < 1 << 24, 99);
            ExitProcess(0x40000000 | pages);
        } else if is("large-exe") {
            large_exe();
        } else if is("large-dll") {
            large_dll();
        } else if is("child1") || is("child2") {
            child(&terminated(&arg), is("child2"));
        } else if is("disk-exe") {
            require(!arg.is_empty(), 35);
            persistent_exe(&arg);
        } else if is("persistent") {
            require(!arg.is_empty(), 35);
            persistent(&arg);
        } else {
            ExitProcess(36);
        }
        ExitProcess(0)
    }
}
