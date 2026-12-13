//! GDI region mutation, serialization and handle retirement.
use super::{GetLastError, H, record};
#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> H;
    fn SetRectRgn(h: H, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn GetRgnBox(h: H, rect: *mut i32) -> i32;
    fn GetRegionData(h: H, bytes: u32, data: *mut i32) -> u32;
    fn EqualRgn(a: H, b: H) -> i32;
    fn CombineRgn(h: H, a: H, b: H, mode: i32) -> i32;
    fn DeleteObject(h: H) -> i32;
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
        let a = CreateRectRgn(0, 0, 1, 1);
        let b = CreateRectRgn(-2, -1, 6, 5);
        let mut r = [7; 4];
        let mut data = [123; 17];
        check!(
            "region.set",
            a != 0
                && b != 0
                && EqualRgn(a, b) == 0
                && SetRectRgn(a, 6, 5, -2, -1) != 0
                && EqualRgn(a, b) != 0
        );
        check!(
            "region.simple",
            GetRgnBox(a, r.as_mut_ptr()) == 2 && r == [-2, -1, 6, 5]
        );
        check!(
            "region.union",
            SetRectRgn(a, 8, 1, 10, 3) != 0
                && CombineRgn(a, a, b, 2) == 3
                && GetRgnBox(a, r.as_mut_ptr()) == 3
                && r == [-2, -1, 10, 5]
        );
        check!(
            "region.size",
            GetRegionData(a, 0, core::ptr::null_mut()) == 96
        );
        check!(
            "region.short",
            GetRegionData(a, 64, data.as_mut_ptr()) == 0
                && GetLastError() == 87
                && data == [123; 17]
        );
        let mut bands = [0; 24];
        check!(
            "region.bands",
            GetRegionData(a, 96, bands.as_mut_ptr()) == 96
                && bands
                    == [
                        32, 1, 4, 64, -2, -1, 10, 5, -2, -1, 6, 1, -2, 1, 6, 3, 8, 1, 10, 3, -2, 3,
                        6, 5
                    ]
        );
        check!(
            "region.replace",
            SetRectRgn(a, 9, 1, 7, 3) != 0
                && GetRegionData(a, 68, data.as_mut_ptr()) == 48
                && data[..13] == [32, 1, 1, 16, 7, 1, 9, 3, 7, 1, 9, 3, 123]
        );
        check!(
            "region.empty",
            SetRectRgn(a, 5, 0, 5, 9) != 0
                && GetRgnBox(a, r.as_mut_ptr()) == 1
                && r == [0; 4]
                && GetRegionData(a, 68, data.as_mut_ptr()) == 32
                && data[..8] == [32, 1, 0, 0, 0, 0, 0, 0]
        );
        check!("region.free", DeleteObject(a) != 0 && DeleteObject(b) != 0);
        check!(
            "region.invalid",
            SetRectRgn(0, 0, 0, 2, 2) == 0 && GetRgnBox(0, r.as_mut_ptr()) == 0
        );
        check!(
            "region.stale",
            GetRegionData(a, 0, core::ptr::null_mut()) == 0 && GetLastError() == 6
        );
    }
    failures
}
