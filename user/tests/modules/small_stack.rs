//! I386 only. Link /stack:4096,4096. Exit bytes from high to low give
//! primary, default worker, 4 KiB and 32 KiB worker reservations in 64 KiB units.

#![no_std]
#![no_main]
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn VirtualQuery(p: usize, mem: *mut u32, len: usize) -> usize;
    fn CreateThread(
        sa: usize,
        sz: usize,
        start: extern "system" fn(usize) -> u32,
        arg: usize,
        flags: u32,
        id: usize,
    ) -> usize;
    fn GetExitCodeThread(h: usize, out: *mut u32) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CloseHandle(h: usize) -> i32;
    fn ExitProcess(n: u32) -> !;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}
extern "system" fn units(_: usize) -> u32 {
    let mut mem = [0u32; 7];
    let top: usize;
    unsafe {
        core::arch::asm!("mov {}, fs:[4]",out(reg)top,options(nostack,preserves_flags));
        if VirtualQuery(top - 1, mem.as_mut_ptr(), 28) != 28 {
            return 0xfe;
        }
        ((top as u32).wrapping_sub(mem[1])) >> 16
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let a = units(0);
        let mut result = a;
        for sz in [0, 4096, 32768] {
            let h = CreateThread(0, sz, units, 0, 0, 0);
            let mut b = 0;
            if WaitForSingleObject(h, 5000) != 0 || GetExitCodeThread(h, &mut b) == 0 {
                ExitProcess(0xff)
            }
            CloseHandle(h);
            result = (result << 8) | b
        }
        ExitProcess(result)
    }
}
