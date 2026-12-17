//! Exercise large unnamed event pools and HEAP_GENERATE_EXCEPTIONS on i386.
#![no_std]
#![no_main]
use core::sync::atomic::{AtomicUsize, Ordering};
type H = usize;
const _: () = assert!(size_of::<H>() == 4);
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn VirtualAlloc(base: H, n: usize, flags: u32, protect: u32) -> H;
    fn VirtualFree(base: H, n: usize, flags: u32) -> i32;
    fn GetProcessHeap() -> H;
    fn HeapAlloc(h: H, f: u32, n: usize) -> *mut u8;
    fn HeapReAlloc(h: H, f: u32, p: *mut u8, n: usize) -> *mut u8;
    fn HeapFree(h: H, f: u32, p: *mut u8) -> i32;
    fn HeapCreate(f: u32, i: usize, m: usize) -> H;
    fn HeapDestroy(h: H) -> i32;
    fn CreateEventA(a: H, manual: i32, set: i32, name: H) -> H;
    fn CloseHandle(h: H) -> i32;
    fn SetEvent(h: H) -> i32;
    fn WaitForSingleObject(h: H, ms: u32) -> u32;
    fn AddVectoredExceptionHandler(
        first: u32,
        callback: unsafe extern "system" fn(*const *const u32) -> i32,
    ) -> H;
    fn ExitProcess(n: u32) -> !;
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
static FIXED: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn exception(info: *const *const u32) -> i32 {
    unsafe {
        if **info != 0xc0000017 {
            ExitProcess(15)
        }
        let h = FIXED.load(Ordering::Relaxed);
        let p = HeapAlloc(h, 0, 16);
        check(!p.is_null() && HeapFree(h, 0, p) != 0, 16);
        check(HeapDestroy(h) != 0, 17);
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let h = GetProcessHeap();
        let p = HeapAlloc(h, 4, 12);
        check(!p.is_null(), 1);
        p.write(83);
        let q = HeapReAlloc(h, 4 | 8, p, 256);
        check(!q.is_null() && q.read() == 83 && q.add(255).read() == 0, 2);
        check(HeapFree(h, 0, q) != 0, 3);
        static mut EVENTS: [usize; 4112] = [0; 4112];
        // Only the initial thread runs this part of the test.
        let events = &mut *(&raw mut EVENTS);
        for slot in events.iter_mut() {
            *slot = CreateEventA(0, 0, 0, 0);
            check(*slot != 0, 4)
        }
        let last = events[4111];
        check(SetEvent(last) != 0, 5);
        check(WaitForSingleObject(events[0], 0) == 258, 6);
        check(
            WaitForSingleObject(last, 0) == 0 && WaitForSingleObject(last, 0) == 258,
            7,
        );
        for &event in events.iter() {
            check(CloseHandle(event) != 0, 8)
        }
        let event = CreateEventA(0, 1, 1, 0);
        check(
            event != 0 && WaitForSingleObject(event, 0) == 0 && CloseHandle(event) != 0,
            9,
        );
        let mut regions = [0; 768];
        for base in &mut regions {
            *base = VirtualAlloc(0, 4096, 0x2000, 4);
            check(*base != 0, 18);
        }
        let middle = regions[384];
        check(VirtualFree(middle, 0, 0x8000) != 0, 19);
        check(VirtualAlloc(middle, 4096, 0x3000, 4) == middle, 20);
        check((middle as *const u8).read_volatile() == 0, 21);
        for &base in regions.iter().rev() {
            check(VirtualFree(base, 0, 0x8000) != 0, 22);
        }
        let private = HeapCreate(0, 4096, 65536);
        check(private != 0, 10);
        check(HeapAlloc(private, 0, 1048576).is_null(), 11);
        FIXED.store(private, Ordering::Relaxed);
        check(AddVectoredExceptionHandler(1, exception) != 0, 12);
        let _ = HeapAlloc(private, 4, 1048576);
        ExitProcess(13)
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
