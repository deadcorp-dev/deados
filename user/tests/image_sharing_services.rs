//! Concurrent same-image loads, relocated DLL bytes, private writable state,
//! and final-owner retirement. "strict" checks DeadOS internal accounting.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const READY: &str = "Local\\DeadOS.ImageShareReady";
const GO: &str = "Local\\DeadOS.ImageShareGo";
const DLL: &str = "image-share.dll";
type Probe = unsafe extern "system" fn() -> u32;
fn require(ok: bool, code: u32) {
    if !ok { unsafe { ExitProcess(code) } }
}
unsafe fn load(name: &str, code: u32) -> Handle {
    let dll = unsafe { LoadLibraryExW(wide(name).as_ptr(), null_mut(), 0) };
    require(!dll.is_null(), code);
    dll
}
unsafe fn probe(dll: Handle) -> Probe {
    let p = unsafe { GetProcAddress(dll, b"Probe\0".as_ptr().cast()) };
    require(!p.is_null(), 3);
    unsafe { core::mem::transmute(p) }
}
const SIZE: usize = 512 * 1024;
const PAGE: usize = 4096;
fn byte(at: usize) -> u8 { ((at / PAGE * 31 + at % 251 + 113) % 251) as u8 }
unsafe fn payload(dll: Handle) -> *const u8 {
    let p = unsafe { GetProcAddress(dll, b"Payload\0".as_ptr().cast()) };
    require(!p.is_null(), 21);
    let f: unsafe extern "system" fn() -> *const u8 = unsafe { core::mem::transmute(p) };
    let data = unsafe { f() };
    require(!data.is_null() && data as usize & (PAGE - 1) == 0, 22);
    data
}
unsafe fn touch(dll: Handle) {
    let data = unsafe { payload(dll) };
    for offset in (0..SIZE).step_by(PAGE) {
        require(unsafe { data.add(offset).read_volatile() } == byte(offset), 23);
    }
    require(unsafe { data.add(SIZE - 1).read_volatile() } == byte(SIZE - 1), 24);
}
unsafe fn process_memory(process: Handle) -> ProcessMemory {
    let mut m: ProcessMemory = unsafe { core::mem::zeroed() };
    m.size = size_of::<ProcessMemory>() as u32;
    require(unsafe { K32GetProcessMemoryInfo(process,&mut m,m.size) } != 0, 25);
    m
}
unsafe fn demand(strict: bool, measure: bool, path: &[u16]) -> u32 {
    unsafe {
        let _ = process_memory(GetCurrentProcess());
        let before = process_memory(GetCurrentProcess());
        let dll = load(DLL, 26);
        let data = payload(dll);
        let mut query: MemoryBasicInformation = core::mem::zeroed();
        require(VirtualQuery(data.cast(), &mut query, size_of::<MemoryBasicInformation>()) != 0
            && query.kind == 0x1000000 && query.state == 0x1000 && query.protect == 2, 27);
        let loaded = process_memory(GetCurrentProcess());
        // Capture a cross-page buffer from the DLL without first touching it.
        let mut name: Vec<u16> = path.to_vec();
        name.push(0);
        let file = CreateFileW(name.as_ptr(),0xc0000000,0,null(),1,0x80,null_mut());
        require(!file.is_null() && file != usize::MAX as Handle, 28);
        let offset = 63 * PAGE - 7;
        let mut n = 0;
        require(WriteFile(file,data.add(offset).cast(),32,&mut n,null_mut()) != 0 && n == 32, 29);
        let mut read = [0u8;32];
        require(SetFilePointerEx(file,0,null_mut(),0) != 0
            && ReadFile(file,read.as_mut_ptr().cast(),32,&mut n,null_mut()) != 0 && n == 32, 30);
        require(read.iter().enumerate().all(|(i,&v)| v == byte(offset+i)), 31);
        require(CloseHandle(file) != 0 && DeleteFileW(name.as_ptr()) != 0, 32);
        let captured = process_memory(GetCurrentProcess());
        touch(dll);
        let touched = process_memory(GetCurrentProcess());
        let load_pages = loaded.working_set.saturating_sub(before.working_set) / PAGE;
        let growth = touched.working_set.saturating_sub(captured.working_set) / PAGE;
        if strict {
            require(load_pages < 96 && growth >= 126, 33);
            require(touched.page_faults.saturating_sub(captured.page_faults) >= 126, 34);
        }
        require(probe(dll)() == 1 && FreeLibrary(dll) != 0, 35);
        let again = load(DLL, 36);
        require(probe(again)() == 1 && FreeLibrary(again) != 0, 37);
        if measure {
            require(load_pages < 16384 && growth < 16384, 38);
            0x2000_0000 | ((load_pages as u32) << 14) | growth as u32
        } else { 0 }
    }
}
// Trimming must preserve image commitment, original page protection,
// contents (including a relocated code pointer), and writable DLL state.
unsafe fn trim(strict: bool, measure: bool, path: &[u16]) -> u32 {
    unsafe {
        let conflict = load("image-conflict.dll", 40);
        let dll = load(DLL, 41);
        let data = payload(dll);
        touch(dll);
        let step = probe(dll);
        require(step() == 1, 42);
        let _ = info();
        let _ = process_memory(GetCurrentProcess());
        let system_before = info();
        let before = process_memory(GetCurrentProcess());
        let before_commit = before.pagefile;
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 43);
        let trimmed = process_memory(GetCurrentProcess());
        let system_after = info();
        let detached = before.working_set.saturating_sub(trimmed.working_set) / PAGE;
        let released = system_before.commit_total.saturating_sub(system_after.commit_total);
        if strict {
            require(detached >= 120 && released >= 120, 44);
            require(trimmed.pagefile == before_commit, 45);
        }
        let mut query: MemoryBasicInformation = core::mem::zeroed();
        require(VirtualQuery(data.cast(), &mut query, size_of::<MemoryBasicInformation>()) != 0
            && query.kind == 0x1000000 && query.state == 0x1000 && query.protect == 2, 46);
        // Read two evicted pages through a syscall, not user-mode loads.
        let mut name: Vec<u16> = path.to_vec();
        name.push(0);
        let f = CreateFileW(name.as_ptr(),0xc0000000,0,null(),1,0x80,null_mut());
        require(!f.is_null() && f != usize::MAX as Handle, 47);
        let offset = 92 * PAGE - 9;
        let mut n = 0;
        require(WriteFile(f,data.add(offset).cast(),32,&mut n,null_mut()) != 0 && n == 32, 48);
        let mut bytes = [0u8;32];
        require(SetFilePointerEx(f,0,null_mut(),0) != 0
            && ReadFile(f,bytes.as_mut_ptr().cast(),32,&mut n,null_mut()) != 0 && n == 32, 49);
        require(bytes.iter().enumerate().all(|(i,&v)| v == byte(offset+i)), 50);
        require(CloseHandle(f) != 0 && DeleteFileW(name.as_ptr()) != 0, 51);
        let captured = process_memory(GetCurrentProcess());
        touch(dll);
        let refaulted = process_memory(GetCurrentProcess());
        if strict {
            require(refaulted.working_set >= captured.working_set + 128 * PAGE, 52);
            require(refaulted.page_faults.saturating_sub(captured.page_faults) >= 128, 53);
        }
        require(step() == 2, 54);
        require(FreeLibrary(dll) != 0 && FreeLibrary(conflict) != 0, 55);
        require(GetModuleHandleW(wide(DLL).as_ptr()).is_null(), 56);
        let again = load(DLL, 57);
        require(probe(again)() == 1 && FreeLibrary(again) != 0, 58);
        if measure {
            require(detached < 16384 && released < 16384, 59);
            0x3000_0000 | ((detached as u32) << 14) | released as u32
        } else { 0 }
    }
}

// A deliberately low ordinary-commit watermark, with no forced trim call.
// Keep a sentinel image page hot while the rest of the read-only data ages.
unsafe fn pressure(swap: bool) {
    unsafe {
        // Let the transient launcher exit before measuring the system's
        // available commitment; its stack and image frames otherwise
        // restore headroom during the pressure interval.
        Sleep(750);
        let dll = load(DLL, 80);
        let data = payload(dll);
        touch(dll);
        let step = probe(dll);
        require(step() == 1, 81);
        let _ = process_memory(GetCurrentProcess());
        let before = process_memory(GetCurrentProcess());
        let stats = info();
        let available = stats.commit_limit.saturating_sub(stats.commit_total)
            .saturating_sub(if swap { 65535 } else { 0 });
        require(stats.physical_total < 32768 && available > 128, 82);
        let allocation = VirtualAlloc(null_mut(), (available - 128) * PAGE, 0x3000, 4).cast::<u8>();
        require(!allocation.is_null(), 83);
        allocation.write_volatile(0xa5);
        let hot = 63 * PAGE;
        for _ in 0..12 {
            require(data.add(hot).read_volatile() == byte(hot), 84);
            Sleep(250);
        }
        let after = process_memory(GetCurrentProcess());
        require(before.working_set >= after.working_set + 64 * PAGE, 85);
        require(allocation.read_volatile() == 0xa5 && VirtualFree(allocation.cast(),0,0x8000) != 0, 86);
        let cold = process_memory(GetCurrentProcess());
        touch(dll);
        let refault = process_memory(GetCurrentProcess());
        require(refault.page_faults.saturating_sub(cold.page_faults) >= 64, 87);
        require(step() == 2 && FreeLibrary(dll) != 0, 88);
    }
}

unsafe fn child(relocate: bool) {
    unsafe {
        let conflict = if relocate { load("image-conflict.dll", 70) } else { null_mut() };
        let dll = load(DLL, 71);
        require(conflict.is_null() || conflict != dll, 72);
        let step = probe(dll);
        touch(dll);
        require(step() == 1 && step() == 2, 73);
        let ready = OpenEventW(2, 0, wide(READY).as_ptr());
        let go = OpenEventW(0x100000, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 74);
        require(SetEvent(ready) != 0 && WaitForSingleObject(go, 30000) == 0, 75);
        touch(dll);
        require(step() == 3 && FreeLibrary(dll) != 0, 76);
        if !conflict.is_null() { require(FreeLibrary(conflict) != 0, 77); }
        require(CloseHandle(ready) != 0 && CloseHandle(go) != 0, 78);
    }
}
unsafe fn info() -> PerformanceInformation {
    let mut data = PerformanceInformation::default();
    require(unsafe { K32GetPerformanceInfo(&mut data, size_of::<PerformanceInformation>() as u32) } != 0, 4);
    data
}
unsafe fn run(strict: bool, relocate: bool, measure: bool, trim_alias: bool) -> u32 {
    unsafe {
        let dll = load(DLL, 1);
        let step = probe(dll);
        touch(dll);
        require(step() == 1, 5);
        let ready = CreateEventW(null(), 1, 0, wide(READY).as_ptr());
        let go = CreateEventW(null(), 1, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 6);
        let mut exe = [0u16; 512];
        let n = GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) as usize;
        require(n != 0 && n < exe.len(), 7);
        let mut command: Vec<u16> = "\"".encode_utf16().collect();
        command.extend_from_slice(&exe[..n]);
        command.extend(if relocate { "\" child-reloc" } else { "\" child" }.encode_utf16());
        command.push(0);
        Sleep(500);
        let before = info();
        let mut child = ProcessInformation::new();
        require(CreateProcessW(exe.as_ptr(),command.as_mut_ptr(),null(),null(),0,0,null(),null(),
            &StartupInfo::new(),&mut child) != 0, 8);
        require(CloseHandle(child.thread) != 0 && WaitForSingleObject(ready,30000) == 0, 9);
        let after = info();
        let mut memory: ProcessMemory = core::mem::zeroed();
        memory.size = size_of::<ProcessMemory>() as u32;
        require(K32GetProcessMemoryInfo(child.process,&mut memory,memory.size) != 0, 10);
        // Both the DLL read-only payload and the normal provider images are
        // present in the child's working set, but not privately committed.
        let shared = memory.working_set.saturating_sub(memory.pagefile) / 4096;
        if strict { require(shared >= 128, 11); }
        if trim_alias {
            let parent_before = process_memory(GetCurrentProcess());
            require(K32EmptyWorkingSet(child.process) != 0, 60);
            let child_after = process_memory(child.process);
            if strict { require(memory.working_set >= child_after.working_set + 120 * PAGE, 61); }
            touch(dll);
            let parent_after = process_memory(GetCurrentProcess());
            if strict {
                // The child's trim cannot invalidate the parent's shared alias.
                require(parent_after.page_faults.saturating_sub(parent_before.page_faults) <= 4, 62);
            }
        }
        require(step() == 2, 12);
        require(SetEvent(go) != 0 && WaitForSingleObject(child.process,30000) == 0, 13);
        let mut code = 1;
        require(GetExitCodeProcess(child.process,&mut code) != 0 && code == 0, 14);
        require(CloseHandle(child.process) != 0 && CloseHandle(ready) != 0 && CloseHandle(go) != 0, 15);
        require(step() == 3 && FreeLibrary(dll) != 0, 16);
        require(GetModuleHandleW(wide(DLL).as_ptr()).is_null(), 17);
        let again = load(DLL, 18);
        require(probe(again)() == 1 && FreeLibrary(again) != 0, 19);
        if measure {
            let delta = after.commit_total.saturating_sub(before.commit_total);
            require(delta < 16384 && shared < 16384, 20);
            // Measurement status: marker + 14-bit system commit delta and
            // 14-bit child shared-page count. Test failure codes stay small.
            0x1000_0000 | ((delta as u32) << 14) | shared as u32
        } else { 0 }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (mode, rest) = command::argument(tail);
    let is = |name: &str| mode.iter().copied().eq(name.encode_utf16());
    unsafe {
        if is("demand-common") || is("demand-strict") || is("demand-measure") {
            let (path, _) = command::argument(&tail[rest..]);
            require(!path.is_empty(), 39);
            ExitProcess(demand(is("demand-strict"), is("demand-measure"), &path));
        }
        if is("trim-common") || is("trim-strict") || is("trim-measure") {
            let (path, _) = command::argument(&tail[rest..]);
            require(!path.is_empty(), 39);
            ExitProcess(trim(is("trim-strict"), is("trim-measure"), &path));
        }
        if is("pressure") || is("pressure-noswap") {
            pressure(is("pressure"));
            ExitProcess(0);
        }
        if is("child") || is("child-reloc") { child(is("child-reloc")); ExitProcess(0); }
        let alias = is("trim-alias-common") || is("trim-alias-strict");
        ExitProcess(run(is("strict") || is("strict-reloc") || is("trim-alias-strict"),
            is("strict-reloc") || is("common-reloc") || alias, is("measure"), alias));
    }
}
