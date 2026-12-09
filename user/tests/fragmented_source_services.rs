//! Persistent PE snapshots must load despite fragmented ordinary RAM.
//! `common` checks the same file/reload contract without pressure on Windows.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const PAGE: usize = 4096;
const INVALID: Handle = usize::MAX as Handle;
type Probe = unsafe extern "system" fn() -> u32;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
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
unsafe fn copy(source: &[u16], destination: &[u16]) {
    unsafe {
        let from = CreateFileW(source.as_ptr(), 0x80000000, 7, null(), 3, 0x80, null_mut());
        require(from != INVALID && !from.is_null(), 2);
        let to = CreateFileW(
            destination.as_ptr(),
            0xc0000000,
            7,
            null(),
            2,
            0x80,
            null_mut(),
        );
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
fn performance() -> PerformanceInformation {
    let mut stats = PerformanceInformation::default();
    require(
        unsafe { K32GetPerformanceInfo(&mut stats, size_of::<PerformanceInformation>() as u32) }
            != 0,
        8,
    );
    stats
}
fn process_memory() -> ProcessMemory {
    let mut m: ProcessMemory = unsafe { core::mem::zeroed() };
    m.size = size_of::<ProcessMemory>() as u32;
    require(
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.size) } != 0,
        70,
    );
    m
}
fn marker(index: usize) -> u8 {
    (index as u8).wrapping_mul(37) ^ 0x5a
}
unsafe fn resident(pages: usize) -> *mut u8 {
    let base = unsafe { VirtualAlloc(null_mut(), pages * PAGE, 0x3000, 4) }.cast::<u8>();
    require(!base.is_null(), 10);
    for index in 0..pages {
        unsafe { base.add(index * PAGE).write_volatile(marker(index)) };
    }
    base
}
unsafe fn arm_fault(folder: &[u16]) {
    unsafe {
        let marker = join(folder, "arm.bin");
        let f = CreateFileW(marker.as_ptr(), 0xc0000000, 7, null(), 2, 0x80, null_mut());
        require(f != INVALID && !f.is_null(), 32);
        for value in 0u8..16 {
            let mut n = 0;
            require(
                WriteFile(f, (&value as *const u8).cast(), 1, &mut n, null_mut()) != 0 && n == 1,
                33,
            );
        }
        require(CloseHandle(f) != 0, 34);
    }
}
const COW_EVENTS: [&str; 4] = [
    "Local\\DeadOS.ImageCowReady",
    "Local\\DeadOS.ImageCowGo",
    "Local\\DeadOS.ImageCowDone",
    "Local\\DeadOS.ImageCowFinish",
];
const DATA_SIZE: usize = 768 * 1024;
const CROSS: usize = 5 * PAGE - 7;
unsafe fn cow_load(path: &[u16]) -> (Handle, *mut u8) {
    unsafe {
        let h = LoadLibraryExW(path.as_ptr(), null_mut(), 0);
        require(!h.is_null(), 71);
        let p = GetProcAddress(h, b"Payload\0".as_ptr().cast());
        require(!p.is_null(), 72);
        let payload: unsafe extern "system" fn() -> *mut u8 = core::mem::transmute(p);
        let data = payload();
        require(!data.is_null() && data as usize % PAGE == 0, 73);
        (h, data)
    }
}
unsafe fn image_query(p: *const u8, copy: bool, strict: bool) {
    unsafe {
        let mut q: MemoryBasicInformation = core::mem::zeroed();
        require(
            VirtualQuery(p.cast(), &mut q, size_of::<MemoryBasicInformation>())
                == size_of::<MemoryBasicInformation>()
                && q.state == 0x1000
                && q.kind == 0x1000000,
            74,
        );
        if strict {
            require(q.protect == if copy { 8 } else { 4 }, 75);
        }
    }
}
unsafe fn touch_data(p: *const u8) {
    unsafe {
        for offset in (0..DATA_SIZE).step_by(PAGE) {
            require(p.add(offset).read_volatile() == 0x37, 76);
        }
        require(p.add(DATA_SIZE - 1).read_volatile() == 0x37, 77);
    }
}
unsafe fn check_cross(p: *const u8, value: u8) {
    unsafe {
        require(
            core::slice::from_raw_parts(p.add(CROSS), 32) == [value; 32]
                && p.add(CROSS - 1).read_volatile() == 0x37
                && p.add(CROSS + 32).read_volatile() == 0x37,
            78,
        );
    }
}
unsafe fn cow_child(path: &[u16], strict: bool) {
    unsafe {
        let (h, p) = cow_load(path);
        image_query(p, true, strict);
        touch_data(p);
        image_query(p, true, strict);
        let events = COW_EVENTS.map(|name| OpenEventW(0x100002, 0, wide(name).as_ptr()));
        require(events.iter().all(|h| !h.is_null()), 79);
        require(
            SetEvent(events[0]) != 0 && WaitForSingleObject(events[1], 30000) == 0,
            80,
        );
        // The parent wrote while this process was suspended and trimmed.
        // Refault clean aliases from the original file and retain its bytes.
        touch_data(p);
        check_cross(p, 0x37);
        p.write_volatile(0x71);
        for at in CROSS..CROSS + 32 {
            p.add(at).write_volatile(0x72);
        }
        p.add(DATA_SIZE / 2).write_volatile(0x73);
        image_query(p, false, strict);
        image_query(p.add(CROSS), false, strict);
        image_query(p.add(DATA_SIZE / 2), false, strict);
        image_query(p.add(DATA_SIZE - 1), true, strict);
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 81);
        require(
            p.read_volatile() == 0x71 && p.add(DATA_SIZE / 2).read_volatile() == 0x73,
            82,
        );
        check_cross(p, 0x72);
        require(p.add(DATA_SIZE - 1).read_volatile() == 0x37, 83);
        require(
            SetEvent(events[2]) != 0 && WaitForSingleObject(events[3], 30000) == 0,
            84,
        );
        require(
            FreeLibrary(h) != 0 && events.iter().all(|&h| CloseHandle(h) != 0),
            85,
        );
    }
}
unsafe fn cow_parent(exe: &[u16], folder: &[u16], path: &[u16], measure: bool) -> u32 {
    unsafe {
        let strict = !measure;
        let (h, p) = cow_load(path);
        image_query(p, true, strict);
        touch_data(p);
        image_query(p, true, strict);
        let events = COW_EVENTS.map(|name| CreateEventW(null(), 1, 0, wide(name).as_ptr()));
        require(events.iter().all(|h| !h.is_null()), 86);
        let mut command: Vec<u16> = "\"".encode_utf16().collect();
        command.extend_from_slice(exe);
        command.extend(
            if strict {
                "\" cowchild \""
            } else {
                "\" cowchildmeasure \""
            }
            .encode_utf16(),
        );
        command.extend_from_slice(folder);
        command.extend([34, 0]);
        let mut exe = exe.to_vec();
        exe.push(0);
        Sleep(750);
        let before = performance();
        let mut child = ProcessInformation::new();
        require(
            CreateProcessW(
                exe.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut child,
            ) != 0,
            87,
        );
        require(
            CloseHandle(child.thread) != 0 && WaitForSingleObject(events[0], 30000) == 0,
            88,
        );
        let after = performance();
        let delta = before
            .physical_available
            .saturating_sub(after.physical_available);
        require(delta < 65536, 89);
        // Trim the child's aliases while the parent keeps its loans.
        require(K32EmptyWorkingSet(child.process) != 0, 90);
        touch_data(p);
        p.write_volatile(0x51);
        image_query(p, false, strict);
        // ReadFile writes to two already-resident COW aliases. The kernel,
        // not the faulting user instruction, has to obtain private copies.
        let name = join(folder, "cow-output.bin");
        let f = CreateFileW(name.as_ptr(), 0xc0000000, 7, null(), 2, 0x80, null_mut());
        require(f != INVALID && !f.is_null(), 91);
        let bytes = [0x52u8; 32];
        let mut n = 0;
        require(
            WriteFile(f, bytes.as_ptr().cast(), 32, &mut n, null_mut()) != 0
                && n == 32
                && CloseHandle(f) != 0,
            92,
        );
        let f = CreateFileW(name.as_ptr(), 0x80000000, 7, null(), 3, 0x80, null_mut());
        require(f != INVALID && !f.is_null(), 93);
        require(
            ReadFile(f, p.add(CROSS).cast(), 32, &mut n, null_mut()) != 0
                && n == 32
                && CloseHandle(f) != 0,
            94,
        );
        require(DeleteFileW(name.as_ptr()) != 0, 95);
        check_cross(p, 0x52);
        image_query(p.add(CROSS), false, strict);
        image_query(p.add(CROSS + 31), false, strict);
        image_query(p.add(DATA_SIZE / 2), true, strict);
        require(
            SetEvent(events[1]) != 0 && WaitForSingleObject(events[2], 30000) == 0,
            96,
        );
        // Child changes must not appear in the parent's aliases or private
        // copies, including when either process trims/refaults clean data.
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 97);
        check_cross(p, 0x52);
        require(
            p.read_volatile() == 0x51
                && p.add(DATA_SIZE / 2).read_volatile() == 0x37
                && p.add(DATA_SIZE - 1).read_volatile() == 0x37,
            98,
        );
        require(
            SetEvent(events[3]) != 0 && WaitForSingleObject(child.process, 30000) == 0,
            99,
        );
        let mut code = 1;
        require(
            GetExitCodeProcess(child.process, &mut code) != 0 && code == 0,
            100,
        );
        require(
            CloseHandle(child.process) != 0 && events.iter().all(|&h| CloseHandle(h) != 0),
            101,
        );
        require(FreeLibrary(h) != 0, 102);
        let (h, p) = cow_load(path);
        touch_data(p);
        check_cross(p, 0x37);
        require(FreeLibrary(h) != 0 && DeleteFileW(path.as_ptr()) != 0, 103);
        if measure {
            0x71000000 | delta as u32
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (mode, rest) = command::argument(tail);
    let (folder, _) = command::argument(&tail[rest..]);
    let is = |s: &str| mode.iter().copied().eq(s.encode_utf16());
    let fragmented = is("fragment");
    let admission = is("admission") || is("dataadmission");
    let patch_fault = is("patchfault");
    let patch = is("patch") || patch_fault;
    let fault = is("fault") || is("datafault");
    let measure = is("measure") || is("datameasure");
    let cow = is("cow") || is("cowmeasure");
    let child = is("cowchild") || is("cowchildmeasure");
    let data_image =
        is("data") || is("datafault") || is("datameasure") || is("dataadmission") || cow || child;
    require(
        (fragmented || admission || patch || fault || measure || data_image || is("common"))
            && !folder.is_empty(),
        1,
    );
    unsafe {
        // Pressure mode is only for the disposable, small no-paging guest.
        if fragmented || admission {
            require(performance().physical_total < 32768, 9);
        }
        let mut exe = [0u16; 512];
        let n = GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) as usize;
        require(n != 0 && n < exe.len(), 1);
        let end = exe[..n]
            .iter()
            .rposition(|&c| c == 92 || c == 47)
            .unwrap_or(0);
        let source = join(
            &exe[..end],
            if patch {
                "stream-patch.dll"
            } else if data_image {
                "initialized-image.dll"
            } else {
                "fragment-source.dll"
            },
        );
        let destination = join(&folder, "fragment.dll");
        if child {
            cow_child(&destination, is("cowchild"));
            ExitProcess(0);
        }
        if !fault && !patch_fault {
            copy(&source, &destination);
        }
        if cow {
            ExitProcess(cow_parent(
                &exe[..n],
                &folder,
                &destination,
                is("cowmeasure"),
            ));
        }
        Sleep(1000);
        if fault {
            // The disposable guest supplies the already published DLL.
            // Arm the test's backing-device fault *after* image admission.
            let h = LoadLibraryExW(destination.as_ptr(), null_mut(), 0);
            require(!h.is_null(), 30);
            let p = GetProcAddress(h, b"Probe\0".as_ptr().cast());
            require(!p.is_null(), 31);
            let probe: Probe = core::mem::transmute(p);
            arm_fault(&folder);
            require(probe() == 0x137, 35);
            require(FreeLibrary(h) != 0, 36);
            ExitProcess(0);
        }
        let before = performance();
        let _ = process_memory();
        let before_memory = process_memory();
        let mut primary = null_mut();
        let mut pages = 0;
        let mut extra = [(null_mut(), 0); 16];
        const CHUNK: usize = 32;
        if fragmented || admission {
            let free = performance().physical_available;
            require(free > 2048, 11);
            // Account for page-table and private-map metadata before touching
            // each page. Keep a small contiguous reserve for syscall service.
            pages =
                free - free.div_ceil(64) - free.div_ceil(512) - if data_image { 384 } else { 128 };
            primary = resident(pages);
            for entry in &mut extra {
                let free = performance().physical_available;
                let target = if data_image {
                    336
                } else if admission {
                    80
                } else {
                    128
                };
                if free <= target {
                    break;
                }
                let count = (free - (target - 32)).min(128);
                *entry = (resident(count), count);
            }
            require(
                performance().physical_available
                    <= if data_image {
                        336
                    } else if admission {
                        80
                    } else {
                        128
                    },
                12,
            );
            // Fragmentation frees alternate groups; admission keeps all
            // pages held until a large image has successfully loaded.
            if fragmented {
                for index in (0..pages).step_by(CHUNK * 2) {
                    let count = CHUNK.min(pages - index);
                    require(
                        VirtualFree(primary.add(index * PAGE).cast(), count * PAGE, 0x4000) != 0,
                        13,
                    );
                }
                require(performance().physical_available > 512, 14);
            }
        }
        let conflict = if patch {
            let reserved = VirtualAlloc(0x1b9000000usize as *mut _, 1024 * 1024, 0x2000, 1);
            require(reserved as usize == 0x1b9000000, 55);
            reserved
        } else {
            null_mut()
        };
        if patch_fault {
            // The disposable device is armed before the first eager-page
            // read. A failed image must leave no published DLL or file lease.
            arm_fault(&folder);
            require(
                LoadLibraryExW(destination.as_ptr(), null_mut(), 0).is_null(),
                58,
            );
            require(GetModuleHandleW(destination.as_ptr()).is_null(), 59);
            let writer = CreateFileW(
                destination.as_ptr(),
                0x40000000,
                7,
                null(),
                3,
                0x80,
                null_mut(),
            );
            require(
                writer != INVALID && !writer.is_null() && CloseHandle(writer) != 0,
                60,
            );
        }
        for attempt in 0..2 {
            let h = LoadLibraryExW(destination.as_ptr(), null_mut(), 0);
            require(!h.is_null(), 20);
            if patch {
                require(h as usize != 0x1b9000000, 56);
            }
            if admission && attempt == 0 {
                for index in 0..pages {
                    require(
                        primary.add(index * PAGE).read_volatile() == marker(index),
                        50,
                    );
                }
                require(VirtualFree(primary.cast(), 0, 0x8000) != 0, 51);
                for (base, count) in extra {
                    if count != 0 {
                        require(
                            base.read_volatile() == marker(0)
                                && base.add((count - 1) * PAGE).read_volatile()
                                    == marker(count - 1),
                            52,
                        );
                        require(VirtualFree(base.cast(), 0, 0x8000) != 0, 53);
                    }
                }
            }
            let p = GetProcAddress(h, b"Probe\0".as_ptr().cast());
            require(!p.is_null(), 21);
            let probe: Probe = core::mem::transmute(p);
            if measure && data_image {
                let after = process_memory();
                let resident = after.working_set.saturating_sub(before_memory.working_set) / PAGE;
                let private = after.pagefile.saturating_sub(before_memory.pagefile) / PAGE;
                require(resident < 16384 && private < 16384, 61);
                require(
                    FreeLibrary(h) != 0 && DeleteFileW(destination.as_ptr()) != 0,
                    38,
                );
                ExitProcess(0x60000000 | ((resident as u32) << 14) | private as u32);
            }
            if measure {
                // Compare the steady commitment before any DLL payload fault.
                // Use a tagged exit code to report the exact page count.
                let after = performance();
                let delta = after.commit_total.saturating_sub(before.commit_total);
                require(delta < 0x10000, 37);
                require(
                    FreeLibrary(h) != 0 && DeleteFileW(destination.as_ptr()) != 0,
                    38,
                );
                ExitProcess(0x40000000 | delta as u32);
            }
            let payload = GetProcAddress(h, b"Payload\0".as_ptr().cast());
            require(!payload.is_null(), 39);
            let payload: unsafe extern "system" fn() -> *const u8 = core::mem::transmute(payload);
            // Capture still-pending source pages in a kernel
            // input operation. The 32 bytes cross an image page boundary.
            let capture = join(&folder, "capture.bin");
            let f = CreateFileW(capture.as_ptr(), 0xc0000000, 7, null(), 2, 0x80, null_mut());
            require(f != INVALID && !f.is_null(), 40);
            let mut n = 0;
            require(
                WriteFile(
                    f,
                    payload().add(4096 * 3 - 6).cast(),
                    32,
                    &mut n,
                    null_mut(),
                ) != 0
                    && n == 32,
                41,
            );
            require(CloseHandle(f) != 0, 42);
            let f = CreateFileW(capture.as_ptr(), 0x80000000, 7, null(), 3, 0x80, null_mut());
            require(f != INVALID && !f.is_null(), 43);
            let mut data = [0u8; 32];
            require(
                ReadFile(f, data.as_mut_ptr().cast(), 32, &mut n, null_mut()) != 0
                    && n == 32
                    && data == [0x37; 32],
                44,
            );
            require(CloseHandle(f) != 0, 45);
            let output = payload().add(PAGE * 5 - 7).cast_mut();
            let expect = [0x52u8; 32];
            if data_image {
                let f = CreateFileW(capture.as_ptr(), 0xc0000000, 7, null(), 2, 0x80, null_mut());
                require(f != INVALID && !f.is_null(), 62);
                require(
                    WriteFile(f, expect.as_ptr().cast(), 32, &mut n, null_mut()) != 0 && n == 32,
                    63,
                );
                require(CloseHandle(f) != 0, 64);
                let f = CreateFileW(capture.as_ptr(), 0x80000000, 7, null(), 3, 0x80, null_mut());
                require(f != INVALID && !f.is_null(), 65);
                require(
                    ReadFile(f, output.cast(), 32, &mut n, null_mut()) != 0 && n == 32,
                    66,
                );
                require(CloseHandle(f) != 0, 67);
                require(
                    core::slice::from_raw_parts(output, 32) == expect
                        && output.sub(1).read_volatile() == 0x37
                        && output.add(32).read_volatile() == 0x37,
                    68,
                );
            }
            require(DeleteFileW(capture.as_ptr()) != 0, 45);
            require(probe() == 0x137, 22);
            require(
                K32EmptyWorkingSet(GetCurrentProcess()) != 0 && probe() == 0x237,
                23,
            );
            if data_image {
                require(
                    core::slice::from_raw_parts(output, 32) == expect
                        && output.sub(1).read_volatile() == 0x37
                        && output.add(32).read_volatile() == 0x37,
                    69,
                );
            }
            require(FreeLibrary(h) != 0, 24);
        }
        if fragmented {
            for index in 0..pages {
                if index / CHUNK % 2 != 0 {
                    require(
                        primary.add(index * PAGE).read_volatile() == marker(index),
                        25,
                    );
                }
            }
            require(VirtualFree(primary.cast(), 0, 0x8000) != 0, 26);
            for (base, count) in extra {
                if count != 0 {
                    require(
                        base.read_volatile() == marker(0)
                            && base.add((count - 1) * PAGE).read_volatile() == marker(count - 1),
                        27,
                    );
                    require(VirtualFree(base.cast(), 0, 0x8000) != 0, 28);
                }
            }
        }
        if patch {
            require(VirtualFree(conflict, 0, 0x8000) != 0, 57);
        }
        require(DeleteFileW(destination.as_ptr()) != 0, 29);
        ExitProcess(0)
    }
}
