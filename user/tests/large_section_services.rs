//! Large file views: coherent aliases, buffered I/O, extension, trimming,
//! cross-process ownership and durable reopen. Limit/alias modes are
//! specifically tests of DeadOS's bounded admission and snapshot policy.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};

const MIB: usize = 1024 * 1024;
const PAGE: usize = 4096;
const INITIAL: usize = 2 * MIB + 123;
const MAP_LEN: usize = 3 * MIB + 17;
const OFFSET: usize = MIB + MIB / 2;
const MARK: usize = 2 * MIB - 3;
const CHILD: usize = 2 * MIB + 5;
const PATCH_AT: usize = 65536 + PAGE - 3;
const PATCH_LEN: usize = MIB + 7;
const END: usize = MAP_LEN + 65536;
const INVALID: Handle = usize::MAX as Handle;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn original(i: usize) -> u8 {
    ((i * 17 + i / PAGE * 37 + 11) % 251) as u8
}
fn initial(i: usize) -> u8 {
    match i {
        MARK => 0x85,
        CHILD => 0x96,
        x if x == MAP_LEN - 1 => 0xb2,
        _ if i < INITIAL => original(i),
        _ => 0,
    }
}
fn expected(i: usize) -> u8 {
    if (PATCH_AT..PATCH_AT + PATCH_LEN).contains(&i) {
        original(i - PATCH_AT) ^ 0xa7
    } else if i == END - 1 {
        0xd3
    } else {
        initial(i)
    }
}
unsafe fn open(path: &[u16], mode: u32) -> Handle {
    let h = unsafe { CreateFileW(path.as_ptr(), 0xc0000000, 7, null(), mode, 0x80, null_mut()) };
    require(h != INVALID && !h.is_null(), 1);
    h
}
unsafe fn pointer(h: Handle, at: usize, code: u32) {
    require(
        unsafe { SetFilePointerEx(h, at as i64, null_mut(), 0) } != 0,
        code,
    );
}
unsafe fn put(h: Handle, at: usize, p: *const u8, n: usize, code: u32) {
    unsafe {
        pointer(h, at, code);
        let mut done = 0;
        require(
            WriteFile(h, p.cast(), n as u32, &mut done, null_mut()) != 0 && done == n as u32,
            code,
        );
    }
}
unsafe fn get(h: Handle, at: usize, p: *mut u8, n: usize, code: u32) {
    unsafe {
        pointer(h, at, code);
        let mut done = 0;
        require(
            ReadFile(h, p.cast(), n as u32, &mut done, null_mut()) != 0 && done == n as u32,
            code,
        );
    }
}
unsafe fn length(h: Handle, n: usize, code: u32) {
    let mut actual = 0;
    require(
        unsafe { GetFileSizeEx(h, &mut actual) } != 0 && actual == n as i64,
        code,
    );
}
unsafe fn buf(n: usize) -> *mut u8 {
    let p = unsafe { VirtualAlloc(null_mut(), n, 0x3000, 4).cast::<u8>() };
    require(!p.is_null(), 2);
    p
}
unsafe fn map(h: Handle, max: usize, code: u32) -> Handle {
    let section = unsafe { CreateFileMappingW(h, null(), 4, 0, max as u32, null()) };
    require(!section.is_null(), code);
    section
}
unsafe fn view(section: Handle, access: u32, offset: usize, size: usize, code: u32) -> *mut u8 {
    let p = unsafe { MapViewOfFile(section, access, 0, offset as u32, size).cast::<u8>() };
    require(!p.is_null(), code);
    p
}
unsafe fn query(p: *mut u8, bytes: usize, code: u32) {
    let mut m = MemoryBasicInformation::default();
    require(
        unsafe { VirtualQuery(p.cast(), &mut m, size_of::<MemoryBasicInformation>()) }
            == size_of::<MemoryBasicInformation>(),
        code,
    );
    require(
        m.kind == 0x40000 && m.state == 0x1000 && m.region_size == bytes.div_ceil(PAGE) * PAGE,
        code,
    );
}
unsafe fn unmap(p: *mut u8, code: u32) {
    require(unsafe { UnmapViewOfFile(p.cast()) } != 0, code);
}
unsafe fn close(h: Handle, code: u32) {
    require(unsafe { CloseHandle(h) } != 0, code);
}
unsafe fn child(path: &[u16]) {
    unsafe {
        let h = open(path, 3);
        let section = map(h, 0, 80);
        let p = view(section, 2, OFFSET, 0, 81);
        require(p.add(MARK - OFFSET).read_volatile() == 0x85, 82);
        p.add(CHILD - OFFSET).write_volatile(0x96);
        // Retire the section handle before its independently owned view.
        close(section, 83);
        close(h, 84);
        unmap(p, 85);
    }
}
unsafe fn run_child(path: &[u16]) {
    unsafe {
        let mut executable = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), executable.as_mut_ptr(), 512) != 0,
            11,
        );
        let mut line: alloc::vec::Vec<u16> =
            "large-section-services.exe \"".encode_utf16().collect();
        line.extend_from_slice(&path[..path.len() - 1]);
        line.extend("\" child".encode_utf16());
        line.push(0);
        let mut p = ProcessInformation::new();
        require(
            CreateProcessW(
                executable.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut p,
            ) != 0,
            12,
        );
        close(p.thread, 13);
        require(WaitForSingleObject(p.process, 120000) == 0, 14);
        let mut code = 0;
        require(
            GetExitCodeProcess(p.process, &mut code) != 0 && code == 0,
            15,
        );
        close(p.process, 16);
    }
}
unsafe fn create(path: &[u16]) {
    unsafe {
        let data = buf(END);
        for i in 0..INITIAL {
            data.add(i).write(original(i));
        }
        let h = open(path, 1);
        put(h, 0, data, INITIAL, 3);
        let s = map(h, MAP_LEN, 4);
        length(h, MAP_LEN, 5);
        let a = view(s, 2, 0, 0, 6);
        query(a, MAP_LEN, 7);
        // A separate object has a nonzero-offset view of the same backing.
        let another = map(h, 0, 8);
        let b = view(another, 4, OFFSET, 0, 9);
        query(b, MAP_LEN - OFFSET, 10);
        a.add(MARK).write_volatile(0x85);
        require(b.add(MARK - OFFSET).read_volatile() == 0x85, 17);
        a.add(MAP_LEN - 1).write_volatile(0xb2);
        run_child(path);
        require(
            a.add(CHILD).read_volatile() == 0x96 && b.add(CHILD - OFFSET).read_volatile() == 0x96,
            18,
        );
        let cow = view(s, 1, OFFSET, PAGE, 19);
        let first = cow.read_volatile();
        cow.write_volatile(first ^ 0xff);
        require(a.add(OFFSET).read_volatile() == first, 20);
        // Dirty view data must be visible through a large ordinary read.
        get(h, 0, data, MAP_LEN, 21);
        for i in 0..MAP_LEN {
            require(data.add(i).read() == initial(i), 22);
        }
        for i in 0..PATCH_LEN {
            data.add(i).write(original(i) ^ 0xa7);
        }
        // A >1 MiB write must preserve unrelated dirty aliases and update
        // existing shared PFNs rather than switching the mapping identity.
        put(h, PATCH_AT, data, PATCH_LEN, 23);
        for i in [
            PATCH_AT,
            PATCH_AT + PAGE - 3,
            PATCH_AT + MIB,
            PATCH_AT + PATCH_LEN - 1,
            MARK,
            CHILD,
            MAP_LEN - 1,
        ] {
            require(a.add(i).read_volatile() == expected(i), 24);
        }
        require(
            cow.read_volatile() == first ^ 0xff && b.add(MARK - OFFSET).read_volatile() == 0x85,
            25,
        );
        put(h, END - 1, &0xd3, 1, 26);
        length(h, END, 27);
        let enlarged = map(h, 0, 28);
        let t = view(enlarged, 4, 3 * MIB, 0, 29);
        require(t.add(END - 1 - 3 * MIB).read_volatile() == 0xd3, 30);
        require(
            FlushViewOfFile(a.cast(), 0) != 0 && FlushFileBuffers(h) != 0,
            31,
        );
        // A trim can page out the whole private buffer. Free it before the
        // trim so the subsequent large read tests the file-backed path, not
        // the separate bounded private paging-pool admission policy.
        require(VirtualFree(data.cast(), 0, 0x8000) != 0, 40);
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 32);
        require(
            a.add(MARK).read_volatile() == 0x85
                && b.add(CHILD - OFFSET).read_volatile() == 0x96
                && a.add(MAP_LEN - 1).read_volatile() == 0xb2,
            33,
        );
        require(cow.read_volatile() == first ^ 0xff, 34);
        close(s, 35);
        close(another, 35);
        close(enlarged, 35);
        unmap(cow, 36);
        unmap(t, 36);
        unmap(b, 36);
        unmap(a, 36);
        let data = buf(END);
        get(h, 0, data, END, 37);
        for i in 0..END {
            require(data.add(i).read() == expected(i), 38);
        }
        close(h, 39);
        require(VirtualFree(data.cast(), 0, 0x8000) != 0, 40);
    }
}
unsafe fn verify(path: &[u16]) {
    unsafe {
        let h = open(path, 3);
        length(h, END, 41);
        let s = map(h, 0, 42);
        let view = view(s, 4, 0, 0, 43);
        query(view, END, 44);
        for i in [PATCH_AT, PATCH_AT + MIB, MARK, CHILD, MAP_LEN - 1, END - 1] {
            require(view.add(i).read_volatile() == expected(i), 45);
        }
        close(s, 46);
        unmap(view, 47);
        let p = buf(END);
        get(h, 0, p, END, 48);
        for i in 0..END {
            require(p.add(i).read() == expected(i), 49);
        }
        require(VirtualFree(p.cast(), 0, 0x8000) != 0, 50);
        close(h, 51);
        require(DeleteFileW(path.as_ptr()) != 0, 52);
    }
}
unsafe fn limit(path: &[u16], cap: usize) {
    unsafe {
        let h = open(path, 1);
        put(h, 0, &0x4b, 1, 53);
        require(
            CreateFileMappingW(h, null(), 4, 0, (cap + 1) as u32, null()).is_null(),
            54,
        );
        length(h, 1, 55);
        let s = map(h, cap, 56);
        length(h, cap, 57);
        let a = view(s, 2, 0, 0, 58);
        query(a, cap, 59);
        require(a.read_volatile() == 0x4b, 60);
        a.add(cap - 1).write_volatile(0x5e);
        let b = view(s, 4, cap - 65536, 0, 61);
        require(b.add(65535).read_volatile() == 0x5e, 62);
        require(MapViewOfFile(s, 4, 0, 1, 1).is_null(), 63);
        require(MapViewOfFile(s, 4, 0, cap as u32, 1).is_null(), 64);
        require(
            FlushViewOfFile(a.cast(), 0) != 0 && FlushFileBuffers(h) != 0,
            65,
        );
        close(s, 66);
        unmap(a, 67);
        unmap(b, 67);
        let mut last = 0;
        get(h, cap - 1, &mut last, 1, 68);
        require(last == 0x5e, 69);
        close(h, 70);
        require(DeleteFileW(path.as_ptr()) != 0, 71);
    }
}
unsafe fn alias_io(path: &[u16]) {
    unsafe {
        let n = MIB + PAGE * 2;
        let overlap = PAGE;
        let count = MIB + 19;
        let data = buf(n);
        for i in 0..n {
            data.add(i).write(original(i));
        }
        let h = open(path, 1);
        put(h, 0, data, n, 90);
        let s = map(h, 0, 91);
        let a = view(s, 2, 0, 0, 92);
        // Captured source overlaps the destination file range.
        put(h, overlap, a, count, 93);
        get(h, 0, data, n, 94);
        for i in 0..n {
            let want = if (overlap..overlap + count).contains(&i) {
                original(i - overlap)
            } else {
                original(i)
            };
            require(data.add(i).read() == want, 95);
        }
        // The destination overlaps the source file range during ReadFile.
        // All source bytes must have been snapped before modifying the view.
        get(h, 0, a.add(overlap), count, 96);
        for i in 0..count {
            require(a.add(overlap + i).read_volatile() == data.add(i).read(), 97);
        }
        require(
            FlushViewOfFile(a.cast(), 0) != 0 && FlushFileBuffers(h) != 0,
            98,
        );
        unmap(a, 99);
        close(s, 99);
        close(h, 99);
        require(
            VirtualFree(data.cast(), 0, 0x8000) != 0 && DeleteFileW(path.as_ptr()) != 0,
            100,
        );
    }
}
/// One-shot transport read error during the old-page portion of a
/// large mapped-file replacement. The candidate's first MiB has already
/// been streamed, but neither the file nor its dirty aliases may change.
unsafe fn fault(path: &[u16]) {
    unsafe {
        let data = buf(INITIAL);
        for i in 0..INITIAL {
            data.add(i).write(original(i));
        }
        let h = open(path, 1);
        put(h, 0, data, INITIAL, 101);
        require(FlushFileBuffers(h) != 0, 102);
        close(h, 102);
        Sleep(2000);
        let h = open(path, 3);
        let s = map(h, 0, 103);
        let a = view(s, 2, 0, 0, 104);
        a.add(MARK).write_volatile(0x85);
        // The first page is resident; the page at 1 MiB is cold and only
        // partially covered by the captured replacement.
        require(a.read_volatile() == original(0), 105);
        data.write_bytes(0x77, PATCH_LEN);
        pointer(h, 0, 106);
        let mut done = 0;
        require(
            WriteFile(h, data.cast(), PATCH_LEN as u32, &mut done, null_mut()) == 0
                && GetLastError() == 1117,
            107,
        );
        let mut pos = -1;
        require(SetFilePointerEx(h, 0, &mut pos, 1) != 0 && pos == 0, 108);
        length(h, INITIAL, 109);
        require(
            a.read_volatile() == original(0) && a.add(MARK).read_volatile() == 0x85,
            110,
        );
        put(h, 0, data, PATCH_LEN, 111);
        require(
            a.read_volatile() == 0x77
                && a.add(PATCH_LEN - 1).read_volatile() == 0x77
                && a.add(PATCH_LEN).read_volatile() == original(PATCH_LEN)
                && a.add(MARK).read_volatile() == 0x85,
            112,
        );
        require(
            FlushViewOfFile(a.cast(), 0) != 0 && FlushFileBuffers(h) != 0,
            113,
        );
        unmap(a, 114);
        close(s, 114);
        get(h, 0, data, INITIAL, 115);
        for i in 0..INITIAL {
            let want = if i < PATCH_LEN {
                0x77
            } else if i == MARK {
                0x85
            } else {
                original(i)
            };
            require(data.add(i).read() == want, 116);
        }
        close(h, 117);
        require(
            VirtualFree(data.cast(), 0, 0x8000) != 0 && DeleteFileW(path.as_ptr()) != 0,
            118,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    require(!arg.is_empty(), 120);
    let (mode, _) = command::argument(&tail[rest..]);
    let path = command::terminated(&arg);
    unsafe {
        if mode.iter().copied().eq("child".encode_utf16()) {
            child(&path);
        } else if mode.iter().copied().eq("verify".encode_utf16()) {
            verify(&path);
        } else if mode.iter().copied().eq("limit".encode_utf16()) {
            limit(&path, 8 * MIB);
        } else if mode.iter().copied().eq("dos-limit".encode_utf16()) {
            limit(&path, MIB);
        } else if mode.iter().copied().eq("fault".encode_utf16()) {
            fault(&path);
        } else if mode.iter().copied().eq("alias".encode_utf16()) {
            alias_io(&path);
        } else {
            create(&path);
        }
        ExitProcess(0)
    }
}
