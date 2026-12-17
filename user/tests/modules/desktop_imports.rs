//! Standalone AMD64 provider regression. The exit code identifies the failed check.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
type H = usize;
type Subclass = unsafe extern "system" fn(H, u32, H, isize, H, H) -> isize;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCurrentProcessorNumberEx(cpu: *mut u32);
    fn GetNumaProcessorNodeEx(cpu: *const u32, node: *mut u16) -> i32;
    fn GetNumaNodeProcessorMaskEx(node: u16, mask: *mut [u64; 2]) -> i32;
    fn GetNumaHighestNodeNumber(node: *mut u32) -> i32;
    fn VirtualFree(address: *mut u8, size: usize, flags: u32) -> i32;
}
#[link(name = "kernelbase", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc2(
        process: H,
        address: *mut u8,
        size: usize,
        flags: u32,
        protection: u32,
        params: H,
        count: u32,
    ) -> *mut u8;
}
#[link(name = "psapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleFileNameExW(process: H, module: H, path: *mut u16, count: u32) -> u32;
}
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: H,
        menu: H,
        instance: H,
        param: H,
    ) -> H;
    fn DestroyWindow(hwnd: H) -> i32;
    fn CreateIcon(
        module: H,
        w: i32,
        h: i32,
        planes: u8,
        depth: u8,
        mask: *const u8,
        color: *const u32,
    ) -> H;
    fn DestroyIcon(icon: H) -> i32;
    fn AdjustWindowRectExForDpi(
        rect: *mut [i32; 4],
        style: u32,
        menu: i32,
        ex: u32,
        dpi: u32,
    ) -> i32;
    fn EnableNonClientDpiScaling(hwnd: H) -> i32;
    fn SendMessageW(hwnd: H, msg: u32, w: H, l: isize) -> isize;
    fn CreateCaret(hwnd: H, bitmap: H, w: i32, h: i32) -> i32;
    fn SetCaretPos(x: i32, y: i32) -> i32;
    fn GetCaretPos(out: *mut [i32; 2]) -> i32;
    fn DestroyCaret() -> i32;
}
#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetWindowSubclass(hwnd: H, proc: Subclass, id: H, data: H) -> i32;
    fn RemoveWindowSubclass(hwnd: H, proc: Subclass, id: H) -> i32;
    fn DefSubclassProc(hwnd: H, msg: u32, w: H, l: isize) -> isize;
}
#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn StretchDIBits(
        dc: H,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        bits: *const u32,
        info: *const u32,
        usage: u32,
        rop: u32,
    ) -> i32;
    fn CreateCompatibleDC(source: H) -> H;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bits: u32, init: *const u8) -> H;
    fn SelectObject(dc: H, obj: H) -> H;
    fn SetBitmapBits(b: H, size: u32, src: *const u32) -> i32;
    fn Ellipse(dc: H, x: i32, y: i32, r: i32, b: i32) -> i32;
    fn GetPixel(dc: H, x: i32, y: i32) -> u32;
    fn DeleteDC(dc: H) -> i32;
    fn DeleteObject(obj: H) -> i32;
}
#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHCreateMemStream(buf: *const u8, n: u32) -> *mut Stream;
}
#[repr(C)]
struct Stream {
    table: *const Vtable,
}
type S = *mut Stream;
#[repr(C)]
struct Vtable {
    query: H,
    add: H,
    release: unsafe extern "system" fn(S) -> u32,
    read: unsafe extern "system" fn(S, *mut u8, u32, *mut u32) -> i32,
    write: unsafe extern "system" fn(S, *const u8, u32, *mut u32) -> i32,
    seek: unsafe extern "system" fn(S, i64, u32, *mut u64) -> i32,
    resize: unsafe extern "system" fn(S, u64) -> i32,
    rest: [H; 6],
    duplicate: unsafe extern "system" fn(S, *mut S) -> i32,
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
unsafe fn stream() {
    unsafe {
        let s = SHCreateMemStream(b"abc".as_ptr(), 3);
        check(!s.is_null(), 10);
        let v = &*(*s).table;
        let mut n = 0;
        let mut b = [0u8; 3];
        check(
            (v.read)(s, b.as_mut_ptr(), 1, &mut n) == 0 && n == 1 && b[0] == b'a',
            11,
        );
        let mut t = null_mut();
        check((v.duplicate)(s, &mut t) == 0 && !t.is_null(), 12);
        let other = &*(*t).table;
        check(
            (other.write)(t, b"Z".as_ptr(), 1, &mut n) == 0 && n == 1,
            13,
        );
        check(
            (v.read)(s, b.as_mut_ptr(), 2, &mut n) == 0 && n == 2 && b[0] == b'Z' && b[1] == b'c',
            14,
        );
        check((v.read)(s, b.as_mut_ptr(), 1, &mut n) == 1 && n == 0, 15);
        check((v.release)(s) == 0, 16);
        check(
            (other.resize)(t, 1) == 0 && (other.seek)(t, 0, 0, null_mut()) == 0,
            17,
        );
        check(
            (other.read)(t, b.as_mut_ptr(), 1, &mut n) == 0 && n == 1 && b[0] == b'a',
            18,
        );
        check((other.release)(t) == 0, 19);
    }
}
unsafe extern "system" fn hook(h: H, msg: u32, w: H, l: isize, id: H, data: H) -> isize {
    unsafe {
        if msg == 0x8055 {
            if id == 1 {
                return data as isize;
            }
            check(RemoveWindowSubclass(h, hook, id) != 0, 24);
            return DefSubclassProc(h, msg, w, l) + data as isize;
        }
        DefSubclassProc(h, msg, w, l)
    }
}
unsafe fn window() {
    unsafe {
        let class = [83u16, 84, 65, 84, 73, 67, 0];
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x80000000,
            0,
            0,
            32,
            32,
            0,
            0,
            0,
            0,
        );
        check(h != 0, 20);
        check(EnableNonClientDpiScaling(0) == 0, 51);
        let mut normal = [0, 0, 320, 200];
        let mut scaled = normal;
        check(
            AdjustWindowRectExForDpi(&mut normal, 0xcf0000, 1, 0, 96) != 0,
            52,
        );
        check(
            AdjustWindowRectExForDpi(&mut scaled, 0xcf0000, 1, 0, 192) != 0,
            53,
        );
        check(
            normal[1] < 0 && scaled[1] < normal[1] && scaled[2] >= 320,
            54,
        );
        static MASK: [u8; 8192] = [0; 8192];
        static COLOR: [u32; 65536] = [0xff228844; 65536];
        let icon = CreateIcon(0, 256, 256, 1, 32, MASK.as_ptr(), COLOR.as_ptr());
        check(icon != 0, 55);
        check(SendMessageW(h, 0x80, 1, icon as isize) == 0, 56);
        check(SendMessageW(h, 0x7f, 1, 0) as H == icon, 57);
        check(SendMessageW(h, 0x80, 1, 0) as H == icon, 58);
        check(DestroyIcon(icon) != 0, 59);
        check(SetWindowSubclass(h, hook, 1, 1) != 0, 21);
        check(SetWindowSubclass(h, hook, 2, 2) != 0, 22);
        check(SetWindowSubclass(h, hook, 1, 10) != 0, 23);
        check(SendMessageW(h, 0x8055, 0, 0) == 12, 25);
        check(SendMessageW(h, 0x8055, 0, 0) == 10, 26);
        check(RemoveWindowSubclass(h, hook, 1) != 0, 27);
        check(CreateCaret(h, 0, 1, 8) != 0 && SetCaretPos(3, 5) != 0, 28);
        let mut pos = [0; 2];
        check(
            GetCaretPos(&mut pos) != 0 && pos == [3, 5] && DestroyCaret() != 0,
            29,
        );
        check(DestroyWindow(h) != 0, 30);
    }
}
unsafe fn drawing() {
    unsafe {
        let dc = CreateCompatibleDC(0);
        let bitmap = CreateBitmap(9, 9, 1, 32, null());
        check(dc != 0 && bitmap != 0, 31);
        let pixels = [0x000000ffu32; 81];
        check(SetBitmapBits(bitmap, 324, pixels.as_ptr()) == 324, 32);
        let old = SelectObject(dc, bitmap);
        check(old != 0 && GetPixel(dc, 0, 0) == 0xff0000, 33);
        // Some callers supply sizeof(BITMAPINFO), including one RGBQUAD.
        let mut header = [44u32, 2, (-2i32) as u32, 0x200001, 0, 16, 0, 0, 0, 0, 0];
        let data = [0x00ff0000u32, 0x0000ff00, 0x000000ff, 0x00ffffff];
        let upload = |header: &[u32; 11]| {
            StretchDIBits(
                dc,
                1,
                1,
                2,
                2,
                0,
                0,
                2,
                2,
                data.as_ptr(),
                header.as_ptr(),
                0,
                0xcc0020,
            )
        };
        check(upload(&header) == 2, 60);
        check(
            GetPixel(dc, 1, 1) == 0xff && GetPixel(dc, 1, 2) == 0xff0000,
            61,
        );
        header[2] = 2;
        check(
            upload(&header) == 2 && GetPixel(dc, 1, 1) == 0xff0000 && GetPixel(dc, 1, 2) == 0xff,
            62,
        );
        check(
            Ellipse(dc, 0, 0, 9, 9) != 0
                && GetPixel(dc, 4, 4) == 0xffffff
                && GetPixel(dc, 0, 0) == 0xff0000,
            34,
        );
        check(
            SelectObject(dc, old) == bitmap && DeleteObject(bitmap) != 0 && DeleteDC(dc) != 0,
            35,
        );
    }
}
unsafe fn topology() {
    unsafe {
        let mut cpu = 0;
        GetCurrentProcessorNumberEx(&mut cpu);
        let mut node = 0xffff;
        let mut highest = 0;
        let mut mask = [0u64; 2];
        check(GetNumaHighestNodeNumber(&mut highest) != 0, 40);
        check(
            GetNumaProcessorNodeEx(&cpu, &mut node) != 0 && u32::from(node) <= highest,
            41,
        );
        check(GetNumaNodeProcessorMaskEx(node, &mut mask) != 0, 42);
        check(
            mask[1] as u16 == cpu as u16 && mask[0] & (1u64 << ((cpu >> 16) & 255)) != 0,
            43,
        );
        let bad = 0xffff;
        check(
            GetNumaProcessorNodeEx(&bad, &mut node) == 0 && node == 0xffff,
            44,
        );
        let page = VirtualAlloc2(0, null_mut(), 4096, 0x3000, 4, 0, 0);
        check(!page.is_null() && page.read_volatile() == 0, 45);
        page.write_volatile(42);
        check(
            page.read_volatile() == 42 && VirtualFree(page, 0, 0x8000) != 0,
            46,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut path = [core::mem::MaybeUninit::<u16>::uninit(); 128];
        check(
            GetModuleFileNameExW(usize::MAX, 0, path.as_mut_ptr().cast(), 128) > 0
                && path[0].assume_init() != 0,
            1,
        );
        stream();
        window();
        drawing();
        topology();
        ExitProcess(0)
    }
}
