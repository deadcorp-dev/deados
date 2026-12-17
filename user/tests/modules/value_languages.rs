//! i686 comparison of registry and resource queries. Link provider-resources.rc.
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

#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn EnumResourceLanguagesW(
        h: usize,
        ty: usize,
        id: usize,
        cb: unsafe extern "system" fn(usize, usize, usize, u16, *mut u32) -> i32,
        p: *mut u32,
    ) -> i32;
    fn GetLastError() -> u32;
}
#[repr(C)]
struct Entry {
    name: *mut u16,
    len: u32,
    data: usize,
    kind: u32,
}
#[link(
    name = "advapi32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn RegOpenKeyExW(
        root: usize,
        name: *const u16,
        flags: u32,
        access: u32,
        out: *mut usize,
    ) -> i32;
    fn RegQueryMultipleValuesW(
        h: usize,
        entry: *mut Entry,
        n: u32,
        data: *mut u16,
        total: *mut u32,
    ) -> i32;
    fn RegCloseKey(k: usize) -> i32;
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe extern "system" fn language(
    _h: usize,
    t: usize,
    id: usize,
    lang: u16,
    data: *mut u32,
) -> i32 {
    check(t == 10 && id == 201 && lang == 0x40c, 1);
    unsafe { *data += 1 }
    1
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe { ExitProcess(probe()) }
}
unsafe fn probe() -> u32 {
    unsafe {
        let mut count = 0;
        check(
            EnumResourceLanguagesW(0, 10, 201, language, &mut count) != 0 && count == 1,
            2,
        );
        check(
            EnumResourceLanguagesW(0, 10, 1999, language, &mut count) == 0
                && GetLastError() == 1814
                && count == 1,
            3,
        );
        let mut key = 0;
        let path = (*b"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0").map(u16::from);
        check(
            RegOpenKeyExW(0x80000002, path.as_ptr(), 0, 1, &mut key) == 0,
            4,
        );
        let mut name = (*b"CurrentMajorVersionNumber\0").map(u16::from);
        let mut e = Entry {
            name: name.as_mut_ptr(),
            len: 0,
            data: 0,
            kind: 0,
        };
        let mut len = 0;
        check(
            RegQueryMultipleValuesW(key, &mut e, 1, null_mut(), &mut len) == 234 && len == 4,
            5,
        );
        let mut data = [0u32, 0xc0ffee];
        let buffer = data.as_mut_ptr().cast();
        check(
            RegQueryMultipleValuesW(key, &mut e, 1, buffer, &mut len) == 0,
            6,
        );
        check(
            len == 4
                && e.data == buffer as usize
                && e.len == 4
                && e.kind == 4
                && data == [10, 0xc0ffee],
            7,
        );
        check(RegCloseKey(key) == 0, 8);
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
