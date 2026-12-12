//! Verify the same global atom lifetime and case rules on Windows and DeadOS.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn GlobalAddAtomW(name: *const u16) -> u16;
    fn GlobalFindAtomW(name: *const u16) -> u16;
    fn GlobalDeleteAtom(atom: u16) -> u16;
}

const NAME: [u16; 33] = wide("DeadOS-atom-07a1a1b50c73-4cbe");
const OTHER_CASE: [u16; 33] = wide("deados-ATOM-07A1A1B50C73-4CBE");
static DECIMAL: [u16; 5] = wide("#123");
static INVALID_DECIMAL: [u16; 3] = wide("#0");
static EMPTY: [u16; 1] = wide("");
static INHERITED: [u16; 23] = wide("DEADOS_ATOM_PROBE_CWD");

#[repr(C)]
struct Started {
    info: ProcessInformation,
    guard: u64,
}

const GUARD: u64 = 0xa127_e4d8_87a3_c602;

const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut buffer = [0; N];
    let mut at = 0;
    while at < text.len() {
        buffer[at] = text.as_bytes()[at] as u16;
        at += 1;
    }
    buffer
}

fn require(good: bool, failure: u32) {
    if !good {
        unsafe { ExitProcess(failure) }
    }
}

unsafe fn child() -> bool {
    let mut at = unsafe { GetCommandLineW() };
    loop {
        match unsafe { at.read() } {
            0 => return false,
            32 if unsafe { at.add(1).read() } == b'+' as u16 => return true,
            _ => at = unsafe { at.add(1) },
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        require(GetSystemMetrics(0) > 0, 19);
        if child() {
            let mut inherited = [0u16; 260];
            let mut directory = [0u16; 260];
            let len = GetEnvironmentVariableW(INHERITED.as_ptr(), inherited.as_mut_ptr(), 260);
            require(
                (1..260).contains(&len)
                    && GetCurrentDirectoryW(260, directory.as_mut_ptr()) == len
                    && inherited
                        .iter()
                        .zip(directory.iter())
                        .take(len as usize)
                        .all(|(expected, actual)| expected == actual),
                31,
            );
            let existing = GlobalFindAtomW(OTHER_CASE.as_ptr());
            require(
                existing >= 0xc000 && GlobalAddAtomW(OTHER_CASE.as_ptr()) == existing,
                30,
            );
            ExitProcess(u32::from(existing));
        }
        SetLastError(0x410);
        require(
            GlobalAddAtomW(core::ptr::without_provenance(123)) == 123 && GetLastError() == 0x410,
            1,
        );
        SetLastError(0x410);
        let decimal = GlobalFindAtomW(DECIMAL.as_ptr());
        require(decimal == 123, 2);
        require(GetLastError() == 0x410, 18);
        require(GlobalDeleteAtom(123) == 0 && GetLastError() == 0x410, 3);
        require(
            GlobalAddAtomW(INVALID_DECIMAL.as_ptr()) == 0 && GetLastError() == 87,
            4,
        );
        require(
            GlobalAddAtomW(EMPTY.as_ptr()) == 0 && GetLastError() == 123,
            5,
        );
        require(
            GlobalFindAtomW(NAME.as_ptr()) == 0 && GetLastError() == 2,
            6,
        );

        let atom = GlobalAddAtomW(NAME.as_ptr());
        require(
            atom >= 0xc000 && GlobalAddAtomW(OTHER_CASE.as_ptr()) == atom,
            7,
        );
        require(GlobalFindAtomW(OTHER_CASE.as_ptr()) == atom, 8);
        let mut path = [0u16; 260];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 260) != 0,
            9,
        );
        let mut command = wide::<8>("atom +");
        let startup = StartupInfo::new();
        let mut directory = [0u16; 260];
        require(
            (1..260).contains(&GetCurrentDirectoryW(260, directory.as_mut_ptr()))
                && SetEnvironmentVariableW(INHERITED.as_ptr(), directory.as_ptr()) != 0,
            20,
        );
        let mut started = Started {
            info: ProcessInformation::new(),
            guard: GUARD,
        };
        require(
            CreateProcessW(
                path.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &startup,
                &mut started.info,
            ) != 0,
            10,
        );
        let process = started.info;
        require(
            started.guard == GUARD && process.process_id != 0 && process.thread_id != 0,
            21,
        );
        let mut status = 0;
        require(
            WaitForSingleObject(process.process, 5000) == 0
                && GetExitCodeProcess(process.process, &mut status) != 0
                && status == u32::from(atom),
            11,
        );
        require(
            CloseHandle(process.thread) != 0 && CloseHandle(process.process) != 0,
            12,
        );

        SetLastError(0);
        require(
            GlobalDeleteAtom(atom) == 0 && GlobalDeleteAtom(atom) == 0 && GetLastError() == 0,
            13,
        );
        require(GlobalFindAtomW(OTHER_CASE.as_ptr()) == atom, 14);
        require(
            GlobalDeleteAtom(atom) == 0
                && GlobalFindAtomW(NAME.as_ptr()) == 0
                && GetLastError() == 2,
            15,
        );
        require(GlobalDeleteAtom(atom) == 0 && GetLastError() == 6, 16);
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
