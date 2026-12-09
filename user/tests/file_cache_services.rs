//! Observe ordinary cached I/O against independently mapped local-file views.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{command, *};

const INVALID: Handle = usize::MAX as Handle;
const INITIAL: usize = 8193;
const GROWN: usize = 65541;
const FINAL: usize = 69637;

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
unsafe fn write(file: Handle, offset: usize, data: &[u8], code: u32) {
    unsafe {
        let mut count = 0;
        require(
            SetFilePointerEx(file, offset as i64, null_mut(), 0) != 0,
            code,
        );
        require(
            WriteFile(
                file,
                data.as_ptr().cast(),
                data.len() as u32,
                &mut count,
                null_mut(),
            ) != 0
                && count == data.len() as u32,
            code,
        );
    }
}
unsafe fn read(file: Handle, offset: usize, data: &mut [u8], code: u32) {
    unsafe {
        let mut count = 0;
        require(
            SetFilePointerEx(file, offset as i64, null_mut(), 0) != 0,
            code,
        );
        require(
            ReadFile(
                file,
                data.as_mut_ptr().cast(),
                data.len() as u32,
                &mut count,
                null_mut(),
            ) != 0
                && count == data.len() as u32,
            code,
        );
    }
}
unsafe fn size(file: Handle, expected: usize, code: u32) {
    let mut size = 0;
    require(
        unsafe { GetFileSizeEx(file, &mut size) } != 0 && size == expected as i64,
        code,
    );
}
fn expected(i: usize) -> u8 {
    match i {
        0 => 0x91,
        17 => 0x72,
        100 => 0x44,
        4094 => 11,
        4095 => 12,
        4096 => 13,
        4097 => 14,
        5000 => 0x83,
        6000 => 0x65,
        8192 => 0x45,
        65537 => 0x51,
        65538 => 0x52,
        65539 => 0x53,
        65540 => 0x54,
        FINAL_MINUS_ONE => 0x67,
        _ if i < INITIAL => (i % 251) as u8,
        _ => 0,
    }
}
const FINAL_MINUS_ONE: usize = FINAL - 1;

unsafe fn child(path: &[u16]) {
    unsafe {
        let file = open(path, 0xc0000000, 3);
        let mut value = [0];
        read(file, 0, &mut value, 51);
        require(value[0] == 0x91, 52);
        read(file, 5000, &mut value, 53);
        require(value[0] == 0x83, 54);
        write(file, 100, &[0x44], 55);
        require(CloseHandle(file) != 0, 56);
    }
}

unsafe fn cross_process(path: &[u16]) {
    unsafe {
        let mut executable = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), executable.as_mut_ptr(), 512) != 0,
            57,
        );
        let mut line: alloc::vec::Vec<u16> = "file-cache-services.exe \"".encode_utf16().collect();
        line.extend_from_slice(&path[..path.len() - 1]);
        line.extend("\" child".encode_utf16());
        line.push(0);
        let mut process = ProcessInformation::new();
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
                &mut process,
            ) != 0,
            58,
        );
        require(CloseHandle(process.thread) != 0, 59);
        require(WaitForSingleObject(process.process, 10000) == 0, 60);
        let mut exit = 0;
        require(
            GetExitCodeProcess(process.process, &mut exit) != 0 && exit == 0,
            61,
        );
        require(CloseHandle(process.process) != 0, 62);
    }
}

unsafe fn create(path: &[u16]) {
    unsafe {
        let file = open(path, 0xc0000000, 1);
        let initial: [u8; INITIAL] = core::array::from_fn(|i| (i % 251) as u8);
        write(file, 0, &initial, 2);
        let reader = open(path, 0x80000000, 3);
        let ro = CreateFileMappingW(reader, null(), 2, 0, 0, null());
        require(!ro.is_null(), 3);
        let b = MapViewOfFile(ro, 4, 0, 0, 0).cast::<u8>();
        require(!b.is_null(), 4);
        // An ordinary writer updates even a file with only read-only sections.
        write(file, 17, &[0x72], 5);
        require(b.add(17).read_volatile() == 0x72, 6);
        let rw = CreateFileMappingW(file, null(), 4, 0, 0, null());
        require(!rw.is_null(), 7);
        let a = MapViewOfFile(rw, 2, 0, 0, 0).cast::<u8>();
        require(!a.is_null(), 8);
        a.write_volatile(0x91);
        a.add(5000).write_volatile(0x83);
        a.add(8192).write_volatile(0x45);
        let mut value = [0];
        // No FlushViewOfFile has happened here.
        read(reader, 0, &mut value, 9);
        require(value[0] == 0x91, 10);
        read(reader, 5000, &mut value, 11);
        require(value[0] == 0x83, 12);
        cross_process(path);
        require(
            a.add(100).read_volatile() == 0x44 && b.add(100).read_volatile() == 0x44,
            63,
        );
        a.add(6000).write_volatile(0x65);
        // Buffered write crosses pages and preserves independently dirty bytes.
        write(file, 4094, &[11, 12, 13, 14], 13);
        for i in 0..4 {
            require(
                a.add(4094 + i).read_volatile() == 11 + i as u8
                    && b.add(4094 + i).read_volatile() == 11 + i as u8,
                14,
            );
        }
        require(
            a.read_volatile() == 0x91
                && b.add(5000).read_volatile() == 0x83
                && a.add(8192).read_volatile() == 0x45,
            15,
        );
        // File growth keeps old sections' mappings usable, including a partial page.
        write(file, GROWN - 4, &[0x51, 0x52, 0x53, 0x54], 16);
        size(file, GROWN, 17);
        let grown = CreateFileMappingW(reader, null(), 2, 0, 0, null());
        require(!grown.is_null(), 18);
        let c = MapViewOfFile(grown, 4, 0, 0, 0).cast::<u8>();
        require(!c.is_null(), 19);
        require(
            c.add(GROWN - 1).read_volatile() == 0x54
                && c.add(40000).read_volatile() == 0
                && c.add(5000).read_volatile() == 0x83
                && b.add(17).read_volatile() == 0x72,
            20,
        );
        // Enlarging another writable section extends the file without replacing
        // the old aliases or changing the fixed maximum size of each section.
        let large = CreateFileMappingW(file, null(), 4, 0, FINAL as u32, null());
        require(!large.is_null(), 21);
        size(file, FINAL, 22);
        let d = MapViewOfFile(large, 2, 0, 65536, 0).cast::<u8>();
        require(!d.is_null(), 23);
        require(
            d.add(4).read_volatile() == 0x54 && d.add(FINAL - 65536 - 1).read_volatile() == 0,
            24,
        );
        d.add(FINAL - 65536 - 1).write_volatile(0x67);
        read(reader, FINAL - 1, &mut value, 25);
        require(value[0] == 0x67, 26);
        require(SetFilePointerEx(file, 4, null_mut(), 0) != 0, 27);
        require(SetEndOfFile(file) == 0 && GetLastError() == 1224, 28);
        size(file, FINAL, 29);
        require(FlushFileBuffers(file) != 0, 30);
        require(
            CloseHandle(file) != 0
                && CloseHandle(reader) != 0
                && CloseHandle(ro) != 0
                && CloseHandle(rw) != 0
                && CloseHandle(grown) != 0
                && CloseHandle(large) != 0,
            31,
        );
        require(
            UnmapViewOfFile(a.cast()) != 0
                && UnmapViewOfFile(b.cast()) != 0
                && UnmapViewOfFile(c.cast()) != 0
                && UnmapViewOfFile(d.cast()) != 0,
            32,
        );
    }
}

unsafe fn verify(path: &[u16]) {
    unsafe {
        let file = open(path, 0xc0000000, 3);
        size(file, FINAL, 40);
        let mut block = [0u8; 4096];
        for at in (0..FINAL).step_by(block.len()) {
            let count = (FINAL - at).min(block.len());
            read(file, at, &mut block[..count], 41);
            for (i, b) in block[..count].iter().enumerate() {
                require(*b == expected(at + i), 42);
            }
        }
        require(
            SetFilePointerEx(file, 2, null_mut(), 0) != 0 && SetEndOfFile(file) != 0,
            43,
        );
        size(file, 2, 44);
        require(
            CloseHandle(file) != 0 && DeleteFileW(path.as_ptr()) != 0,
            45,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (arg, rest) = command::argument(tail);
    require(!arg.is_empty(), 50);
    let (mode, _) = command::argument(&tail[rest..]);
    let path = command::terminated(&arg);
    unsafe {
        if mode == "verify".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            verify(&path);
        } else if mode == "child".encode_utf16().collect::<alloc::vec::Vec<_>>() {
            child(&path);
        } else {
            create(&path);
        }
        ExitProcess(0);
    }
}
