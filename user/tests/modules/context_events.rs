//! i686 comparison of apartment lifetime, ACL evaluation and FD_WRITE delivery.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
const _: () = assert!(size_of::<usize>() == 4);
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn ExitProcess(n: u32) -> !;
    fn GetLastError() -> u32;
    fn Sleep(ms: u32);
}
#[link(name = "ole32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CoInitializeEx(p: usize, flags: u32) -> i32;
    fn CoGetObjectContext(iid: *const u32, out: *mut usize) -> u32;
    fn CoUninitialize();
}
#[link(
    name = "advapi32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn LookupAccountSidW(
        system: usize,
        sid: *const u32,
        name: *mut u16,
        n: *mut u32,
        domain: *mut u16,
        d: *mut u32,
        kind: *mut u32,
    ) -> i32;
    fn GetEffectiveRightsFromAclW(acl: *const u32, who: *const u32, rights: *mut u32) -> u32;
}
#[link(name = "ws2_32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn WSAStartup(v: u16, data: *mut u32) -> i32;
    fn WSACleanup() -> i32;
    fn socket(f: i32, t: i32, p: i32) -> usize;
    fn closesocket(s: usize) -> i32;
    fn WSAAsyncSelect(s: usize, hwnd: usize, msg: u32, mask: u32) -> i32;
}
#[link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn GetCursorInfo(info: *mut u32) -> i32;
    fn CreatePopupMenu() -> usize;
    fn SetMenuInfo(h: usize, p: *const u32) -> i32;
    fn GetMenuInfo(h: usize, p: *mut u32) -> i32;
    fn DestroyMenu(h: usize) -> i32;
    fn InvertRect(h: usize, rect: *const i32) -> i32;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: usize,
        menu: usize,
        instance: usize,
        param: usize,
    ) -> usize;
    fn DestroyWindow(w: usize) -> i32;
    fn PeekMessageW(msg: *mut u32, w: usize, min: u32, max: u32, remove: u32) -> i32;
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe extern "system" fn call(p: *mut u32) -> i32 {
    unsafe { *p.add(1) = 42 };
    1
}
#[link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CreateCompatibleDC(h: usize) -> usize;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: usize) -> usize;
    fn SelectObject(dc: usize, obj: usize) -> usize;
    fn SetPixel(dc: usize, x: i32, y: i32, color: u32) -> u32;
    fn GetPixel(dc: usize, x: i32, y: i32) -> u32;
    fn DeleteObject(obj: usize) -> i32;
    fn DeleteDC(dc: usize) -> i32;
}
#[link(name = "shell32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn SHGetFileInfoW(path: *const u16, attrs: u32, info: *mut u16, size: u32, flags: u32)
    -> usize;
    fn SHGetFileInfoA(path: *const u8, attrs: u32, info: *mut u8, size: u32, flags: u32) -> usize;
    fn SHQueryUserNotificationState(out: *mut u32) -> i32;
}
unsafe fn desktop() {
    unsafe {
        let mut info_w = [0u32; 173];
        let mut info_a = [0u32; 88];
        let path = [67u16, 58, 92, 0x0394, 101, 109, 111, 0];
        let wide = info_w.as_mut_ptr().cast::<u16>();
        let ansi = info_a.as_mut_ptr().cast::<u8>();
        check(
            SHGetFileInfoW(path.as_ptr(), 16, wide, 692, 0x610) != 0
                && *wide.add(6) == 0x0394
                && *wide.add(10) == 0
                && *wide.add(266) != 0,
            42,
        );
        check(
            SHGetFileInfoA(b"C:\\Menu\0".as_ptr(), 16, ansi, 352, 0x610) != 0
                && *ansi.add(12) == 77
                && *ansi.add(16) == 0
                && *ansi.add(272) != 0,
            43,
        );
        let mut state = 0;
        check(
            SHQueryUserNotificationState(&mut state) == 0 && (1..=7).contains(&state),
            44,
        );
        let mut cursor = [0u32; 5];
        check(GetCursorInfo(cursor.as_mut_ptr()) == 0, 31);
        cursor[0] = 20;
        check(GetCursorInfo(cursor.as_mut_ptr()) != 0, 32);
        let menu = CreatePopupMenu();
        check(menu != 0, 33);
        let mut info = [28, 12, 0, 0, 0, 49, 0x13572468u32];
        check(SetMenuInfo(menu, info.as_ptr()) != 0, 34);
        info[5] = 0;
        info[6] = 0;
        check(
            GetMenuInfo(menu, info.as_mut_ptr()) != 0 && info[5] == 49 && info[6] == 0x13572468,
            35,
        );
        check(
            DestroyMenu(menu) != 0 && GetMenuInfo(menu, info.as_mut_ptr()) == 0,
            36,
        );
        let dc = CreateCompatibleDC(0);
        let bmp = CreateBitmap(3, 3, 1, 32, 0);
        check(dc != 0 && bmp != 0, 37);
        let old = SelectObject(dc, bmp);
        check(
            old != 0 && SetPixel(dc, 1, 1, 0x123456) == 0x123456 && SetPixel(dc, 2, 2, 0) == 0,
            38,
        );
        let r = [1, 1, 2, 2];
        check(
            InvertRect(dc, r.as_ptr()) != 0
                && GetPixel(dc, 1, 1) == 0xedcba9
                && GetPixel(dc, 2, 2) == 0,
            39,
        );
        check(
            InvertRect(dc, r.as_ptr()) != 0 && GetPixel(dc, 1, 1) == 0x123456,
            40,
        );
        check(
            SelectObject(dc, old) == bmp && DeleteObject(bmp) != 0 && DeleteDC(dc) != 0,
            41,
        );
    }
}
unsafe fn test() {
    unsafe {
        desktop();
        let iid = [0x1da, 0, 0xc0, 0x46000000];
        let mut other = iid;
        other[0] = 0x12345678;
        let mut ctx = 0;
        check(CoGetObjectContext(iid.as_ptr(), &mut ctx) == 0x800401f0, 1);
        check(CoInitializeEx(0, 2) == 0, 2);
        check(
            CoGetObjectContext(other.as_ptr(), &mut ctx) == 0x80004002 && ctx == 0,
            3,
        );
        check(
            CoGetObjectContext(iid.as_ptr(), &mut ctx) == 0 && ctx != 0,
            4,
        );
        let vt = *(ctx as *const *const usize);
        let invoke: unsafe extern "system" fn(
            usize,
            unsafe extern "system" fn(*mut u32) -> i32,
            *mut u32,
            *const u32,
            i32,
            usize,
        ) -> i32 = core::mem::transmute(*vt.add(3));
        let release: unsafe extern "system" fn(usize) -> u32 = core::mem::transmute(*vt.add(2));
        let mut arg = [0u32; 3];
        check(
            invoke(ctx, call, arg.as_mut_ptr(), iid.as_ptr(), 3, 0) == 1 && arg[1] == 42,
            5,
        );
        release(ctx);
        CoUninitialize();
        check(CoGetObjectContext(iid.as_ptr(), &mut ctx) == 0x800401f0, 6);

        let world = [0x101, 0x01000000, 0];
        let (mut n, mut d, mut kind) = (0, 0, 0);
        check(
            LookupAccountSidW(
                0,
                world.as_ptr(),
                null_mut(),
                &mut n,
                null_mut(),
                &mut d,
                &mut kind,
            ) == 0
                && GetLastError() == 122
                && n > 1
                && n <= 64
                && d <= 64,
            7,
        );
        let mut name = [0u16; 64];
        let mut domain = [0u16; 64];
        check(
            LookupAccountSidW(
                0,
                world.as_ptr(),
                name.as_mut_ptr(),
                &mut n,
                domain.as_mut_ptr(),
                &mut d,
                &mut kind,
            ) != 0
                && name[n as usize] == 0
                && kind == 5,
            8,
        );
        let acl = [0x001c0002, 1, 0x00140000, 0x5, world[0], world[1], world[2]];
        let who = [0, 0, 0, 5, world.as_ptr() as u32];
        let mut rights = 0;
        check(
            GetEffectiveRightsFromAclW(acl.as_ptr(), who.as_ptr(), &mut rights) == 0 && rights == 5,
            9,
        );

        let mut data = [0u32; 128];
        check(WSAStartup(0x202, data.as_mut_ptr()) == 0, 10);
        let s = socket(2, 2, 17);
        check(s != usize::MAX, 11);
        let w = CreateWindowExW(
            0,
            [83, 84, 65, 84, 73, 67, 0].as_ptr(),
            null(),
            0,
            1,
            1,
            20,
            20,
            0,
            0,
            0,
            0,
        );
        check(w != 0, 12);
        check(WSAAsyncSelect(s, w, 0x8041, 2) == 0, 13);
        let mut msg = [0u32; 10];
        for _ in 0..50 {
            if PeekMessageW(msg.as_mut_ptr(), w, 0x8041, 0x8041, 1) != 0 {
                break;
            }
            Sleep(10)
        }
        check(msg[2] == s as u32 && msg[3] == 2, 14);
        check(WSAAsyncSelect(s, w, 0, 0) == 0, 15);
        check(
            closesocket(s) == 0 && WSACleanup() == 0 && DestroyWindow(w) != 0,
            16,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        test();
        ExitProcess(0)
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
