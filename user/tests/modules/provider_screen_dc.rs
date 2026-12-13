use super::{H, record};
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetDC(window: H) -> H;
    fn ReleaseDC(window: H, dc: H) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, data: *mut u32, flags: u32) -> i32;
}
#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFontIndirectW(font: *const u32) -> H;
    fn GetTextMetricsW(dc: H, metrics: *mut i32) -> i32;
    fn GetTextExtentPoint32W(dc: H, text: *const u16, len: i32, size: *mut i32) -> i32;
    fn SelectObject(dc: H, obj: H) -> H;
    fn DeleteObject(obj: H) -> i32;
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
        let mut smoothing = u32::MAX;
        check!(
            "screen.smoothing",
            SystemParametersInfoW(0x4a, 0, &mut smoothing, 0) != 0 && smoothing <= 1
        );
        check!(
            "screen.smoothing.type",
            SystemParametersInfoW(0x200a, 0, &mut smoothing, 0) != 0 && matches!(smoothing, 1 | 2)
        );
        let mut metrics = [0u32; 127];
        metrics[0] = 504;
        metrics[126] = 0x1234;
        check!(
            "screen.nonclient",
            SystemParametersInfoW(0x29, 504, metrics.as_mut_ptr(), 0) != 0
                && metrics[126] == 0x1234
                && metrics[102] != 0
                && metrics[109] != 0
        );
        let font = CreateFontIndirectW(metrics.as_ptr().add(102));
        let dc = GetDC(0);
        let old = SelectObject(dc, font);
        check!("screen.font", dc != 0 && font != 0 && old != 0);
        let mut tm = [0i32; 16];
        check!(
            "screen.measure",
            GetTextMetricsW(dc, tm.as_mut_ptr()) != 0 && tm[0] > 0 && tm[0] == tm[1] + tm[2]
        );
        let mut size = [0i32; 2];
        check!(
            "screen.extent",
            GetTextExtentPoint32W(dc, [65, 66].as_ptr(), 2, size.as_mut_ptr()) != 0
                && size[0] > 0
                && size[1] > 0
        );
        check!(
            "screen.restore",
            SelectObject(dc, old) == font && DeleteObject(font) != 0 && ReleaseDC(0, dc) != 0
        );
        let mut title = [0u32; 23];
        check!(
            "screen.title",
            SystemParametersInfoW(0x1f, 92, title.as_mut_ptr(), 0) != 0
                && title[0] != 0
                && title[7] != 0
        );
    }
    failures
}
