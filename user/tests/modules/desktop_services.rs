//! Exercise Win32 providers through the same imported PE on Windows and DeadOS.
#![no_std]
#![no_main]
use core::ptr;
type H = usize;
#[repr(C, align(16))]
struct Head([usize; 2]);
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
    fn GetTempPathA(cap: u32, out: *mut u8) -> u32;
    fn GetTempFileNameA(root: *const u8, prefix: *const u8, unique: u32, out: *mut u8) -> u32;
    fn DeleteFileA(path: *const u8) -> i32;
    fn CreateDirectoryA(path: *const u8, attributes: H) -> i32;
    fn RemoveDirectoryA(path: *const u8) -> i32;
    fn CopyFileA(source: *const u8, dest: *const u8, exclusive: i32) -> i32;
    fn FindFirstChangeNotificationA(path: *const u8, tree: i32, filter: u32) -> H;
    fn FindNextChangeNotification(h: H) -> i32;
    fn FindCloseChangeNotification(h: H) -> i32;
    fn InitializeSListHead(p: *mut Head);
    fn InterlockedPushEntrySList(p: *mut Head, x: *mut Head) -> *mut Head;
    fn InterlockedFlushSList(p: *mut Head) -> *mut Head;
    fn QueryDepthSList(p: *mut Head) -> u16;
    fn CreateTimerQueue() -> H;
    fn CreateTimerQueueTimer(
        timer: *mut H,
        q: H,
        f: extern "system" fn(H, u8),
        ctx: H,
        due: u32,
        period: u32,
        flags: u32,
    ) -> i32;
    fn ChangeTimerQueueTimer(q: H, t: H, due: u32, period: u32) -> i32;
    fn DeleteTimerQueueTimer(q: H, t: H, done: H) -> i32;
    fn DeleteTimerQueueEx(q: H, done: H) -> i32;
    fn CreateEventW(sa: H, manual: i32, set: i32, name: H) -> H;
    fn SetEvent(e: H) -> i32;
    fn SignalObjectAndWait(a: H, b: H, timeout: u32, alert: i32) -> u32;
    fn WaitForSingleObject(h: H, timeout: u32) -> u32;
    fn CloseHandle(h: H) -> i32;
    fn CreateThread(
        sa: H,
        stack: H,
        f: extern "system" fn(H) -> u32,
        ctx: H,
        flags: u32,
        tid: H,
    ) -> H;
    fn TerminateThread(h: H, status: u32) -> i32;
    fn GetExitCodeThread(h: H, status: *mut u32) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "ole32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "ole32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CoTaskMemRealloc(p: *mut u8, n: usize) -> *mut u8;
    fn CoTaskMemFree(p: *mut u8);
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
    #[link_ordinal(277)]
    fn VarUI4FromStr(text: *const u16, locale: u32, flags: u32, value: *mut u32) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CreateAcceleratorTableW(items: *const u16, count: i32) -> H;
    fn DestroyAcceleratorTable(id: H) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "gdi32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CreateCompatibleDC(dc: H) -> H;
    fn SetMapMode(dc: H, mode: i32) -> i32;
    fn DeleteDC(dc: H) -> i32;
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
extern "system" fn tick(event: H, fired: u8) {
    if fired != 0 {
        unsafe {
            SetEvent(event);
        }
    }
}
extern "system" fn suspended(_: H) -> u32 {
    100
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut list = Head([0; 2]);
        let mut node = Head([0; 2]);
        InitializeSListHead(&mut list);
        check(QueryDepthSList(&mut list) == 0, 1);
        InterlockedPushEntrySList(&mut list, &mut node);
        check(QueryDepthSList(&mut list) == 1, 2);
        InterlockedFlushSList(&mut list);
        check(QueryDepthSList(&mut list) == 0, 3);
        let p = CoTaskMemRealloc(ptr::null_mut(), 8);
        check(!p.is_null(), 4);
        *p = 17;
        let q = CoTaskMemRealloc(p, 128);
        check(!q.is_null() && *q == 17, 5);
        CoTaskMemFree(q);
        for (i, (text, status, expected)) in [
            ("0", 0, 0),
            ("-1", 0x8002000a, 72),
            ("-0.1", 0, 0),
            ("4294967296", 0x8002000a, 72),
            ("&Hff", 0, 255),
            ("0x10", 0x80020005, 72),
            ("1,024", 0, 1024),
            ("12.5", 0, 12),
            ("13.5", 0, 14),
            ("1e2", 0, 100),
            ("foo", 0x80020005, 72),
            ("1.2", 0, 1),
            ("(4)", 0x8002000a, 72),
            ("$23", 0, 23),
            ("+123", 0, 123),
        ]
        .into_iter()
        .enumerate()
        {
            let mut wide = [0u16; 16];
            for (u, b) in wide.iter_mut().zip(text.bytes()) {
                *u = u16::from(b)
            }
            let mut n = 72;
            let result = VarUI4FromStr(wide.as_ptr(), 1033, 0, &mut n);
            check((result as u32, n) == (status, expected), 10 + i as u32)
        }
        let table = CreateAcceleratorTableW([0u16, 0x3bb, 3].as_ptr(), 1);
        check(table != 0 && DestroyAcceleratorTable(table) != 0, 26);
        let dc = CreateCompatibleDC(0);
        check(dc != 0 && SetMapMode(dc, 1) == 1 && DeleteDC(dc) != 0, 27);
        let a = CreateEventW(0, 0, 0, 0);
        let b = CreateEventW(0, 0, 1, 0);
        check(a != 0 && b != 0, 30);
        check(SignalObjectAndWait(a, b, 500, 0) == 0, 31);
        check(
            WaitForSingleObject(a, 0) == 0 && WaitForSingleObject(b, 0) == 258,
            32,
        );
        let queue = CreateTimerQueue();
        check(queue != 0, 33);
        let mut timer = 0;
        check(
            CreateTimerQueueTimer(&mut timer, queue, tick, b, 30000, 0, 0) != 0,
            34,
        );
        check(ChangeTimerQueueTimer(queue, timer, 10, 0) != 0, 35);
        check(WaitForSingleObject(b, 5000) == 0, 36);
        check(DeleteTimerQueueTimer(queue, timer, H::MAX) != 0, 37);
        check(DeleteTimerQueueEx(queue, H::MAX) != 0, 38);
        check(CloseHandle(a) != 0 && CloseHandle(b) != 0, 39);
        let thread = CreateThread(0, 0, suspended, 0, 4, 0);
        check(thread != 0, 40);
        check(TerminateThread(thread, 89) != 0, 41);
        check(WaitForSingleObject(thread, 5000) == 0, 42);
        let mut result = 0;
        check(
            GetExitCodeThread(thread, &mut result) != 0 && result == 89,
            43,
        );
        check(CloseHandle(thread) != 0, 44);
        let mut temp = [0u8; 260];
        let mut folder = [0u8; 260];
        let mut file = [0u8; 260];
        let n = GetTempPathA(260, temp.as_mut_ptr());
        check(n > 0 && n < 240, 45);
        check(
            GetTempFileNameA(temp.as_ptr(), b"chg\0".as_ptr(), 0, folder.as_mut_ptr()) != 0,
            46,
        );
        check(
            DeleteFileA(folder.as_ptr()) != 0 && CreateDirectoryA(folder.as_ptr(), 0) != 0,
            47,
        );
        let watch = FindFirstChangeNotificationA(folder.as_ptr(), 0, 1);
        check(watch != H::MAX && WaitForSingleObject(watch, 0) == 258, 48);
        check(
            GetTempFileNameA(folder.as_ptr(), b"src\0".as_ptr(), 0, file.as_mut_ptr()) != 0,
            49,
        );
        check(WaitForSingleObject(watch, 3000) == 0, 50);
        check(FindNextChangeNotification(watch) != 0, 51);
        let mut copy = folder;
        let i = copy.iter().position(|&b| b == 0).unwrap();
        copy[i..i + 6].copy_from_slice(b"\\copy\0");
        check(CopyFileA(file.as_ptr(), copy.as_ptr(), 1) != 0, 52);
        check(WaitForSingleObject(watch, 3000) == 0, 53);
        check(
            FindNextChangeNotification(watch) != 0 && FindCloseChangeNotification(watch) != 0,
            54,
        );
        check(
            DeleteFileA(file.as_ptr()) != 0 && DeleteFileA(copy.as_ptr()) != 0,
            55,
        );
        check(RemoveDirectoryA(folder.as_ptr()) != 0, 56);
        ExitProcess(0)
    }
}

use core::ffi::c_void;
// Freestanding entry point, with no CRT import.
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut c_void, value: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe { p.cast::<u8>().add(i).write_volatile(value as u8) }
    }
    p
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(p: *mut c_void, src: *const c_void, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe {
            p.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile())
        }
    }
    p
}
