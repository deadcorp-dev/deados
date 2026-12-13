use super::{CloseHandle, H, WaitForSingleObject, record};
use core::{
    ptr::null,
    sync::atomic::{AtomicUsize, Ordering},
};

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateDCW(driver: *const u16, device: *const u16, output: *const u16, mode: *const u8) -> H;
    fn GetDeviceCaps(dc: H, index: i32) -> i32;
    fn CreateCompatibleBitmap(dc: H, width: i32, height: i32) -> H;
    fn CreateCompatibleDC(dc: H) -> H;
    fn GetPixel(dc: H, x: i32, y: i32) -> u32;
    fn SelectObject(dc: H, obj: H) -> H;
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
        data: *const u32,
        info: *const i32,
        usage: u32,
        rop: u32,
    ) -> i32;
    fn DeleteObject(obj: H) -> i32;
    fn DeleteDC(dc: H) -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(
        sa: H,
        size: H,
        start: extern "system" fn(H) -> u32,
        arg: H,
        flags: u32,
        id: *mut u32,
    ) -> H;
}
static DC: AtomicUsize = AtomicUsize::new(0);
fn display() -> H {
    let name = (*b"DISPLAY\0").map(u16::from);
    unsafe { CreateDCW(name.as_ptr(), null(), null(), null()) }
}
extern "system" fn create(_: H) -> u32 {
    DC.store(display(), Ordering::Release);
    0
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let dc = display();
        check!(
            "dc.display",
            dc != 0
                && GetDeviceCaps(dc, 2) == 1
                && GetDeviceCaps(dc, 8) > 0
                && GetDeviceCaps(dc, 10) > 0
        );
        let bitmap = CreateCompatibleBitmap(dc, 2, 2);
        let mem = CreateCompatibleDC(dc);
        check!(
            "dc.compatible",
            bitmap != 0 && DeleteObject(bitmap) != 0 && mem != 0 && DeleteDC(mem) != 0
        );
        let b = CreateCompatibleBitmap(dc, 4, 4);
        let m = CreateCompatibleDC(dc);
        let prev = SelectObject(m, b);
        let mut header = [40, 2, -2, 0x200001, 0, 0, 0, 0, 0, 0, 0];
        let data = [0xff0000u32, 0xff00, 0xff, 0xffffff];
        let draw = |info: *const i32, w| {
            StretchDIBits(m, 0, 0, w, w, 0, 0, 2, 2, data.as_ptr(), info, 0, 0xcc0020)
        };
        check!(
            "dib.expand",
            draw(header.as_ptr(), 4) == 2
                && GetPixel(m, 0, 0) == 0xff
                && GetPixel(m, 3, 3) == 0xffffff
        );
        header[2] = 2;
        check!(
            "dib.bottom",
            draw(header.as_ptr(), 2) == 2
                && GetPixel(m, 0, 0) == 0xff0000
                && GetPixel(m, 1, 1) == 0xff00
        );
        check!(
            "dib.reduce",
            draw(header.as_ptr(), 1) == 2 && GetPixel(m, 0, 0) == 0
        );
        check!(
            "dib.cleanup",
            prev != 0 && SelectObject(m, prev) == b && DeleteDC(m) != 0 && DeleteObject(b) != 0
        );
        check!(
            "dc.release",
            DeleteDC(dc) != 0 && GetDeviceCaps(dc, 8) == 0 && DeleteDC(dc) == 0
        );
        let t = CreateThread(0, 0, create, 0, 0, core::ptr::null_mut());
        let done = t != 0 && WaitForSingleObject(t, 5000) == 0;
        if t != 0 {
            CloseHandle(t);
        }
        let shared = DC.load(Ordering::Acquire);
        check!(
            "dc.detach",
            done && shared != 0
                && GetDeviceCaps(shared, 8) > 0
                && DeleteDC(shared) != 0
                && GetDeviceCaps(shared, 8) == 0
        );
    }
    failures
}
