//! BSTR growth and replacement including embedded zeroes and failed allocation.
#![no_std]
#![no_main]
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
    fn ExitProcess(n: u32) -> !;
}
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "oleaut32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "oleaut32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn SysReAllocStringLen(slot: *mut *mut u16, text: *const u16, n: u32) -> i32;
    fn SysStringLen(text: *const u16) -> u32;
    fn SysFreeString(text: *mut u16);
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
        let mut b = core::ptr::null_mut();
        let s = [65, 0, 66];
        check(SysReAllocStringLen(&mut b, s.as_ptr(), 3) != 0, 1);
        check(
            SysStringLen(b) == 3
                && b.read() == 65
                && b.add(1).read() == 0
                && b.add(2).read() == 66
                && b.add(3).read() == 0,
            2,
        );
        check(SysReAllocStringLen(&mut b, core::ptr::null(), 32) != 0, 3);
        check(
            SysStringLen(b) == 32
                && b.read() == 65
                && b.add(2).read() == 66
                && b.add(32).read() == 0,
            4,
        );
        let old = b;
        check(
            SysReAllocStringLen(&mut b, core::ptr::null(), u32::MAX) == 0 && old == b,
            5,
        );
        check(SysReAllocStringLen(&mut b, s.as_ptr().add(2), 1) != 0, 6);
        check(
            SysStringLen(b) == 1 && b.read() == 66 && b.add(1).read() == 0,
            7,
        );
        SysFreeString(b);
        ExitProcess(0)
    }
}
