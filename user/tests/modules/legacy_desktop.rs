//! ANSI desktop entry points, ACL ownership and accelerator lifetime.
#![no_std]
#![no_main]
use core::ptr;
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetLastError() -> u32;
    fn GetTimeFormatA(
        locale: u32,
        flags: u32,
        time: *const u16,
        picture: *const u8,
        out: *mut u8,
        len: i32,
    ) -> i32;
    fn GetLogicalDriveStringsA(len: u32, out: *mut u8) -> u32;
}
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "advapi32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "advapi32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn AllocateAndInitializeSid(
        authority: *const u8,
        count: u8,
        a: u32,
        b: u32,
        c: u32,
        d: u32,
        e: u32,
        f: u32,
        g: u32,
        h: u32,
        out: *mut *mut u8,
    ) -> i32;
    fn FreeSid(sid: *mut u8) -> *mut u8;
    fn AddAccessAllowedAce(acl: *mut u32, revision: u32, mask: u32, sid: *const u8) -> i32;
    fn AddAccessDeniedAce(acl: *mut u32, revision: u32, mask: u32, sid: *const u8) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CreateAcceleratorTableA(items: *mut u16, count: i32) -> usize;
    fn CopyAcceleratorTableA(table: usize, out: *mut u16, count: i32) -> i32;
    fn DestroyAcceleratorTable(table: usize) -> i32;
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
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut sid = ptr::null_mut();
        check(
            AllocateAndInitializeSid(
                [0u8, 0, 0, 0, 0, 5].as_ptr(),
                1,
                18,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                &mut sid,
            ) != 0,
            1,
        );
        let mut acl = [0u32; 12];
        acl[0] = 48 << 16 | 2;
        check(AddAccessDeniedAce(acl.as_mut_ptr(), 2, 1, sid) != 0, 2);
        check(AddAccessAllowedAce(acl.as_mut_ptr(), 2, 2, sid) != 0, 3);
        check(
            AddAccessAllowedAce(acl.as_mut_ptr(), 2, 3, sid) == 0 && GetLastError() == 1344,
            4,
        );
        check(FreeSid(sid).is_null(), 5);
        check(
            acl[1] == 2
                && acl[2] == 0x140001
                && acl[6] == 18
                && acl[7] == 0x140000
                && acl[11] == 18,
            6,
        );
        let now = [2026u16, 12, 3, 16, 19, 8, 7, 0];
        let time = |p, n| GetTimeFormatA(0x409, 0, now.as_ptr(), c"HH:mm:ss".as_ptr().cast(), p, n);
        let mut buf = [0u8; 9];
        check(time(ptr::null_mut(), 0) == 9, 7);
        check(time(buf.as_mut_ptr(), 8) == 0 && GetLastError() == 122, 8);
        check(
            time(buf.as_mut_ptr(), 9) == 9
                && u64::from_le_bytes(buf[..8].try_into().unwrap())
                    == u64::from_le_bytes(*b"19:08:07")
                && buf[8] == 0,
            9,
        );
        check(GetLogicalDriveStringsA(0, ptr::null_mut()) >= 5, 10);
        let mut entries = [9, 65, 123, 0, 0xe9, 456];
        let table = CreateAcceleratorTableA(entries.as_mut_ptr(), 2);
        check(
            table != 0 && CopyAcceleratorTableA(table, ptr::null_mut(), 0) == 2,
            11,
        );
        let mut out = [0u16; 6];
        check(
            CopyAcceleratorTableA(table, out.as_mut_ptr(), 1) == 1 && out[2] == 123 && out[5] == 0,
            12,
        );
        check(
            CopyAcceleratorTableA(table, out.as_mut_ptr(), 2) == 2
                && out[4] == 0xe9
                && out[5] == 456,
            13,
        );
        check(DestroyAcceleratorTable(table) != 0, 14);
        check(CopyAcceleratorTableA(table, out.as_mut_ptr(), 2) == 0, 15);
        ExitProcess(0)
    }
}
