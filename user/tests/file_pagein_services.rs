//! Verify byte-exact local mapped-file refaults, offsets and kernel captures
//! using the same ordinary PE on Windows NT and DeadOS.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};

const PAGE: usize = 4096;
const VIEW: usize = 65536;
const LENGTH: usize = VIEW + 2 * PAGE + 17;
const SRC: usize = VIEW + PAGE - 3;
const TARGET: usize = 113;
const MARK: usize = VIEW + 101;
const AFTER_TRIM: usize = VIEW + PAGE + 37;
const DEST: usize = VIEW + 2 * PAGE - 2;
const COPY: usize = 9;
const INVALID: Handle = usize::MAX as Handle;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn original(at: usize) -> u8 {
    ((at * 17 + (at / PAGE) * 29 + 11) % 251) as u8
}
fn expected(at: usize) -> u8 {
    match at {
        MARK => 0xd1,
        AFTER_TRIM => 0xd2,
        x if x == LENGTH - 1 => 0xd3,
        x if (TARGET..TARGET + COPY).contains(&x) => original(SRC + x - TARGET),
        x if (DEST..DEST + COPY).contains(&x) => original(SRC + x - DEST),
        _ => original(at),
    }
}
fn small_path(path: &[u16]) -> alloc::vec::Vec<u16> {
    let mut out = path[..path.len() - 1].to_vec();
    out.extend(".s".encode_utf16());
    out.push(0);
    out
}
unsafe fn file(path: &[u16], access: u32, disposition: u32) -> Handle {
    let f = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            3,
            null(),
            disposition,
            0x80,
            null_mut(),
        )
    };
    require(f != INVALID && !f.is_null(), 1);
    f
}
unsafe fn write(f: Handle, offset: usize, input: *const u8, count: usize, code: u32) {
    unsafe {
        let mut done = 0;
        require(SetFilePointerEx(f, offset as i64, null_mut(), 0) != 0, code);
        require(
            WriteFile(f, input.cast(), count as u32, &mut done, null_mut()) != 0
                && done as usize == count,
            code,
        );
    }
}
unsafe fn read(f: Handle, offset: usize, output: *mut u8, count: usize, code: u32) {
    unsafe {
        let mut done = 0;
        require(SetFilePointerEx(f, offset as i64, null_mut(), 0) != 0, code);
        require(
            ReadFile(f, output.cast(), count as u32, &mut done, null_mut()) != 0
                && done as usize == count,
            code,
        );
    }
}
unsafe fn create(path: &[u16]) {
    unsafe {
        let f = file(path, 0xc0000000, 1);
        let data = VirtualAlloc(null_mut(), LENGTH, 0x3000, 4).cast::<u8>();
        require(!data.is_null(), 2);
        for i in 0..LENGTH {
            data.add(i).write(original(i));
        }
        write(f, 0, data, LENGTH, 3);
        require(VirtualFree(data.cast(), 0, 0x8000) != 0, 4);
        let section = CreateFileMappingW(f, null(), 4, 0, 0, null());
        require(!section.is_null(), 5);
        let view = MapViewOfFile(section, 2, 0, VIEW as u32, 0).cast::<u8>();
        let all = MapViewOfFile(section, 4, 0, 0, 0).cast::<u8>();
        require(!view.is_null() && !all.is_null(), 6);
        // Let the clean published cache age while the section and handles
        // remain open. The pending pages must still refault from disk.
        Sleep(1500);
        // Capture across two nonresident pages at a nonzero view offset.
        // No direct user access has materialized either shared page.
        write(f, TARGET, view.add(SRC - VIEW), COPY, 7);
        for i in 0..COPY {
            require(all.add(TARGET + i).read_volatile() == original(SRC + i), 8);
        }
        require(view.read_volatile() == original(VIEW), 9);
        require(
            view.add(LENGTH - VIEW - 1).read_volatile() == original(LENGTH - 1),
            10,
        );
        // A different pending alias must prefer resident dirty data over
        // disk until a successful file publication.
        view.add(MARK - VIEW).write_volatile(0xd1);
        Sleep(1200);
        require(all.add(MARK).read_volatile() == 0xd1, 11);
        require(
            FlushViewOfFile(view.cast(), 0) != 0 && FlushFileBuffers(f) != 0,
            12,
        );
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 13);
        // Buffered replacement relocates the backing extent/bank. A later
        // fault must read the new publication, not a stale physical LBA.
        write(f, AFTER_TRIM, [0xd2].as_ptr(), 1, 14);
        require(view.add(AFTER_TRIM - VIEW).read_volatile() == 0xd2, 15);
        require(all.add(MARK).read_volatile() == 0xd1, 16);
        // Output spans one pending shared page and the partial EOF page.
        read(f, TARGET, view.add(DEST - VIEW), COPY, 17);
        view.add(LENGTH - VIEW - 1).write_volatile(0xd3);
        require(
            SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) != 0,
            18,
        );
        for i in 0..LENGTH {
            require(all.add(i).read_volatile() == expected(i), 19);
        }
        require(
            FlushViewOfFile(view.cast(), 0) != 0 && FlushFileBuffers(f) != 0,
            28,
        );
        require(
            UnmapViewOfFile(view.cast()) != 0
                && UnmapViewOfFile(all.cast()) != 0
                && CloseHandle(section) != 0
                && CloseHandle(f) != 0,
            20,
        );

        // NTFS can store this entire file inside the resident MFT record.
        // The same small-range read also exercises EOF clipping elsewhere.
        let name = small_path(path);
        let f = file(&name, 0xc0000000, 1);
        let small: [u8; 27] = core::array::from_fn(|i| original(i));
        write(f, 0, small.as_ptr(), small.len(), 21);
        let s = CreateFileMappingW(f, null(), 4, 0, 0, null());
        require(!s.is_null(), 22);
        let p = MapViewOfFile(s, 2, 0, 0, 0).cast::<u8>();
        require(!p.is_null(), 23);
        require(p.add(26).read_volatile() == original(26), 24);
        p.add(13).write_volatile(0xd4);
        require(K32EmptyWorkingSet(GetCurrentProcess()) != 0, 25);
        require(
            p.add(13).read_volatile() == 0xd4 && p.add(26).read_volatile() == original(26),
            26,
        );
        require(
            FlushViewOfFile(p.cast(), 0) != 0 && FlushFileBuffers(f) != 0,
            29,
        );
        require(
            UnmapViewOfFile(p.cast()) != 0 && CloseHandle(s) != 0 && CloseHandle(f) != 0,
            27,
        );
    }
}
unsafe fn verify(path: &[u16]) {
    unsafe {
        let f = file(path, 0x80000000, 3);
        let mut size = 0;
        require(
            GetFileSizeEx(f, &mut size) != 0 && size == LENGTH as i64,
            50,
        );
        let mut data = [0u8; PAGE];
        for offset in (0..LENGTH).step_by(PAGE) {
            let count = (LENGTH - offset).min(PAGE);
            read(f, offset, data.as_mut_ptr(), count, 51);
            for i in 0..count {
                require(data[i] == expected(offset + i), 52);
            }
        }
        require(CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0, 53);
        let name = small_path(path);
        let f = file(&name, 0x80000000, 3);
        require(GetFileSizeEx(f, &mut size) != 0 && size == 27, 54);
        read(f, 0, data.as_mut_ptr(), 27, 55);
        for i in 0..27 {
            require(data[i] == if i == 13 { 0xd4 } else { original(i) }, 56);
        }
        require(CloseHandle(f) != 0 && DeleteFileW(name.as_ptr()) != 0, 57);
    }
}

// Separate scratch-guest fault-injection profile: the first data-sector
// read of a newly created file fails once in the block transport.
unsafe fn fault_child(path: &[u16]) {
    unsafe {
        let f = file(path, 0x80000000, 3);
        let section = CreateFileMappingW(f, null(), 2, 0, 0, null());
        require(!section.is_null(), 60);
        let p = MapViewOfFile(section, 4, 0, 0, 0).cast::<u8>();
        require(!p.is_null(), 61);
        require(p.read_volatile() == 0x5a, 62);
        require(
            UnmapViewOfFile(p.cast()) != 0 && CloseHandle(section) != 0 && CloseHandle(f) != 0,
            63,
        );
    }
}
unsafe fn fault_parent(path: &[u16]) {
    unsafe {
        let f = file(path, 0xc0000000, 1);
        let data = [0x5a; PAGE];
        write(f, 0, data.as_ptr(), data.len(), 64);
        // Keep the writer description open while the children fault.
        // Mapped nonresident reads always consult storage, even on a cache hit.
        let mut exe = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), exe.as_mut_ptr(), 512) != 0,
            66,
        );
        for expected in [0xc0000006u32, 0] {
            let mut cmd: alloc::vec::Vec<u16> =
                "file-pagein-services.exe \"".encode_utf16().collect();
            cmd.extend_from_slice(&path[..path.len() - 1]);
            cmd.extend("\" fault-child".encode_utf16());
            cmd.push(0);
            let mut process = ProcessInformation::new();
            require(
                CreateProcessW(
                    exe.as_ptr(),
                    cmd.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    0,
                    null(),
                    null(),
                    &StartupInfo::new(),
                    &mut process,
                ) != 0,
                67,
            );
            require(
                CloseHandle(process.thread) != 0
                    && WaitForSingleObject(process.process, 30000) == 0,
                68,
            );
            let mut code = 0;
            require(
                GetExitCodeProcess(process.process, &mut code) != 0 && code == expected,
                69,
            );
            require(CloseHandle(process.process) != 0, 70);
        }
        // The failed page-in must not have altered the committed file.
        require(CloseHandle(f) != 0, 65);
        let f = file(path, 0x80000000, 3);
        let mut out = [0; PAGE];
        read(f, 0, out.as_mut_ptr(), PAGE, 71);
        require(
            out == data && CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0,
            72,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    require(!arg.is_empty(), 90);
    let (mode, _) = command::argument(&tail[rest..]);
    let path = command::terminated(&arg);
    unsafe {
        if mode.iter().copied().eq("verify".encode_utf16()) {
            verify(&path);
        } else if mode.iter().copied().eq("fault-child".encode_utf16()) {
            fault_child(&path);
        } else if mode.iter().copied().eq("fault-parent".encode_utf16()) {
            fault_parent(&path);
        } else {
            create(&path);
        }
        ExitProcess(0);
    }
}
