//! USER32 FrameRect on a memory DC. Exercise the same PE on Windows and DeadOS.
#![no_std]
#![no_main]
type Rect = [i32; 4];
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
    link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn FrameRect(dc: usize, rect: *const Rect, brush: usize) -> i32;
    fn FillRect(dc: usize, rect: *const Rect, brush: usize) -> i32;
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
    fn GetStockObject(index: i32) -> usize;
    fn CreateSolidBrush(color: u32) -> usize;
    fn GetPixel(dc: usize, x: i32, y: i32) -> u32;
    fn IntersectClipRect(dc: usize, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    fn SelectClipRgn(dc: usize, region: usize) -> i32;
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
const COLOR: u32 = 0x2917ad;
fn verify(dc: usize, rows: [u16; 8], code: u32) {
    for (y, row) in rows.iter().enumerate() {
        for x in 0..9 {
            let expected = if row & (1 << x) != 0 { COLOR } else { 0 };
            check(unsafe { GetPixel(dc, x, y as i32) } == expected, code)
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let dc = CreateCompatibleDC(0);
        let bitmap = CreateBitmap(9, 8, 1, 32, core::ptr::null());
        let brush = CreateSolidBrush(COLOR);
        check(dc != 0 && bitmap != 0 && brush != 0, 1);
        let previous = SelectObject(dc, bitmap);
        let selected = GetCurrentObject(dc, 2);
        check(previous != 0 && selected != 0, 2);
        let clear = || check(FillRect(dc, &[0, 0, 9, 8], GetStockObject(4)) != 0, 3);
        let r = [2, 2, 7, 6];
        clear();
        check(
            FrameRect(dc, &r, brush) != 0 && GetCurrentObject(dc, 2) == selected,
            4,
        );
        verify(dc, [0, 0, 124, 68, 68, 124, 0, 0], 5);
        clear();
        check(
            FrameRect(dc, &[7, 2, 2, 6], brush) == 0 && FrameRect(dc, &[2, 6, 7, 2], brush) == 0,
            6,
        );
        check(FrameRect(dc, &r, GetStockObject(5)) != 0, 7);
        verify(dc, [0; 8], 8);
        check(FrameRect(dc, &[2, 2, 3, 3], brush) != 0, 9);
        verify(dc, [0, 0, 4, 0, 0, 0, 0, 0], 10);
        clear();
        // Equal endpoints differ from inverted bounds on build 26100.
        check(FrameRect(dc, &[2, 2, 2, 5], brush) != 0, 11);
        verify(dc, [0, 0, 0, 6, 0, 0, 0, 0], 12);
        clear();
        check(FrameRect(dc, &[3, 4, 7, 4], brush) != 0, 13);
        verify(dc, [0, 0, 0, 120, 120, 0, 0, 0], 14);
        clear();
        check(
            IntersectClipRect(dc, 4, 1, 9, 5) != 0 && FrameRect(dc, &r, brush) != 0,
            15,
        );
        check(SelectClipRgn(dc, 0) != 0, 16);
        verify(dc, [0, 0, 112, 64, 64, 0, 0, 0], 17);
        check(FrameRect(0, &r, brush) == 0, 18);
        check(
            DeleteObject(brush) != 0 && SelectObject(dc, previous) == bitmap,
            19,
        );
        check(DeleteObject(bitmap) != 0 && DeleteDC(dc) != 0, 20);
        ExitProcess(0)
    }
}
