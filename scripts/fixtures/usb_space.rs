//! Guest-only x64 probe for verify_usb_write.py --space.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use deados_bindings::*;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryVolumeInformationFile(
        handle: Handle,
        io: *mut IoStatusBlock,
        data: *mut u64,
        size: u32,
        class: u32,
    ) -> i32;
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn space(file: Handle) -> u32 {
    let root = b"D:\\\0".map(u16::from);
    let mut sectors = 0;
    let mut bytes = 0;
    let mut total = 0;
    let mut free = 0;
    unsafe {
        check(
            GetDiskFreeSpaceW(
                root.as_ptr(),
                &mut sectors,
                &mut bytes,
                &mut free,
                &mut total,
            ) != 0,
            1,
        );
        check(
            sectors == 2 && bytes == 512 && free < total && total < 131072,
            2,
        );
        let (mut available, mut capacity, mut unused) = (0, 0, 0);
        check(
            GetDiskFreeSpaceExW(root.as_ptr(), &mut available, &mut capacity, &mut unused) != 0,
            3,
        );
        check(
            capacity == u64::from(total) * 1024
                && unused == u64::from(free) * 1024
                && available == unused,
            4,
        );
        for (class, size) in [(3, 24), (7, 32)] {
            let mut io = IoStatusBlock::default();
            let mut output = [0u64; 4];
            let status =
                NtQueryVolumeInformationFile(file, &mut io, output.as_mut_ptr(), size, class);
            check(
                status == 0 && io.status == 0 && io.information == size as usize,
                10 + class,
            );
            check(
                output[0] == u64::from(total) && output[1] == u64::from(free),
                20 + class,
            );
            if class == 7 {
                check(output[2] == u64::from(free), 30);
            }
            check(
                output[size as usize / 8 - 1] == (512u64 << 32) | 2,
                30 + class,
            );
        }
    }
    free
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let path = b"D:\\NOTE.TXT\0".map(u16::from);
    let dir = b"D:\\Temporary\0".map(u16::from);
    let absent = b"Z:\\\0".map(u16::from);
    unsafe {
        let file = CreateFileW(path.as_ptr(), 0x80000000, 7, null(), 3, 0, null_mut());
        check(file as isize != -1, 40);
        let before = space(file);
        check(CreateDirectoryW(dir.as_ptr(), null()) != 0, 41);
        check(space(file) + 1 == before, 42);
        check(
            RemoveDirectoryW(dir.as_ptr()) != 0 && space(file) == before,
            43,
        );
        check(SetFileAttributesW(path.as_ptr(), 3) != 0, 44);
        check(
            GetFileAttributesW(path.as_ptr()) == 3 && space(file) == before,
            45,
        );
        let writer = CreateFileW(path.as_ptr(), 0x40000000, 7, null(), 3, 0, null_mut());
        check(writer as isize == -1 && GetLastError() == 5, 46);
        check(SetFileAttributesW(path.as_ptr(), 32) != 0, 47);
        check(CloseHandle(file) != 0, 48);
        let mut sentinel = u64::MAX;
        check(
            GetDiskFreeSpaceExW(absent.as_ptr(), null_mut(), &mut sentinel, null_mut()) == 0
                && GetLastError() == 3
                && sentinel == u64::MAX,
            49,
        );
        ExitProcess(0)
    }
}
