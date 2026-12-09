//! Byte-exact transactional range-write probe. "pressure" measures DeadOS's
//! cache ownership, not a Windows caching-policy guarantee.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};

const PAGE: usize = 4096;
const LENGTH: usize = 64 * PAGE + 17;
const PATCH_AT: usize = PAGE - 3;
const PATCH: &[u8] = b"range-patch!!";
const BLOCK_AT: usize = 20 * PAGE;
const TAIL_AT: usize = LENGTH + 32 * PAGE + 7;
const TAIL: &[u8] = b"tail!";
const FINAL: usize = TAIL_AT + TAIL.len();
const INVALID: Handle = usize::MAX as Handle;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn original(at: usize) -> u8 {
    ((at * 17 + at / PAGE * 37 + 11) % 251) as u8
}
fn expected(at: usize) -> u8 {
    if (PATCH_AT..PATCH_AT + PATCH.len()).contains(&at) {
        PATCH[at - PATCH_AT]
    } else if (BLOCK_AT..BLOCK_AT + PAGE).contains(&at) {
        0xd5
    } else if at < LENGTH {
        original(at)
    } else if (TAIL_AT..FINAL).contains(&at) {
        TAIL[at - TAIL_AT]
    } else {
        0
    }
}
unsafe fn open(path: &[u16], disposition: u32) -> Handle {
    let h = unsafe {
        CreateFileW(
            path.as_ptr(),
            0xc0000000,
            7,
            null(),
            disposition,
            0x80,
            null_mut(),
        )
    };
    require(h != INVALID && !h.is_null(), 1);
    h
}
unsafe fn seek(f: Handle, at: usize, code: u32) {
    require(
        unsafe { SetFilePointerEx(f, at as i64, null_mut(), 0) } != 0,
        code,
    );
}
unsafe fn size(f: Handle, expected: usize, code: u32) {
    let mut actual = 0;
    require(
        unsafe { GetFileSizeEx(f, &mut actual) } != 0 && actual == expected as i64,
        code,
    );
}
unsafe fn write(f: Handle, at: usize, bytes: &[u8], code: u32) {
    unsafe {
        seek(f, at, code);
        let mut done = 0;
        require(
            WriteFile(
                f,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                &mut done,
                null_mut(),
            ) != 0
                && done as usize == bytes.len(),
            code,
        );
    }
}
unsafe fn check(f: Handle, length: usize, value: impl Fn(usize) -> u8, code: u32) {
    unsafe {
        size(f, length, code);
        seek(f, 0, code);
        let mut buf = [0; PAGE];
        for at in (0..length).step_by(PAGE) {
            let count = (length - at).min(PAGE);
            let mut done = 0;
            require(
                ReadFile(
                    f,
                    buf.as_mut_ptr().cast(),
                    count as u32,
                    &mut done,
                    null_mut(),
                ) != 0
                    && done as usize == count,
                code,
            );
            for i in 0..count {
                require(buf[i] == value(at + i), code);
            }
        }
    }
}
unsafe fn availability() -> (usize, u32) {
    let mut info = PerformanceInformation::default();
    require(
        unsafe { K32GetPerformanceInfo(&mut info, size_of::<PerformanceInformation>() as u32) }
            != 0,
        2,
    );
    (info.physical_available, info.process_count)
}
unsafe fn create(path: &[u16], pressure: bool) {
    unsafe {
        let data = VirtualAlloc(null_mut(), LENGTH, 0x3000, 4).cast::<u8>();
        require(!data.is_null(), 3);
        for at in 0..LENGTH {
            data.add(at).write(original(at));
        }
        let f = open(path, 1);
        write(f, 0, core::slice::from_raw_parts(data, LENGTH), 4);
        require(FlushFileBuffers(f) != 0 && CloseHandle(f) != 0, 5);
        Sleep(if pressure { 2000 } else { 100 });
        let f = open(path, 3);
        let before = if pressure { availability() } else { (0, 0) };
        write(f, PATCH_AT, PATCH, 6);
        if pressure {
            let after = availability();
            require(after.1 == before.1, 7);
            // Updating 13 cold bytes must not populate all 65 old pages.
            require(after.0 + 4 >= before.0, 8);
        }
        size(f, LENGTH, 9);
        write(f, BLOCK_AT, &[0xd5; PAGE], 10);
        let before_gap = if pressure { availability() } else { (0, 0) };
        write(f, TAIL_AT, TAIL, 11);
        if pressure {
            let after = availability();
            require(after.1 == before_gap.1 && after.0 + 4 >= before_gap.0, 17);
        }
        size(f, FINAL, 12);

        // Admission of a bad caller buffer must not publish a candidate.
        seek(f, 997, 13);
        let mut done = 0;
        require(WriteFile(f, null(), 1, &mut done, null_mut()) == 0, 13);
        check(f, FINAL, expected, 14);
        require(FlushFileBuffers(f) != 0 && CloseHandle(f) != 0, 15);
        require(VirtualFree(data.cast(), 0, 0x8000) != 0, 16);
    }
}
unsafe fn verify(path: &[u16]) {
    unsafe {
        let f = open(path, 3);
        check(f, FINAL, expected, 20);
        // NTFS crosses nonresident -> resident -> nonresident. The other
        // volumes likewise must preserve the short prefix and zero the gap.
        seek(f, 17, 21);
        require(SetEndOfFile(f) != 0 && FlushFileBuffers(f) != 0, 21);
        check(f, 17, original, 22);
        write(f, 3, b"SMALL", 23);
        require(CloseHandle(f) != 0, 24);
        let f = open(path, 3);
        check(
            f,
            17,
            |at| {
                if (3..8).contains(&at) {
                    b"SMALL"[at - 3]
                } else {
                    original(at)
                }
            },
            25,
        );
        write(f, 2 * PAGE + 7, b"x", 26);
        require(FlushFileBuffers(f) != 0 && CloseHandle(f) != 0, 27);
        let f = open(path, 3);
        check(
            f,
            2 * PAGE + 8,
            |at| {
                if at == 2 * PAGE + 7 {
                    b'x'
                } else if at >= 17 {
                    0
                } else if (3..8).contains(&at) {
                    b"SMALL"[at - 3]
                } else {
                    original(at)
                }
            },
            28,
        );
        require(CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0, 29);
    }
}
/// The scratch block transport refuses one read of the old committed
/// extent. A candidate may have been written, but the old file must remain
/// readable and retryable with unchanged length, position and cache state.
unsafe fn fault(path: &[u16]) {
    unsafe {
        let data: [u8; 3 * PAGE + 17] = core::array::from_fn(original);
        let f = open(path, 1);
        write(f, 0, &data, 40);
        require(FlushFileBuffers(f) != 0 && CloseHandle(f) != 0, 41);
        Sleep(2000);
        let f = open(path, 3);
        let at = 2 * PAGE + 7;
        seek(f, at, 42);
        let mut done = 0;
        require(
            WriteFile(f, b"retry".as_ptr().cast(), 5, &mut done, null_mut()) == 0
                && GetLastError() == 1117,
            42,
        );
        let mut position = 0;
        require(
            SetFilePointerEx(f, 0, &mut position, 1) != 0 && position == at as i64,
            43,
        );
        check(f, data.len(), original, 43);
        write(f, at, b"retry", 44);
        check(
            f,
            data.len(),
            |i| {
                if (at..at + 5).contains(&i) {
                    b"retry"[i - at]
                } else {
                    original(i)
                }
            },
            45,
        );
        require(
            FlushFileBuffers(f) != 0 && CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0,
            46,
        );
    }
}
/// A stream can fail after writing a dirty shared page into the
/// candidate. Its published baseline and the actual live alias must
/// remain independently owned until a successful retry.
unsafe fn fault_map(path: &[u16]) {
    unsafe {
        let data: [u8; 3 * PAGE + 17] = core::array::from_fn(original);
        let f = open(path, 1);
        write(f, 0, &data, 50);
        require(FlushFileBuffers(f) != 0 && CloseHandle(f) != 0, 51);
        Sleep(2000);
        let f = open(path, 3);
        let section = CreateFileMappingW(f, null(), 4, 0, 0, null());
        require(!section.is_null(), 52);
        let view = MapViewOfFile(section, 2, 0, 0, 0).cast::<u8>();
        require(!view.is_null(), 53);
        require(view.add(37).read_volatile() == original(37), 54);
        view.add(37).write_volatile(0xe7);
        require(
            FlushViewOfFile(view.cast(), PAGE) == 0 && GetLastError() == 1117,
            55,
        );
        require(view.add(37).read_volatile() == 0xe7, 56);
        let mut out = 0u8;
        let mut done = 0;
        seek(f, 37, 57);
        require(
            ReadFile(f, (&mut out as *mut u8).cast(), 1, &mut done, null_mut()) != 0
                && done == 1
                && out == 0xe7,
            57,
        );
        require(
            FlushViewOfFile(view.cast(), PAGE) != 0 && FlushFileBuffers(f) != 0,
            58,
        );
        require(
            UnmapViewOfFile(view.cast()) != 0 && CloseHandle(section) != 0 && CloseHandle(f) != 0,
            59,
        );
        let f = open(path, 3);
        check(
            f,
            data.len(),
            |i| if i == 37 { 0xe7 } else { original(i) },
            60,
        );
        require(CloseHandle(f) != 0 && DeleteFileW(path.as_ptr()) != 0, 61);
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
        } else if mode.iter().copied().eq("fault".encode_utf16()) {
            fault(&path);
        } else if mode.iter().copied().eq("fault-map".encode_utf16()) {
            fault_map(&path);
        } else {
            create(&path, mode.iter().copied().eq("pressure".encode_utf16()));
        }
        ExitProcess(0);
    }
}
