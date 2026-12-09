//! Same PE validates writable mapped files on native NT and DeadOS.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};

const INVALID: Handle = usize::MAX as Handle;
const LENGTH: usize = 65539;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

unsafe fn open(path: &[u16], access: u32, disposition: u32) -> Handle {
    let file = unsafe {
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
    require(file != INVALID && !file.is_null(), 1);
    file
}

fn expected(i: usize) -> u8 {
    match i {
        0 => 0x81,
        4095 => 0x92,
        4096 => 0x33,
        65536 => 0x61,
        65538 => 0x7f,
        _ if i < 32 => (i + 1) as u8,
        _ => 0,
    }
}

unsafe fn check_byte(file: Handle, offset: usize, value: u8, code: u32) {
    unsafe {
        let mut byte = 0;
        let mut got = 0;
        require(
            SetFilePointerEx(file, offset as i64, null_mut(), 0) != 0,
            code,
        );
        require(
            ReadFile(file, (&mut byte as *mut u8).cast(), 1, &mut got, null_mut()) != 0
                && got == 1
                && byte == value,
            code,
        );
    }
}

unsafe fn verify(path: &[u16]) {
    unsafe {
        let file = open(path, 0x80000000, 3);
        let mut length = 0;
        require(
            GetFileSizeEx(file, &mut length) != 0 && length == LENGTH as i64,
            30,
        );
        let mut block = [0u8; 4096];
        for offset in (0..LENGTH).step_by(block.len()) {
            let count = (LENGTH - offset).min(block.len());
            let mut got = 0;
            require(
                ReadFile(
                    file,
                    block.as_mut_ptr().cast(),
                    count as u32,
                    &mut got,
                    null_mut(),
                ) != 0
                    && got == count as u32,
                31,
            );
            for (i, b) in block[..count].iter().enumerate() {
                require(*b == expected(offset + i), 32);
            }
        }
        require(CloseHandle(file) != 0, 33);
        require(DeleteFileW(path.as_ptr()) != 0, 34);
    }
}

unsafe fn create(path: &[u16]) {
    unsafe {
        let file = open(path, 0xc0000000, 1);
        let prefix: [u8; 32] = core::array::from_fn(|i| (i + 1) as u8);
        let mut written = 0;
        require(
            WriteFile(file, prefix.as_ptr().cast(), 32, &mut written, null_mut()) != 0
                && written == 32,
            2,
        );
        // A writable mapping extends the short file before returning.
        let section = CreateFileMappingW(file, null(), 4, 0, LENGTH as u32, null());
        require(!section.is_null(), 3);
        let mut length = 0;
        require(
            GetFileSizeEx(file, &mut length) != 0 && length == LENGTH as i64,
            4,
        );
        // Independently created mapping objects share the same local-file backing.
        let reader = open(path, 0x80000000, 3);
        require(
            CreateFileMappingW(reader, null(), 4, 0, 0, null()).is_null(),
            5,
        );
        let read_section = CreateFileMappingW(reader, null(), 2, 0, 0, null());
        require(!read_section.is_null(), 6);
        let a = MapViewOfFile(section, 2, 0, 0, 0).cast::<u8>();
        let b = MapViewOfFile(read_section, 4, 0, 0, 0).cast::<u8>();
        let tail = MapViewOfFile(section, 2, 0, 65536, 3).cast::<u8>();
        require(!a.is_null() && !b.is_null() && !tail.is_null(), 7);
        require(a.read_volatile() == 1 && b.add(31).read_volatile() == 32, 8);
        require(
            b.add(4096).read_volatile() == 0 && tail.add(2).read_volatile() == 0,
            9,
        );
        a.write_volatile(0x81);
        a.add(4095).write_volatile(0x92);
        a.add(4096).write_volatile(0x33);
        tail.write_volatile(0x61);
        tail.add(2).write_volatile(0x7f);
        require(
            b.read_volatile() == 0x81
                && b.add(4095).read_volatile() == 0x92
                && b.add(4096).read_volatile() == 0x33
                && b.add(65538).read_volatile() == 0x7f,
            10,
        );
        // Flush a range covering the end of page 0 and start of page 1.
        require(FlushViewOfFile(b.add(4095).cast(), 2) != 0, 11);
        require(
            FlushViewOfFile(tail.cast(), 3) != 0 && FlushFileBuffers(file) != 0,
            12,
        );
        check_byte(reader, 0, 0x81, 16);
        check_byte(reader, 4095, 0x92, 17);
        check_byte(reader, 4096, 0x33, 18);
        check_byte(reader, 65538, 0x7f, 19);
        require(
            CloseHandle(reader) != 0
                && CloseHandle(file) != 0
                && CloseHandle(read_section) != 0
                && CloseHandle(section) != 0,
            13,
        );
        // A closed file and mapping handle do not invalidate a still-live view.
        require(
            a.read_volatile() == 0x81 && tail.add(2).read_volatile() == 0x7f,
            14,
        );
        // Change an already-flushed byte, and let unmap/exit write it back.
        a.add(4096).write_volatile(0x34);
        require(
            UnmapViewOfFile(b.cast()) != 0 && UnmapViewOfFile(tail.cast()) != 0,
            15,
        );
        let reopened = open(path, 0x80000000, 3);
        check_byte(reopened, 4096, 0x34, 20);
        require(CloseHandle(reopened) != 0, 21);
        // Leave the final view mapped for process teardown.
        a.add(4096).write_volatile(0x33);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    require(!arg.is_empty(), 40);
    let (mode, _) = command::argument(&tail[rest..]);
    let path = command::terminated(&arg);
    unsafe {
        if mode == "verify".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            verify(&path);
        } else {
            create(&path);
        }
        ExitProcess(0);
    }
}
