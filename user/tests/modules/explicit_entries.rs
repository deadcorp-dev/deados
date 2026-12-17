//! i686 comparison of explicit ACL entries and Automation conversion.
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
    name = "advapi32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn InitializeAcl(p: *mut u32, len: u32, revision: u32) -> i32;
    fn AddAccessAllowedAce(p: *mut u32, revision: u32, mask: u32, sid: *const u32) -> i32;
    fn AddAccessDeniedAce(p: *mut u32, revision: u32, mask: u32, sid: *const u32) -> i32;
    fn GetExplicitEntriesFromAclW(p: *mut u32, n: *mut u32, out: *mut *mut u32) -> u32;
}
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn LocalFree(data: *mut u32) -> *mut u32;
}
#[link(
    name = "oleaut32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn VariantChangeType(out: *mut u64, src: *const u64, flags: u16, kind: u16) -> i32;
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
        let mut acl = [0u32; 64];
        let sid = [0x101u32, 0x1000000, 0];
        let p = acl.as_mut_ptr();
        check(InitializeAcl(p, 256, 2) != 0, 1);
        check(
            AddAccessDeniedAce(p, 2, 1, sid.as_ptr()) != 0
                && AddAccessAllowedAce(p, 2, 2, sid.as_ptr()) != 0,
            2,
        );
        let mut count = 0;
        let mut out = null_mut();
        check(
            GetExplicitEntriesFromAclW(p, &mut count, &mut out) == 0
                && count == 2
                && !out.is_null(),
            3,
        );
        check(
            *out == 1 && *out.add(1) == 3 && *out.add(8) == 2 && *out.add(9) == 1,
            4,
        );
        check(*out.add(5) == 0 && *out.add(13) == 0, 5);
        for i in [7, 15] {
            let data = *out.add(i) as *const u32;
            check(
                !data.is_null() && (0..3).all(|j| data.add(j).read_volatile() == sid[j]),
                6,
            );
        }
        check(LocalFree(out).is_null(), 7);
        let mut v = [2u64, 73];
        check(
            VariantChangeType(v.as_mut_ptr(), v.as_ptr(), 0, 3) == 0
                && v[0] as u16 == 3
                && v[1] as i32 == 73,
            8,
        );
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
