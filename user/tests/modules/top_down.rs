//! Check descending allocation, commitment inside a reservation and reuse.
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
    fn VirtualAlloc(address: usize, bytes: usize, kind: u32, protection: u32) -> usize;
    fn VirtualFree(address: usize, bytes: usize, kind: u32) -> i32;
    fn ExitProcess(n: u32) -> !;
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
        const TOP_RESERVE: u32 = 0x102000;
        let a = VirtualAlloc(0, 4097, TOP_RESERVE, 1);
        check(a != 0 && a % 65536 == 0, 1);
        let b = VirtualAlloc(0, 4097, TOP_RESERVE, 1);
        check(b != 0 && b < a && b % 65536 == 0, 2);
        check(VirtualAlloc(a + 4096, 4096, 0x1000, 4) == a + 4096, 3);
        let p = (a + 4096) as *mut u32;
        check(p.read_volatile() == 0, 4);
        p.write_volatile(19);
        check(p.read_volatile() == 19, 5);
        check(VirtualAlloc(b, 4096, TOP_RESERVE, 4) == 0, 6);
        check(VirtualFree(a, 0, 0x8000) != 0, 7);
        let c = VirtualAlloc(0, 4097, TOP_RESERVE, 1);
        check(c == a, 8);
        check(
            VirtualFree(c, 0, 0x8000) != 0 && VirtualFree(b, 0, 0x8000) != 0,
            9,
        );
        let big = VirtualAlloc(0, 512 << 20, TOP_RESERVE, 1);
        check(big != 0 && VirtualFree(big, 0, 0x8000) != 0, 10);
        ExitProcess(0)
    }
}
