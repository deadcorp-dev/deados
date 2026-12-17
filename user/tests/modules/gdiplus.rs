//! Verify GDI+ on a caller-owned HDC with nested startup and teardown.
#![no_std]
#![no_main]
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;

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
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "gdiplus", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "gdiplus", kind = "raw-dylib"))]
unsafe extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const Input, out: usize) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(dc: usize, g: *mut usize) -> i32;
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, p: *mut usize) -> i32;
    fn GdipDeletePen(p: usize) -> i32;
    fn GdipDeleteGraphics(g: usize) -> i32;
    fn GdipSetSmoothingMode(g: usize, mode: i32) -> i32;
    fn GdipDrawLineI(g: usize, p: usize, x: i32, y: i32, x2: i32, y2: i32) -> i32;
    fn GdipGraphicsClear(g: usize, color: u32) -> i32;
}
#[repr(C)]
struct Input {
    version: u32,
    callback: usize,
    thread: i32,
    codecs: i32,
}

#[cfg_attr(
    target_arch = "x86",
    link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "gdi32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CreateCompatibleDC(source: usize) -> usize;
    fn CreateBitmap(width: i32, height: i32, planes: u32, bits: u32, init: *const u32) -> usize;
    fn SelectObject(dc: usize, object: usize) -> usize;
    fn GetCurrentObject(dc: usize, kind: u32) -> usize;
    fn GetPixel(dc: usize, x: i32, y: i32) -> u32;
    fn DeleteObject(object: usize) -> i32;
    fn DeleteDC(dc: usize) -> i32;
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
        let mut t = 0;
        let mut t2 = 0;
        let input = Input {
            version: 1,
            callback: 0,
            thread: 0,
            codecs: 0,
        };
        check(GdiplusStartup(&mut t, &input, 0) == 0 && t != 0, 1);
        check(GdiplusStartup(&mut t2, &input, 0) == 0 && t2 != 0, 2);
        GdiplusShutdown(t);
        let dc = CreateCompatibleDC(0);
        let bitmap = CreateBitmap(16, 16, 1, 32, core::ptr::null());
        check(dc != 0 && bitmap != 0, 3);
        let old = SelectObject(dc, bitmap);
        check(old != 0, 4);
        let mut g = 0;
        let mut pen = 0;
        check(GdipCreateFromHDC(dc, &mut g) == 0 && g != 0, 5);
        check(GdipGraphicsClear(g, 0xff123456) == 0, 6);
        check(
            GdipCreatePen1(0xff10c0ff, 1.0, 0, &mut pen) == 0 && pen != 0,
            7,
        );
        check(GdipSetSmoothingMode(g, 2) == 0, 8);
        check(GdipDrawLineI(g, pen, 1, 8, 14, 8) == 0, 9);
        check(GdipDeletePen(pen) == 0 && GdipDeleteGraphics(g) == 0, 10);
        check(GetCurrentObject(dc, 7) == bitmap, 11);
        check(GetPixel(dc, 5, 8) == 0xffc010, 12);
        check(GetPixel(dc, 5, 4) == 0x563412, 13);
        check(
            SelectObject(dc, old) == bitmap && DeleteObject(bitmap) != 0 && DeleteDC(dc) != 0,
            14,
        );
        GdiplusShutdown(t2);
        ExitProcess(0)
    }
}
