//! Link with /export:ExportedCheck=_ExportedCheck@4.
//! i686 comparison of DbgHelp sessions, exports and frame chains.
#![no_std]
#![no_main]
use core::ptr::null;
const _: () = assert!(size_of::<usize>() == 4);
type H = usize;
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn ExitProcess(n: u32) -> !;
    fn GetModuleHandleW(name: *const u16) -> H;

}
#[link(name = "dbghelp", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn EnumerateLoadedModulesW64(
        h: H,
        callback: unsafe extern "system" fn(*const u16, u64, u32, *mut u32) -> i32,
        out: *mut u32,
    ) -> i32;
    fn SymInitialize(h: H, s: *const u8, load: i32) -> i32;
    fn SymCleanup(h: H) -> i32;
    fn SymSetSearchPathW(h: H, s: *const u16) -> i32;
    fn SymGetSearchPathW(h: H, s: *mut u16, n: u32) -> i32;
    fn SymGetModuleBase64(h: H, pc: u64) -> u64;
    fn SymFromAddr(h: H, pc: u64, delta: *mut u64, sym: *mut u32) -> i32;
    fn SymSetOptions(opts: u32) -> u32;
    fn StackWalk64(
        machine: u32,
        h: H,
        t: H,
        frame: *mut u64,
        ctx: *mut u32,
        read: H,
        table: H,
        base: H,
        translate: H,
    ) -> i32;
}
unsafe extern "system" fn visit(path: *const u16, base: u64, bytes: u32, count: *mut u32) -> i32 {
    unsafe {
        check(!path.is_null() && *path != 0 && base != 0 && bytes != 0, 17);
        *count += 1;
        i32::from(*count < 2)
    }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn ExportedCheck(n: u32) -> u32 {
    n.wrapping_mul(3)
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe { ExitProcess(probe()) }
}
unsafe fn probe() -> u32 {
    unsafe {
        let h = usize::MAX;
        let mut visited = 0;
        check(
            EnumerateLoadedModulesW64(h, visit, &mut visited) != 0 && visited == 2,
            18,
        );
        check(SymSetOptions(0x204) == 0x204, 1);
        check(SymInitialize(h, b"C:\\\0".as_ptr(), 1) != 0, 2);
        let mut path = [0u16; 300];
        check(
            SymGetSearchPathW(h, path.as_mut_ptr(), 300) != 0 && path[..4] == [67, 58, 92, 0],
            3,
        );
        let new = [67, 58, 92, 87, 105, 110, 100, 111, 119, 115, 0];
        check(SymSetSearchPathW(h, new.as_ptr()) != 0, 4);
        check(
            SymGetSearchPathW(h, path.as_mut_ptr(), 300) != 0 && path[..11] == new,
            5,
        );
        let pc = ExportedCheck as *const () as u64;
        let base = GetModuleHandleW(null()) as u64;
        check(SymGetModuleBase64(h, pc) == base && base != 0, 6);
        let mut symbol = [0u64; 48];
        let ptr = symbol.as_mut_ptr().cast::<u32>();
        *ptr = 88;
        *ptr.add(20) = 256;
        let mut delta = 99;
        check(SymFromAddr(h, pc, &mut delta, ptr) != 0, 7);
        check(delta == 0, 81);
        check(symbol[7] == pc, 82); // Build 26100 reports a zero ModBase for this image export. Query the module separately.
        check(*ptr.add(19) > 0, 84);
        let mut chain = [0u32; 12];
        let fp = chain.as_ptr() as u32;
        chain[0] = fp + 24;
        chain[1] = pc as u32 + 1;
        chain[7] = pc as u32 + 2;
        let mut frame = [0u64; 33];
        frame[0] = pc;
        frame[4] = fp.into();
        frame[6] = (fp - 16).into();
        for i in [1, 5, 7] {
            frame[i] = 3u64 << 32
        }
        let mut ctx = [0u32; 179];
        ctx[0] = 0x10007;
        ctx[45] = fp;
        ctx[46] = pc as u32;
        ctx[49] = fp - 16;
        core::hint::black_box(&chain);
        check(
            StackWalk64(
                0x14c,
                h,
                h - 1,
                frame.as_mut_ptr(),
                ctx.as_mut_ptr(),
                0,
                0,
                0,
                0,
            ) != 0,
            9,
        );
        check(frame[0] == pc && frame[2] == pc + 1, 10);
        check(
            StackWalk64(
                0x14c,
                h,
                h - 1,
                frame.as_mut_ptr(),
                ctx.as_mut_ptr(),
                0,
                0,
                0,
                0,
            ) != 0,
            11,
        );
        check(frame[0] == pc + 1 && frame[4] == u64::from(fp + 24), 12);
        check(SymCleanup(h) != 0, 13);
        check(SymCleanup(h) == 0, 14);
        check(SymGetSearchPathW(h, path.as_mut_ptr(), 300) == 0, 15);
        check(
            SymInitialize(h, b"C:\\\0".as_ptr(), 0) != 0 && SymCleanup(h) != 0,
            16,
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
