//! i686 comparison of the shared application data path.
#![no_std]
#![no_main]
use core::ptr::null_mut;
const _: () = assert!(size_of::<usize>() == 4);
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn ExitProcess(n: u32) -> !;
}

#[link(name = "shell32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(
        folder: *const u32,
        flags: u32,
        token: usize,
        out: *mut *mut u16,
    ) -> i32;
    fn SHGetFolderPathW(owner: usize, folder: i32, token: usize, flags: u32, out: *mut u16) -> i32;
}
#[link(name = "ole32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CoTaskMemFree(data: *mut u16);
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe { ExitProcess(probe()) }
}
unsafe fn probe() -> u32 {
    unsafe {
        let guid = [0x62ab5d82, 0x4dc3fdc1, 0x0d07dda9, 0x975d491d];
        let mut name = null_mut();
        let mut path = [0u16; 260];
        check(
            SHGetKnownFolderPath(guid.as_ptr(), 0x4000, 0, &mut name) == 0 && !name.is_null(),
            1,
        );
        check(SHGetFolderPathW(0, 0x4023, 0, 0, path.as_mut_ptr()) == 0, 2);
        check(path[..15] == (*b"C:\\ProgramData\0").map(u16::from), 3);
        check(core::slice::from_raw_parts(name, 15) == &path[..15], 4);
        CoTaskMemFree(name);
        0
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut core::ffi::c_void, v: i32, n: usize) -> *mut core::ffi::c_void {
    for i in 0..n {
        unsafe { p.cast::<u8>().add(i).write_volatile(v as u8) }
    }
    p
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}
