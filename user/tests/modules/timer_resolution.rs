//! Check process request lifetime independently of the hardware resolution range.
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
    link(name = "ntdll", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "ntdll", kind = "raw-dylib"))]
unsafe extern "system" {
    fn NtSetTimerResolution(desired: u32, enable: u8, result: *mut u32) -> u32;
    fn NtQueryTimerResolution(min: *mut u32, max: *mut u32, actual: *mut u32) -> u32;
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
        let (mut slow, mut fast, mut current) = (0, 0, 0);
        check(
            NtQueryTimerResolution(&mut slow, &mut fast, &mut current) == 0,
            1,
        );
        check(fast > 0 && fast <= current && current <= slow, 2);
        let mut actual = 0;
        check(NtSetTimerResolution(0, 0, &mut actual) == 0xc0000245, 3);
        check(
            NtSetTimerResolution(10000, 1, &mut actual) == 0 && actual != 0,
            4,
        );
        check(
            NtSetTimerResolution(fast, 1, &mut actual) == 0 && actual != 0,
            5,
        );
        check(
            NtQueryTimerResolution(&mut slow, &mut fast, &mut current) == 0 && current == fast,
            6,
        );
        check(NtSetTimerResolution(0, 0, &mut actual) == 0, 7);
        check(NtSetTimerResolution(0, 0, &mut actual) == 0xc0000245, 8);
        ExitProcess(0)
    }
}
