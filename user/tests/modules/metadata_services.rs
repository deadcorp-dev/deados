//! File search, handle metadata and free space on a disposable working directory.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}
#[cfg(target_arch = "x86")]
core::arch::global_asm!(include_str!("../../win32/src/stack32.S"));
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let line = GetCommandLineW();
        let count = lstrlenW(line);
        if count >= 2 && *line.add(count as usize - 1) == u16::from(b'+') {
            let mut profile = [0; 260];
            let length = GetEnvironmentVariableW(
                wide(b"LOCALAPPDATA\0").as_ptr(),
                profile.as_mut_ptr(),
                260 as u32,
            ) as usize;
            require(
                (3..260).contains(&length) && SetCurrentDirectoryW(profile.as_ptr()) != 0,
                20,
            );
        }
        let mut sectors = 0;
        let mut bytes = 0;
        let mut clusters = 0;
        let mut total = 0;
        require(
            GetDiskFreeSpaceW(null(), &mut sectors, &mut bytes, &mut clusters, &mut total) != 0
                && bytes > 0
                && sectors > 0
                && clusters <= total
                && total > 0,
            1,
        );
        let mut available = 0;
        let mut capacity = 0;
        let mut free = 0;
        require(
            GetDiskFreeSpaceExW(null(), &mut available, &mut capacity, &mut free) != 0
                && capacity > 0
                && available <= free
                && free <= capacity,
            2,
        );
        let name = wide(b"meta-probe.tmp\0");
        let file = CreateFileW(name.as_ptr(), 0xc0000000, 7, null(), 1, 0x80, null_mut());
        if file == usize::MAX as Handle {
            ExitProcess(1000 + GetLastError())
        }
        require(GetFileType(file) == 1, 4);
        let eof = 71i64;
        require(
            SetFileInformationByHandle(file, 6, (&raw const eof).cast(), 8) != 0,
            5,
        );
        let when = FileTime {
            low: 0,
            high: 0x01db0000,
        };
        require(SetFileTime(file, null(), null(), &when) != 0, 6);
        let mut basic = [0u64; 5];
        require(
            GetFileInformationByHandleEx(file, 0, basic.as_mut_ptr().cast(), 40) != 0
                && basic[2] == 0x01db000000000000,
            7,
        );
        let mut standard = [0u64; 3];
        require(
            GetFileInformationByHandleEx(file, 1, standard.as_mut_ptr().cast(), 24) != 0
                && standard[1] == 71,
            8,
        );
        let mut details = ByHandleFileInformation::default();
        require(
            GetFileInformationByHandle(file, &mut details) != 0
                && details.size_low == 71
                && details.size_high == 0
                && details.links != 0
                && details.written.high == when.high,
            9,
        );
        let mut id = [0u64; 3];
        require(
            GetFileInformationByHandleEx(file, 18, id.as_mut_ptr().cast(), 24) != 0 && id[1] != 0,
            10,
        );
        require(
            GetFileInformationByHandleEx(file, 1, standard.as_mut_ptr().cast(), 3) == 0,
            11,
        );
        require(CloseHandle(file) != 0, 12);
        let mut fd: FindData = core::mem::zeroed();
        let find = FindFirstFileExW(name.as_ptr(), 1, (&raw mut fd).cast(), 0, null(), 2);
        require(
            find != usize::MAX as Handle && fd.size_low == 71 && fd.alternate_name[0] == 0,
            13,
        );
        require(FindClose(find) != 0 && DeleteFileW(name.as_ptr()) != 0, 14);
        require(
            GetFileType(usize::MAX as Handle) == 0 && GetLastError() == 6,
            15,
        );
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
