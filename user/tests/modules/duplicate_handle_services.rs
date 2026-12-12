//! Verify handle rights, shared object state and lifetime on Windows and DeadOS.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

const CLOSE_SOURCE: u32 = 1;
const SAME_ACCESS: u32 = 2;
const SYNCHRONIZE: u32 = 0x0010_0000;
const PROCESS_DUP_HANDLE: u32 = 0x40;
const SENTINEL: usize = 0x3451_9872;

#[repr(C)]
struct HandleOutput {
    handle: Handle,
    guard: usize,
}

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

fn own_duplicate(source: Handle, access: u32, inherit: i32, opts: u32) -> Handle {
    unsafe {
        let process = GetCurrentProcess();
        let mut output = HandleOutput {
            handle: null_mut(),
            guard: SENTINEL,
        };
        require(
            DuplicateHandle(
                process,
                source,
                process,
                &mut output.handle,
                access,
                inherit,
                opts,
            ) != 0
                && !output.handle.is_null()
                && output.guard == SENTINEL,
            10,
        );
        output.handle
    }
}

fn event() -> Handle {
    let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
    require(!handle.is_null(), 11);
    handle
}

unsafe fn local() {
    unsafe {
        let source = event();
        require(
            SetHandleInformation(source, 3, 3) != 0 && CloseHandle(source) == 0,
            12,
        );
        let wait_only = own_duplicate(source, SYNCHRONIZE, 1, 0);
        let same = own_duplicate(source, 0, 0, SAME_ACCESS);
        require(
            source != wait_only && source != same && wait_only != same,
            13,
        );
        let mut flags = 0xdead;
        require(
            GetHandleInformation(wait_only, &mut flags) != 0 && flags == 1,
            14,
        );
        require(
            GetHandleInformation(same, &mut flags) != 0 && flags == 0,
            15,
        );
        require(
            SetEvent(wait_only) == 0
                && GetLastError() == 5
                && WaitForSingleObject(wait_only, 0) == 258,
            16,
        );
        require(
            SetEvent(same) != 0 && WaitForSingleObject(wait_only, 0) == 0,
            17,
        );
        require(
            SetHandleInformation(source, 2, 0) != 0 && CloseHandle(source) != 0,
            18,
        );
        require(
            ResetEvent(same) != 0 && WaitForSingleObject(wait_only, 0) == 258,
            19,
        );
        require(CloseHandle(same) != 0 && CloseHandle(wait_only) != 0, 20);

        let proc = own_duplicate(GetCurrentProcess(), 0, 0, SAME_ACCESS);
        let thread = own_duplicate(GetCurrentThread(), 0, 0, SAME_ACCESS);
        let mut code = u32::MAX;
        require(GetExitCodeProcess(proc, &mut code) != 0 && code == 259, 21);
        require(GetExitCodeThread(thread, &mut code) != 0 && code == 259, 22);
        require(CloseHandle(proc) != 0 && CloseHandle(thread) != 0, 23);

        let source = event();
        let moved = own_duplicate(source, 0, 0, SAME_ACCESS | CLOSE_SOURCE);
        if moved != source {
            require(WaitForSingleObject(source, 0) == u32::MAX, 24);
        }
        require(SetEvent(moved) != 0 && CloseHandle(moved) != 0, 25);

        let source = event();
        let own = GetCurrentProcess();
        let mut output = moved;
        require(
            DuplicateHandle(
                own,
                source,
                core::ptr::without_provenance_mut(0x1234),
                &mut output,
                0,
                0,
                CLOSE_SOURCE,
            ) == 0
                && GetLastError() == 6
                && output.is_null()
                && WaitForSingleObject(source, 0) == u32::MAX,
            26,
        );
        let source = event();
        require(
            DuplicateHandle(own, source, null_mut(), null_mut(), 0, 0, CLOSE_SOURCE) != 0
                && WaitForSingleObject(source, 0) == u32::MAX,
            27,
        );
        let restricted = OpenProcess(0x1000, 0, GetCurrentProcessId());
        require(!restricted.is_null(), 28);
        let source = event();
        require(
            DuplicateHandle(restricted, source, own, &mut output, 0, 0, SAME_ACCESS) == 0
                && GetLastError() == 5
                && output.is_null()
                && WaitForSingleObject(source, 0) == 258,
            29,
        );
        require(CloseHandle(source) != 0 && CloseHandle(restricted) != 0, 30);
    }
}

const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut buffer = [0; N];
    let mut index = 0;
    while index < text.len() {
        buffer[index] = text.as_bytes()[index] as u16;
        index += 1;
    }
    buffer
}

unsafe fn file() {
    unsafe {
        let path = wide::<40>("C:\\Windows\\System32\\kernel32.dll");
        let source = CreateFileW(path.as_ptr(), 0x80000000, 7, null(), 3, 0, null_mut());
        require(source.addr() != usize::MAX, 31);
        let mut byte = 0u8;
        let mut count = 0;
        require(
            ReadFile(source, (&raw mut byte).cast(), 1, &mut count, null_mut()) != 0
                && count == 1
                && byte == b'M',
            32,
        );
        let copy = own_duplicate(source, 0, 0, SAME_ACCESS);
        require(CloseHandle(source) != 0, 33);
        require(
            ReadFile(copy, (&raw mut byte).cast(), 1, &mut count, null_mut()) != 0
                && count == 1
                && byte == b'Z',
            34,
        );
        require(CloseHandle(copy) != 0, 35);
    }
}

fn put_number(value: u32, out: &mut [u16]) {
    for (index, unit) in out.iter_mut().enumerate() {
        *unit = u16::from(b"0123456789abcdef"[((value >> (28 - index * 4)) & 15) as usize]);
    }
}

unsafe fn number(text: *const u16) -> u32 {
    let mut value = 0;
    for offset in 0..8 {
        let unit = unsafe { text.add(offset).read() };
        let digit = match unit {
            48..=57 => unit - 48,
            97..=102 => unit - 87,
            _ => unsafe { ExitProcess(36) },
        };
        value = (value << 4) | u32::from(digit);
    }
    value
}

unsafe fn child_arguments() -> Option<(u32, Handle)> {
    let mut at = unsafe { GetCommandLineW() };
    loop {
        match unsafe { at.read() } {
            0 => return None,
            32 if unsafe { at.add(1).read() } == u16::from(b'+') => unsafe {
                return Some((
                    number(at.add(2)),
                    core::ptr::without_provenance_mut(number(at.add(10)) as usize),
                ));
            },
            _ => at = unsafe { at.add(1) },
        }
    }
}

unsafe fn child(pid: u32, source: Handle) -> ! {
    unsafe {
        let parent = OpenProcess(PROCESS_DUP_HANDLE, 0, pid);
        let own = GetCurrentProcess();
        let mut local = null_mut();
        let mut back = null_mut();
        require(!parent.is_null(), 37);
        require(
            DuplicateHandle(parent, source, own, &mut local, 0, 0, SAME_ACCESS) != 0,
            38,
        );
        require(SetEvent(local) != 0, 39);
        require(
            DuplicateHandle(
                own,
                local,
                parent,
                &mut back,
                0,
                0,
                SAME_ACCESS | CLOSE_SOURCE,
            ) != 0,
            40,
        );
        require(
            WaitForSingleObject(local, 0) == u32::MAX && CloseHandle(parent) != 0,
            41,
        );
        // The returned number is owned by the parent table. Pass it through
        // the child status, which has enough room for both tested systems.
        ExitProcess(back.addr() as u32);
    }
}

unsafe fn cross_process() {
    unsafe {
        let source = event();
        let mut path = [0u16; 260];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 260) != 0,
            43,
        );
        let mut line = wide::<24>("dup +");
        put_number(GetCurrentProcessId(), &mut line[5..13]);
        put_number(source.addr() as u32, &mut line[13..21]);
        let mut process = ProcessInformation::new();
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
                &mut process,
            ) != 0,
            44,
        );
        require(WaitForSingleObject(source, 10000) == 0, 45);
        let mut code = u32::MAX;
        require(
            WaitForSingleObject(process.process, 10000) == 0
                && GetExitCodeProcess(process.process, &mut code) != 0,
            46,
        );
        let other: Handle = core::ptr::without_provenance_mut(code as usize);
        require(other != source && WaitForSingleObject(other, 0) == 0, 47);
        require(
            CloseHandle(source) != 0 && ResetEvent(other) != 0 && CloseHandle(other) != 0,
            48,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            49,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        if let Some((pid, source)) = child_arguments() {
            child(pid, source);
        }
        local();
        file();
        cross_process();
        ExitProcess(0);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, byte: i32, length: usize) -> *mut c_void {
    for at in 0..length {
        unsafe { dst.cast::<u8>().add(at).write_volatile(byte as u8) };
    }
    dst
}
