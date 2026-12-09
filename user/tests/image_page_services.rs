//! Load a small source file with a large virtual BSS. Peak system commit
//! includes temporary loader storage; strict measurements are DeadOS-only.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, *};

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn sibling(name: &str) -> Vec<u16> {
    let mut exe = [0; 512];
    let n = unsafe { GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) } as usize;
    require(n > 0 && n < 512, 1);
    let sep = exe[..n].iter().rposition(|&c| c == 92 || c == 47).unwrap();
    let mut path = exe[..sep + 1].to_vec();
    path.extend(name.encode_utf16());
    path.push(0);
    path
}
unsafe fn info() -> PerformanceInformation {
    let mut data = PerformanceInformation::default();
    require(
        unsafe { K32GetPerformanceInfo(&mut data, size_of::<PerformanceInformation>() as u32) }
            != 0,
        2,
    );
    data
}
unsafe fn exe(name: &str) {
    unsafe {
        let path = sibling(name);
        let mut line = Vec::new();
        line.push(34);
        line.extend_from_slice(&path[..path.len() - 1]);
        line.extend([34, 0]);
        let mut child = ProcessInformation::new();
        require(
            CreateProcessW(
                path.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut child,
            ) != 0,
            10,
        );
        require(
            CloseHandle(child.thread) != 0 && WaitForSingleObject(child.process, 30000) == 0,
            11,
        );
        let mut code = 1;
        require(
            GetExitCodeProcess(child.process, &mut code) != 0 && code == 0,
            12,
        );
        require(CloseHandle(child.process) != 0, 13);
    }
}
unsafe fn dll(measure: bool) -> u32 {
    unsafe {
        let path = sibling("bss-image.dll");
        let _ = info();
        Sleep(750); // transient Run process must have retired
        let before = info();
        let module = LoadLibraryExW(path.as_ptr(), null_mut(), 0);
        require(!module.is_null(), 20);
        let address = GetProcAddress(module, b"Probe\0".as_ptr().cast());
        require(!address.is_null(), 21);
        let probe: unsafe extern "system" fn() -> u32 = core::mem::transmute(address);
        require(probe() == 0 && probe() == 0x795237, 22);
        let after = info();
        require(
            K32EmptyWorkingSet(GetCurrentProcess()) != 0 && probe() == 0x795237,
            23,
        );
        require(FreeLibrary(module) != 0, 24);
        require(GetModuleHandleW(path.as_ptr()).is_null(), 25);
        let module = LoadLibraryExW(path.as_ptr(), null_mut(), 0);
        require(!module.is_null(), 26);
        let p = GetProcAddress(module, b"Probe\0".as_ptr().cast());
        require(!p.is_null(), 27);
        let probe: unsafe extern "system" fn() -> u32 = core::mem::transmute(p);
        require(probe() == 0 && FreeLibrary(module) != 0, 28);
        if measure {
            let peak = after.commit_peak.saturating_sub(before.commit_peak);
            let steady = after.commit_total.saturating_sub(before.commit_total);
            require(peak < 16384 && steady < 16384, 29);
            0x50000000 | ((peak as u32) << 14) | steady as u32
        } else {
            0
        }
    }
}
const PAGE: usize = 4096;
const INVALID: Handle = usize::MAX as Handle;
unsafe fn process_memory() -> ProcessMemory {
    let mut m: ProcessMemory = unsafe { core::mem::zeroed() };
    m.size = size_of::<ProcessMemory>() as u32;
    require(
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.size) } != 0,
        40,
    );
    m
}
unsafe fn check_kernel_buffer(buffer: *mut u8, path: &[u16]) {
    unsafe {
        let mut name = path.to_vec();
        name.push(0);
        let file = CreateFileW(name.as_ptr(), 0xc0000000, 0, null(), 1, 0x80, null_mut());
        require(file != INVALID && !file.is_null(), 41);
        let source = buffer.add(4 * PAGE - 8);
        let destination = buffer.add(6 * PAGE - 8);
        let mut count = 0;
        // Neither source page has been accessed by the application.
        require(
            WriteFile(file, source.cast(), 32, &mut count, null_mut()) != 0 && count == 32,
            42,
        );
        let mut check = [0xffu8; 32];
        require(
            SetFilePointerEx(file, 0, null_mut(), 0) != 0
                && ReadFile(file, check.as_mut_ptr().cast(), 32, &mut count, null_mut()) != 0
                && count == 32
                && check == [0; 32],
            43,
        );
        for (i, b) in check.iter_mut().enumerate() {
            *b = 0x41 + i as u8;
        }
        require(
            SetFilePointerEx(file, 0, null_mut(), 0) != 0
                && WriteFile(file, check.as_ptr().cast(), 32, &mut count, null_mut()) != 0
                && count == 32,
            44,
        );
        // The output spans two more untouched BSS pages.
        require(
            SetFilePointerEx(file, 0, null_mut(), 0) != 0
                && ReadFile(file, destination.cast(), 32, &mut count, null_mut()) != 0
                && count == 32,
            45,
        );
        for i in 0..32 {
            require(destination.add(i).read_volatile() == check[i], 46);
        }
        require(
            destination.sub(1).read_volatile() == 0 && destination.add(32).read_volatile() == 0,
            47,
        );
        require(
            CloseHandle(file) != 0 && DeleteFileW(name.as_ptr()) != 0,
            48,
        );
    }
}
unsafe fn residency(huge: bool, strict: bool, measure: bool, path: &[u16]) -> u32 {
    unsafe {
        let bytes = if huge {
            64 * 1024 * 1024
        } else {
            16 * 1024 * 1024
        };
        let dll = sibling(if huge {
            "bss-huge.dll"
        } else {
            "bss-image.dll"
        });
        let _ = process_memory();
        let _ = info();
        Sleep(750);
        let system = info();
        if huge && strict {
            require(
                system.physical_total < 32768 && system.physical_available < bytes / PAGE,
                50,
            );
        }
        let before = process_memory();
        let module = LoadLibraryExW(dll.as_ptr(), null_mut(), 0);
        require(!module.is_null(), 51);
        let proc = GetProcAddress(module, b"Buffer\0".as_ptr().cast());
        require(!proc.is_null(), 52);
        let buffer: unsafe extern "system" fn() -> *mut u8 = core::mem::transmute(proc);
        let buffer = buffer();
        require(!buffer.is_null() && buffer as usize % PAGE == 0, 53);
        let p = GetProcAddress(module, b"Probe\0".as_ptr().cast());
        require(!p.is_null(), 54);
        let probe: unsafe extern "system" fn() -> u32 = core::mem::transmute(p);
        let mut q: MemoryBasicInformation = core::mem::zeroed();
        require(
            VirtualQuery(buffer.cast(), &mut q, size_of::<MemoryBasicInformation>()) != 0
                && q.state == 0x1000
                && q.kind == 0x1000000
                && matches!(q.protect, 4 | 8),
            55,
        );
        let loaded = process_memory();
        let resident = loaded.working_set.saturating_sub(before.working_set) / PAGE;
        let private = loaded.pagefile.saturating_sub(before.pagefile) / PAGE;
        if strict {
            require(resident < 96 && private >= bytes / PAGE, 56);
        }
        if !path.is_empty() {
            check_kernel_buffer(buffer, path);
        }
        require(probe() == 0 && probe() == 0x795237, 57);
        require(
            K32EmptyWorkingSet(GetCurrentProcess()) != 0 && probe() == 0x795237,
            58,
        );
        if !path.is_empty() {
            for i in 0..32 {
                require(
                    buffer.add(6 * PAGE - 8 + i).read_volatile() == 0x41 + i as u8,
                    59,
                );
            }
        }
        require(
            FreeLibrary(module) != 0 && GetModuleHandleW(dll.as_ptr()).is_null(),
            60,
        );
        let retired = process_memory();
        if strict {
            require(
                loaded.pagefile.saturating_sub(retired.pagefile) >= bytes,
                61,
            );
        }
        let module = LoadLibraryExW(dll.as_ptr(), null_mut(), 0);
        require(!module.is_null(), 62);
        let address = GetProcAddress(module, b"Probe\0".as_ptr().cast());
        require(!address.is_null(), 63);
        let again: unsafe extern "system" fn() -> u32 = core::mem::transmute(address);
        require(again() == 0 && FreeLibrary(module) != 0, 64);
        if measure {
            require(resident < 16384 && private < 16384, 65);
            0x60000000 | ((resident as u32) << 14) | private as u32
        } else {
            0
        }
    }
}
unsafe fn refuse() {
    unsafe {
        let path = sibling("bss-huge.dll");
        let _ = process_memory();
        Sleep(750);
        require(info().physical_total < 32768, 66);
        let before = process_memory();
        for _ in 0..2 {
            require(LoadLibraryExW(path.as_ptr(), null_mut(), 0).is_null(), 67);
            require(GetModuleHandleW(path.as_ptr()).is_null(), 68);
        }
        let after = process_memory();
        require(after.pagefile == before.pagefile, 69);
        require(dll(false) == 0, 70);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (mode, rest) = command::argument(tail);
    let (path, _) = command::argument(&tail[rest..]);
    let is = |s: &str| mode.iter().copied().eq(s.encode_utf16());
    unsafe {
        if is("exe") {
            exe("bss-image-services.exe");
            ExitProcess(0);
        }
        if is("dll") || is("measure") {
            ExitProcess(dll(is("measure")));
        }
        if is("huge-exe") {
            require(
                info().physical_total < 32768 && info().physical_available < 16384,
                71,
            );
            exe("bss-huge-services.exe");
            ExitProcess(0);
        }
        if is("resident-measure") || is("residency") || is("strict") || is("huge") {
            ExitProcess(residency(
                is("huge"),
                is("strict") || is("huge"),
                is("resident-measure"),
                &path,
            ));
        }
        if is("refuse") {
            refuse();
            ExitProcess(0);
        }
        ExitProcess(30)
    }
}
