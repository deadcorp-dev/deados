//! Authored legacy CRT data/constructor probe, using only imported contracts.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr};
type Void = unsafe extern "C" fn();
type Int = unsafe extern "C" fn() -> i32;
#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    static mut _fmode: i32;
    static mut _commode: i32;
    static mut _wcmdln: *mut u16;
    fn _initterm(begin: *const Option<Void>, end: *const Option<Void>);
    fn _initterm_e(begin: *const Option<Int>, end: *const Option<Int>) -> i32;
    fn memset(destination: *mut c_void, byte: i32, count: usize) -> *mut c_void;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineW() -> *mut u16;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> *const c_void;
    fn GetEnvironmentVariableW(name: *const u16, output: *mut u16, capacity: u32) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn WriteFile(
        file: *mut c_void,
        data: *const c_void,
        bytes: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn FlushFileBuffers(file: *mut c_void) -> i32;
    fn CloseHandle(file: *mut c_void) -> i32;
}
static mut SEQUENCE: u32 = 0;
unsafe fn record(n: u32) {
    unsafe {
        SEQUENCE = SEQUENCE * 10 + n;
    }
}
unsafe extern "C" fn first() {
    unsafe {
        record(1);
    }
}
unsafe extern "C" fn second() {
    unsafe {
        record(2);
    }
}
unsafe extern "C" fn third() -> i32 {
    unsafe {
        record(3);
    }
    0
}
unsafe extern "C" fn failure() -> i32 {
    unsafe {
        record(4);
    }
    42
}
unsafe extern "C" fn skipped() -> i32 {
    unsafe {
        record(5);
    }
    0
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe {
            ExitProcess(code);
        }
    }
}
#[inline(never)]
unsafe fn trace(values: &[u64; 4]) -> bool {
    let key: [u16; 17] = [
        68, 69, 65, 68, 79, 83, 95, 67, 82, 84, 95, 84, 82, 65, 67, 69, 0,
    ];
    let mut path = [0u16; 260];
    unsafe {
        let length = GetEnvironmentVariableW(key.as_ptr(), path.as_mut_ptr(), path.len() as u32);
        if length == 0 || length >= path.len() as u32 {
            return false;
        }
        let file = CreateFileW(
            path.as_ptr(),
            0x40000000,
            7,
            ptr::null(),
            2,
            0x80,
            ptr::null_mut(),
        );
        if file as usize == usize::MAX {
            return false;
        }
        let mut written = 0;
        let ok = WriteFile(
            file,
            values.as_ptr().cast(),
            32,
            &mut written,
            ptr::null_mut(),
        ) != 0
            && written == 32
            && FlushFileBuffers(file) != 0;
        CloseHandle(file) != 0 && ok
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let defaults = [_fmode as u64, _commode as u64];
        require(!_wcmdln.is_null(), 1530);
        let command = GetCommandLineW();
        let mut length = 0;
        loop {
            require(
                length <= 32766 && *_wcmdln.add(length) == *command.add(length),
                1531,
            );
            if *_wcmdln.add(length) == 0 {
                break;
            }
            length += 1;
        }
        let module_name: [u16; 11] = [109, 115, 118, 99, 114, 116, 46, 100, 108, 108, 0];
        let module = GetModuleHandleW(module_name.as_ptr());
        require(module != 0, 1532);
        require(
            GetProcAddress(module, c"_fmode".as_ptr().cast()) == (&raw mut _fmode).cast(),
            1533,
        );
        require(
            GetProcAddress(module, c"_commode".as_ptr().cast()) == (&raw mut _commode).cast(),
            1534,
        );
        require(
            GetProcAddress(module, c"_wcmdln".as_ptr().cast()) == (&raw mut _wcmdln).cast(),
            1535,
        );
        _fmode = 0x8000;
        _commode = 1;
        require(
            GetProcAddress(module, c"_fmode".as_ptr().cast())
                .cast::<i32>()
                .read()
                == 0x8000
                && GetProcAddress(module, c"_commode".as_ptr().cast())
                    .cast::<i32>()
                    .read()
                    == 1,
            1536,
        );
        _fmode = defaults[0] as i32;
        _commode = defaults[1] as i32;
        let table: [Option<Void>; 4] = [Some(first), None, Some(second), Some(first)];
        _initterm(table.as_ptr(), table.as_ptr().add(3));
        _initterm(table.as_ptr(), table.as_ptr());
        require(SEQUENCE == 12, 1537);
        let table_e: [Option<Int>; 4] = [Some(third), None, Some(failure), Some(skipped)];
        require(
            _initterm_e(table_e.as_ptr(), table_e.as_ptr().add(4)) == 42
                && SEQUENCE == 1234
                && _initterm_e(table_e.as_ptr(), table_e.as_ptr()) == 0,
            1538,
        );
        let mut bytes = [0xa5u8; 16];
        let destination = bytes.as_mut_ptr().add(3).cast();
        require(memset(destination, 0x1ab, 9) == destination, 1539);
        for (i, byte) in bytes.iter().enumerate() {
            require(
                *byte == if (3..12).contains(&i) { 0xab } else { 0xa5 },
                1540,
            );
        }
        require(
            trace(&[defaults[0], defaults[1], length as u64, SEQUENCE as u64]),
            1541,
        );
        ExitProcess(0);
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1542) }
}
