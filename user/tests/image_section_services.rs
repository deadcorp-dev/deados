//! SEC_IMAGE views are raw PE virtual layouts, not loader-registered DLLs.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use win32::{command, runtime::wide, *};

const PAGE: usize = 4096;
const PREFERRED: usize = 0x1bb000000;
const SECOND: usize = 0x1bc000000;
const PARTIAL: usize = 0x1be000000;
const SEC_IMAGE: u32 = 0x01000000;
const ALL: u32 = 0xf001f;
const REBASED: i32 = 0x40000003;
const INVALID: Handle = usize::MAX as Handle;
const MAPPED: &str = "Local\\DeadOS.RawImageMapped";
const READY: &str = "Local\\DeadOS.RawImageReady";
const GO: &str = "Local\\DeadOS.RawImageGo";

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
unsafe fn open(path: &[u16], access: u32, disposition: u32) -> Handle {
    let h = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            7,
            null(),
            disposition,
            0x80,
            null_mut(),
        )
    };
    require(!h.is_null() && h != INVALID, 2);
    h
}
unsafe fn copy(source: &[u16], destination: &[u16]) {
    unsafe {
        let from = open(source, 0x80000000, 3);
        let to = open(destination, 0xc0000000, 2);
        let buffer = VirtualAlloc(null_mut(), 65536, 0x3000, 4);
        require(!buffer.is_null(), 3);
        loop {
            let mut n = 0;
            require(ReadFile(from, buffer, 65536, &mut n, null_mut()) != 0, 4);
            if n == 0 {
                break;
            }
            let mut written = 0;
            require(
                WriteFile(to, buffer, n, &mut written, null_mut()) != 0 && written == n,
                5,
            );
        }
        require(
            CloseHandle(from) != 0 && CloseHandle(to) != 0 && VirtualFree(buffer, 0, 0x8000) != 0,
            6,
        );
    }
}
#[derive(Clone, Copy)]
struct Layout {
    size: usize,
    data: usize,
    code: usize,
    fixup: usize,
}
unsafe fn layout(base: *const u8, relocated: bool) -> Layout {
    unsafe {
        let word = |at: usize| base.add(at).cast::<u16>().read_unaligned();
        let dword = |at: usize| base.add(at).cast::<u32>().read_unaligned() as usize;
        require(word(0) == 0x5a4d, 7);
        let nt = dword(0x3c);
        require(
            nt < PAGE - 256 && dword(nt) == 0x4550 && word(nt + 4) == 0x8664,
            8,
        );
        let opt = nt + 24;
        let size = dword(opt + 56);
        let code = dword(opt + 20);
        let sections = opt + word(nt + 20) as usize;
        let mut data = 0;
        for i in 0..word(nt + 6) as usize {
            let s = sections + i * 40;
            if core::slice::from_raw_parts(base.add(s), 5) == b".data" {
                data = dword(s + 12);
            }
        }
        require(size > PAGE && code != 0 && data != 0 && data < size, 9);
        let mut fixup = 0;
        if relocated {
            let reloc = dword(opt + 112 + 5 * 8);
            require(reloc != 0 && reloc + 12 <= size, 10);
            let entry = word(reloc + 8);
            require(entry >> 12 == 10, 11);
            fixup = dword(reloc) + usize::from(entry & 4095);
            require(fixup + 8 <= size, 12);
            let pointer = base.add(fixup).cast::<usize>().read_unaligned();
            require(
                pointer >= PREFERRED + code && pointer < PREFERRED + code + PAGE,
                13,
            );
        }
        Layout {
            size,
            data,
            code,
            fixup,
        }
    }
}
unsafe fn query(process: Handle, p: *const u8, protect: u32, allocation: usize) {
    let mut q: MemoryBasicInformation = unsafe { core::mem::zeroed() };
    require(
        unsafe {
            VirtualQueryEx(
                process,
                p.cast(),
                &mut q,
                size_of::<MemoryBasicInformation>(),
            )
        } == size_of::<MemoryBasicInformation>()
            && q.state == 0x1000
            && q.kind == 0x1000000
            && q.protect == protect
            && q.allocation_base as usize == allocation
            && q.allocation_protect == 0x80,
        14,
    );
}
unsafe fn no_view(process: Handle, p: *const u8) {
    let mut q: MemoryBasicInformation = unsafe { core::mem::zeroed() };
    require(
        unsafe {
            VirtualQueryEx(
                process,
                p.cast(),
                &mut q,
                size_of::<MemoryBasicInformation>(),
            )
        } == size_of::<MemoryBasicInformation>()
            && q.state == 0x10000,
        15,
    );
}
unsafe fn map(
    h: Handle,
    target: Handle,
    base: usize,
    offset: i64,
    size: usize,
    protection: u32,
    status: i32,
) -> (*mut u8, usize) {
    unsafe {
        let mut b = base as *mut c_void;
        let mut n = size;
        let mut off = offset;
        require(
            NtMapViewOfSection(h, target, &mut b, 0, 0, &mut off, &mut n, 2, 0, protection)
                == status,
            16,
        );
        require(
            !b.is_null() && (base == 0 || b as usize == base) && off == offset && n != 0,
            17,
        );
        (b.cast(), n)
    }
}
unsafe fn unmap(target: Handle, p: *const u8) {
    require(unsafe { NtUnmapViewOfSection(target, p.cast()) } == 0, 18);
}
unsafe fn create(file: Handle, access: u32, maximum: *const i64) -> Handle {
    let mut h = null_mut();
    require(
        unsafe { NtCreateSection(&mut h, access, null(), maximum, 2, SEC_IMAGE, file) } == 0
            && !h.is_null(),
        19,
    );
    h
}
unsafe fn child() {
    unsafe {
        // The previous Win32 process profile does not implement
        // CREATE_SUSPENDED; wait before touching the remote view.
        let mapped = OpenEventW(0x100000, 0, wide(MAPPED).as_ptr());
        require(
            !mapped.is_null()
                && WaitForSingleObject(mapped, 30000) == 0
                && CloseHandle(mapped) != 0,
            82,
        );
        let p = PREFERRED as *mut u8;
        let layout = layout(p, true);
        query(GetCurrentProcess(), p, 2, PREFERRED);
        let data = p.add(layout.data);
        query(GetCurrentProcess(), data, 8, PREFERRED);
        require(data.read_volatile() == 0x51, 20);
        data.write_volatile(0x73);
        query(GetCurrentProcess(), data, 4, PREFERRED);
        let ready = OpenEventW(2, 0, wide(READY).as_ptr());
        let go = OpenEventW(0x100000, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 21);
        require(
            SetEvent(ready) != 0 && WaitForSingleObject(go, 30000) == 0,
            22,
        );
        no_view(GetCurrentProcess(), p);
        require(CloseHandle(ready) != 0 && CloseHandle(go) != 0, 23);
    }
}
unsafe fn run(folder: &[u16], exe: &[u16]) {
    unsafe {
        let end = exe.iter().rposition(|&c| c == 92 || c == 47).unwrap_or(0);
        let source = join(&exe[..end], "raw-image.dll");
        let path = join(folder, "raw-view.dll");
        copy(&source, &path);
        let f = open(&path, 0x80000000, 3);
        let mut bad = null_mut();
        require(
            NtCreateSection(&mut bad, ALL, null(), null(), 2, SEC_IMAGE, null_mut()) as u32
                == 0xc0000020
                && bad.is_null(),
            24,
        );
        require(
            NtCreateSection(&mut bad, ALL, null(), null(), 4, SEC_IMAGE, f) as u32 == 0xc0000022
                && bad.is_null(),
            25,
        );
        let mut too_big = 0x1000000i64;
        let st = NtCreateSection(&mut bad, ALL, null(), &raw mut too_big, 2, SEC_IMAGE, f);
        // Windows can retain an inactive image control area, so a failed
        // first extension and a cached size rejection have distinct statuses.
        require(
            matches!(st as u32, 0xc0000087 | 0xc0000040) && bad.is_null(),
            26,
        );
        let limited = create(f, 4, null());
        let mut b = null_mut();
        let mut n = 0;
        require(
            NtMapViewOfSection(
                limited,
                GetCurrentProcess(),
                &mut b,
                0,
                0,
                null_mut(),
                &mut n,
                2,
                0,
                4,
            ) as u32
                == 0xc0000022
                && b.is_null()
                && n == 0,
            27,
        );
        require(CloseHandle(limited) != 0, 28);
        let section = create(f, ALL, null());
        require(
            NtCreateSection(&mut bad, ALL, null(), &raw mut too_big, 2, SEC_IMAGE, f) as u32
                == 0xc0000040
                && bad.is_null(),
            64,
        );
        let process = GetCurrentProcess();
        let (a, bytes) = map(section, process, 0, 0, 0, 4, 0);
        require(a as usize == PREFERRED, 29);
        let l = layout(a, true);
        require(bytes == l.size, 30);
        query(process, a, 2, PREFERRED);
        query(process, a.add(l.code), 0x20, PREFERRED);
        query(process, a.add(l.data), 8, PREFERRED);
        require(GetModuleHandleW(path.as_ptr()).is_null(), 31);
        let (second, n) = map(section, process, SECOND, 0, 0, 2, REBASED);
        require(n == bytes && layout(second, true).fixup == l.fixup, 32);
        query(process, second.add(l.data), 8, SECOND);
        let d = a.add(l.data);
        let e = second.add(l.data);
        require(d.read_volatile() == 0x51 && e.read_volatile() == 0x51, 33);
        d.write_volatile(0x62);
        query(process, d, 4, PREFERRED);
        require(e.read_volatile() == 0x51, 34);
        // Capture raw file bytes into two image COW pages through a kernel
        // output copy; the other view and executable's file stay unchanged.
        let mut raw = [0u8; 32];
        let mut count = 0;
        require(
            SetFilePointerEx(f, 0, null_mut(), 0) != 0
                && ReadFile(f, raw.as_mut_ptr().cast(), 32, &mut count, null_mut()) != 0
                && count == 32
                && &raw[..2] == b"MZ",
            74,
        );
        require(
            d.add(PAGE).read_volatile() == 0x51 && e.add(PAGE).read_volatile() == 0x51,
            75,
        );
        let output = d.add(PAGE - 7);
        require(
            SetFilePointerEx(f, 0, null_mut(), 0) != 0
                && ReadFile(f, output.cast(), 32, &mut count, null_mut()) != 0
                && count == 32,
            76,
        );
        require(
            core::slice::from_raw_parts(output, 32) == raw
                && output.sub(1).read_volatile() == 0x51
                && output.add(32).read_volatile() == 0x51
                && core::slice::from_raw_parts(e.add(PAGE - 7), 32) == [0x51; 32],
            77,
        );
        query(process, d.add(PAGE), 4, PREFERRED);
        query(process, e.add(PAGE), 8, SECOND);
        // The same source can be a real loaded module as well. Its
        // relocated pointer must not alter either raw image view.
        let loaded = LoadLibraryExW(path.as_ptr(), null_mut(), 0);
        require(
            !loaded.is_null() && loaded as usize != PREFERRED && loaded as usize != SECOND,
            78,
        );
        let probe = GetProcAddress(loaded, b"Probe\0".as_ptr().cast());
        require(!probe.is_null(), 79);
        let proc: unsafe extern "system" fn() -> u32 = core::mem::transmute(probe);
        require(proc() == 0x137 && FreeLibrary(loaded) != 0, 80);
        require(
            layout(a, true).fixup == l.fixup
                && layout(second, true).fixup == l.fixup
                && d.read_volatile() == 0x62
                && e.read_volatile() == 0x51,
            81,
        );

        let (part, n) = map(section, process, PARTIAL, 0x10000, PAGE, 2, REBASED);
        require(n == PAGE && part.read_volatile() == 0x37, 35);
        query(process, part, 2, PARTIAL);
        unmap(process, part.add(17));
        no_view(process, part);
        let mut max = PAGE as i64;
        let short = create(f, ALL, &raw mut max);
        let (part, n) = map(short, process, PARTIAL, 0, 0, 2, REBASED);
        require(n == PAGE && part.read_volatile() == b'M', 36);
        no_view(process, part.add(PAGE));
        unmap(process, part);
        require(CloseHandle(short) != 0, 37);

        // Win32 named image mapping uses the same native object. Closing
        // both handles leaves the independent view alive.
        let name = wide("Local\\DeadOS.RawImageSection");
        let h = CreateFileMappingW(f, null(), SEC_IMAGE | 2, 0, 0, name.as_ptr());
        require(!h.is_null(), 38);
        // FILE_MAP_EXECUTE is a Win32 flag, not the native section access bit.
        let executable = OpenFileMappingW(0x24, 0, name.as_ptr());
        require(!executable.is_null(), 113);
        let executable_view = MapViewOfFileEx(
            executable, 0x24, 0, 0, 0, null_mut(),
        ).cast::<u8>();
        require(!executable_view.is_null() && executable_view.read_volatile() == b'M', 114);
        require(UnmapViewOfFile(executable_view.cast()) != 0 && CloseHandle(executable) != 0, 115);
        // Execute alone follows the no-access request path; SEC_IMAGE still
        // uses the PE flags for its view. The original read handle admits it.
        let executable_view = MapViewOfFileEx(h, 0x20, 0, 0, 0, null_mut()).cast::<u8>();
        require(!executable_view.is_null() && executable_view.read_volatile() == b'M', 116);
        require(UnmapViewOfFile(executable_view.cast()) != 0, 117);
        let opened = OpenFileMappingW(4, 0, name.as_ptr());
        require(!opened.is_null(), 39);
        let v = MapViewOfFileEx(opened, 4, 0, 0, 0, PARTIAL as *mut c_void).cast::<u8>();
        require(v as usize == PARTIAL, 40);
        require(CloseHandle(h) != 0 && CloseHandle(opened) != 0, 41);
        require(v.add(l.data).read_volatile() == 0x51, 42);
        require(UnmapViewOfFile(v.cast()) != 0, 43);

        // Map into an independently running process that waits before
        // touching the remote view and has no section or file handle.
        let mapped = CreateEventW(null(), 1, 0, wide(MAPPED).as_ptr());
        require(!mapped.is_null(), 83);
        let ready = CreateEventW(null(), 1, 0, wide(READY).as_ptr());
        let go = CreateEventW(null(), 1, 0, wide(GO).as_ptr());
        require(!ready.is_null() && !go.is_null(), 44);
        let mut cmd: Vec<u16> = "\"".encode_utf16().collect();
        cmd.extend_from_slice(exe);
        cmd.extend("\" child".encode_utf16());
        cmd.push(0);
        let mut name = exe.to_vec();
        name.push(0);
        let mut child = ProcessInformation::new();
        require(
            CreateProcessW(
                name.as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut child,
            ) != 0,
            45,
        );
        let (remote, n) = map(section, child.process, PREFERRED, 0, 0, 2, 0);
        require(n == bytes, 46);
        query(child.process, remote.add(l.data), 8, PREFERRED);
        require(CloseHandle(section) != 0 && CloseHandle(f) != 0, 47);
        require(CloseHandle(child.thread) != 0 && SetEvent(mapped) != 0, 48);
        require(WaitForSingleObject(ready, 30000) == 0, 49);
        query(child.process, remote.add(l.data), 4, PREFERRED);
        require(d.read_volatile() == 0x62 && e.read_volatile() == 0x51, 50);
        require(
            FlushViewOfFile(a.cast(), 0) != 0 && K32EmptyWorkingSet(process) != 0,
            51,
        );
        require(
            d.read_volatile() == 0x62
                && e.read_volatile() == 0x51
                && core::slice::from_raw_parts(output, 32) == raw,
            52,
        );
        unmap(child.process, remote.add(l.data));
        require(
            SetEvent(go) != 0 && WaitForSingleObject(child.process, 30000) == 0,
            53,
        );
        let mut code = 1;
        require(
            GetExitCodeProcess(child.process, &mut code) != 0 && code == 0,
            54,
        );
        require(
            CloseHandle(child.process) != 0
                && CloseHandle(ready) != 0
                && CloseHandle(go) != 0
                && CloseHandle(mapped) != 0,
            55,
        );
        unmap(process, a.add(l.code));
        unmap(process, second);
        no_view(process, a);
        no_view(process, second);
        let f = open(&path, 0x80000000, 3);
        let h = create(f, ALL, null());
        let (again, _) = map(h, process, PREFERRED, 0, 0, 2, 0);
        require(
            again.add(l.data).read_volatile() == 0x51
                && core::slice::from_raw_parts(again.add(l.data + PAGE - 7), 32) == [0x51; 32],
            56,
        );
        require(CloseHandle(h) != 0 && CloseHandle(f) != 0, 57);
        unmap(process, again);
        require(DeleteFileW(path.as_ptr()) != 0, 58);

        // A non-PE file must never acquire an image lease on failure.
        let malformed = join(folder, "raw-bad.bin");
        let f = open(&malformed, 0xc0000000, 2);
        let data = *b"not a PE";
        let mut n = 0;
        require(
            WriteFile(
                f,
                data.as_ptr().cast(),
                data.len() as u32,
                &mut n,
                null_mut(),
            ) != 0
                && n == data.len() as u32,
            59,
        );
        require(
            NtCreateSection(&mut bad, ALL, null(), null(), 2, SEC_IMAGE, f) as u32 == 0xc000012f
                && bad.is_null(),
            60,
        );
        require(
            CreateFileMappingW(f, null(), SEC_IMAGE | 2, 0, 0, null()).is_null()
                && GetLastError() == 193,
            61,
        );
        require(
            CloseHandle(f) != 0 && DeleteFileW(malformed.as_ptr()) != 0,
            62,
        );
    }
}
/// Exercise both final-owner orders on the same copied persistent DLL.
unsafe fn loader_first(folder: &[u16], exe: &[u16]) {
    unsafe {
        let end = exe.iter().rposition(|&c| c == 92 || c == 47).unwrap_or(0);
        let path = join(folder, "loader-first.dll");
        copy(&join(&exe[..end], "raw-image.dll"), &path);
        let process = GetCurrentProcess();
        let loaded = LoadLibraryExW(path.as_ptr(), null_mut(), 0);
        require(!loaded.is_null(), 90);
        let f = open(&path, 0x80000000, 3);
        let section = create(f, ALL, null());
        require(CloseHandle(f) != 0, 91);
        let base = if loaded as usize == SECOND { PARTIAL } else { SECOND };
        let (raw, _) = map(section, process, base, 0, 0, 2, REBASED);
        require(FreeLibrary(loaded) != 0, 92);
        require(GetModuleHandleW(path.as_ptr()).is_null(), 93);
        // The only remaining owner is now the section. Trim before the
        // first read and verify that the untouched file pages still fault in.
        require(K32EmptyWorkingSet(process) != 0, 94);
        let l = layout(raw, true);
        require(raw.add(l.data).read_volatile() == 0x51, 95);
        require(DeleteFileW(path.as_ptr()) == 0, 96);
        // Reacquire a loader reference while a native view owns the source.
        let loaded = LoadLibraryExW(path.as_ptr(), null_mut(), 0);
        require(!loaded.is_null(), 97);
        require(CloseHandle(section) != 0, 98);
        unmap(process, raw);
        no_view(process, raw);
        require(DeleteFileW(path.as_ptr()) == 0, 99);
        require(K32EmptyWorkingSet(process) != 0, 100);
        let probe = GetProcAddress(loaded, b"Probe\0".as_ptr().cast());
        require(!probe.is_null(), 101);
        let proc: unsafe extern "system" fn() -> u32 = core::mem::transmute(probe);
        require(proc() == 0x137 && FreeLibrary(loaded) != 0, 102);
        require(DeleteFileW(path.as_ptr()) != 0, 103);

        // A failed process-attach callback rolls back the loader's loan
        // but must leave the native section's own backing usable.
        let path = join(folder, "loader-reject.dll");
        copy(&join(&exe[..end], "loader-fail.dll"), &path);
        let f = open(&path, 0x80000000, 3);
        let section = create(f, ALL, null());
        require(CloseHandle(f) != 0, 104);
        require(
            LoadLibraryExW(path.as_ptr(), null_mut(), 0).is_null()
                && GetLastError() == 1114,
            105,
        );
        require(GetModuleHandleW(path.as_ptr()).is_null(), 106);
        let raw = MapViewOfFileEx(section, 4, 0, 0, 0, null_mut()).cast::<u8>();
        require(!raw.is_null() && CloseHandle(section) != 0, 107);
        require(K32EmptyWorkingSet(process) != 0, 108);
        require(raw.read_volatile() == b'M' && raw.add(1).read_volatile() == b'Z', 109);
        require(DeleteFileW(path.as_ptr()) == 0, 110);
        require(UnmapViewOfFile(raw.cast()) != 0, 111);
        require(DeleteFileW(path.as_ptr()) != 0, 112);
    }
}
unsafe fn extra_layouts(exe: &[u16]) {
    unsafe {
        let end = exe.iter().rposition(|&c| c == 92 || c == 47).unwrap_or(0);
        let process = GetCurrentProcess();
        let f = open(&join(&exe[..end], "raw-image-gaps.dll"), 0x80000000, 3);
        let h = create(f, ALL, null());
        let (p, n) = map(h, process, PREFERRED, 0, 0, 2, 0);
        let l = layout(p, true);
        require(n == l.size && l.code == 65536, 65);
        let mut gap: MemoryBasicInformation = core::mem::zeroed();
        require(
            VirtualQuery(
                p.add(PAGE).cast(),
                &mut gap,
                size_of::<MemoryBasicInformation>(),
            ) == size_of::<MemoryBasicInformation>()
                && gap.state == 0x2000
                && gap.kind == 0x1000000
                && gap.protect == 0
                && gap.allocation_base as usize == PREFERRED
                && gap.region_size == 65536 - PAGE,
            66,
        );
        query(process, p.add(l.code), 0x20, PREFERRED);
        require(CloseHandle(h) != 0 && CloseHandle(f) != 0, 67);
        unmap(process, p.add(PAGE)); // an interior hole still identifies the full view
        no_view(process, p);
        let f = open(&join(&exe[..end], "raw-image-bss.dll"), 0x80000000, 3);
        let h = create(f, ALL, null());
        let base = 0x1bd000000;
        let (p, n) = map(h, process, base, 0, 0, 2, 0);
        let l = layout(p, false);
        require(n == l.size && n >= 16 * 1024 * 1024, 68);
        let d = p.add(l.data);
        let last = d.add(16 * 1024 * 1024 - 1);
        query(process, d, 8, base);
        query(process, last, 8, base);
        require(d.read_volatile() == 0 && last.read_volatile() == 0, 69);
        query(process, d, 4, base);
        query(process, last, 4, base);
        d.write_volatile(0x4a);
        query(process, d, 4, base);
        query(process, last, 4, base);
        require(K32EmptyWorkingSet(process) != 0, 70);
        require(d.read_volatile() == 0x4a && last.read_volatile() == 0, 71);
        unmap(process, p);
        let (p, _) = map(h, process, base, 0, 0, 2, 0);
        require(p.add(l.data).read_volatile() == 0, 72);
        require(CloseHandle(h) != 0 && CloseHandle(f) != 0, 73);
        unmap(process, p);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (mode, rest) = command::argument(tail);
    unsafe {
        if mode.iter().copied().eq("child".encode_utf16()) {
            child();
        } else {
            require(!mode.is_empty(), 1);
            let mut exe = [0u16; 512];
            let n = GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) as usize;
            require(n != 0 && n < exe.len(), 63);
            if mode.iter().copied().eq("layouts".encode_utf16()) {
                extra_layouts(&exe[..n]);
            } else if mode.iter().copied().eq("loader-first".encode_utf16()) {
                let (folder, _) = command::argument(&tail[rest..]);
                require(!folder.is_empty(), 1);
                loader_first(&folder, &exe[..n]);
            } else {
                run(&mode, &exe[..n]);
            }
        }
        ExitProcess(0)
    }
}
