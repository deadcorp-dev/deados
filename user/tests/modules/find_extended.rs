//! Search a local extended drive path, including wildcard and missing matches.
#![no_std]
#![no_main]
use core::mem::MaybeUninit;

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
    fn GetModuleFileNameW(module: usize, path: *mut u16, count: u32) -> u32;
    fn FindFirstFileW(pattern: *const u16, data: *mut [u32; 148]) -> usize;
    fn FindFirstFileExW(
        pattern: *const u16,
        level: u32,
        data: *mut [u32; 148],
        search: u32,
        filter: usize,
        flags: u32,
    ) -> usize;
    fn FindClose(search: usize) -> i32;
    fn GetLastError() -> u32;
    fn ExitProcess(code: u32) -> !;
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
        let mut path = MaybeUninit::<[u16; 512]>::uninit();
        let p = path.as_mut_ptr().cast::<u16>();
        p.cast::<[u16; 4]>().write([92, 92, 63, 92]);
        let n = GetModuleFileNameW(0, p.add(4), 480) as usize;
        check((4..480).contains(&n) && p.add(5).read() == 58, 1);
        let mut data = MaybeUninit::<[u32; 148]>::uninit();
        for _ in 0..20 {
            let handle = FindFirstFileW(p, data.as_mut_ptr());
            check(handle != usize::MAX, 2);
            check(data.as_ptr().cast::<u32>().read() & 16 == 0, 3);
            check(FindClose(handle) != 0, 4);
        }
        let mut at = n + 4;
        while at > 6 && p.add(at - 1).read() != 92 {
            at -= 1;
        }
        p.add(at).cast::<[u16; 4]>().write([42, 46, 42, 0]);
        let search = FindFirstFileExW(p, 1, data.as_mut_ptr(), 0, 0, 2);
        check(search != usize::MAX, 5);
        check(FindClose(search) != 0, 6);
        for (i, c) in b"missing-af923e.tmp\0".iter().enumerate() {
            p.add(at + i).write(*c as u16);
        }
        check(
            FindFirstFileW(p, data.as_mut_ptr()) == usize::MAX && GetLastError() == 2,
            7,
        );
        ExitProcess(0)
    }
}
