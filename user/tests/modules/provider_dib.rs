//! A section-backed bitmap owns its view independently of caller handles.
use super::{GetLastError, H, record};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileMappingW(
        file: H,
        attributes: *const H,
        protect: u32,
        hi: u32,
        lo: u32,
        name: *const u16,
    ) -> H;
    fn MapViewOfFile(mapping: H, access: u32, hi: u32, lo: u32, bytes: H) -> *mut u8;
    fn UnmapViewOfFile(address: *mut u8) -> i32;
}
#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateBitmap(width: i32, height: i32, planes: u32, bits: u32, data: *const u8) -> H;
    fn CreateDIBSection(
        dc: H,
        info: *const i32,
        usage: u32,
        bits: *mut *mut u32,
        section: H,
        offset: u32,
    ) -> H;
    fn SetGraphicsMode(dc: H, mode: i32) -> i32;
    fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> H;
    fn SelectClipRgn(dc: H, region: H) -> i32;
    fn GetClipRgn(dc: H, region: H) -> i32;
    fn GetClipBox(dc: H, bounds: *mut i32) -> i32;
    fn GetRgnBox(region: H, bounds: *mut i32) -> i32;
    fn GetGraphicsMode(dc: H) -> i32;
    fn SetWorldTransform(dc: H, matrix: *const [f32; 6]) -> i32;
    fn ModifyWorldTransform(dc: H, matrix: *const [f32; 6], mode: u32) -> i32;
    fn GetWorldTransform(dc: H, matrix: *mut [f32; 6]) -> i32;
    fn GetObjectW(obj: H, size: i32, out: *mut u64) -> i32;
    fn DeleteObject(obj: H) -> i32;
    fn CreateCompatibleDC(dc: H) -> H;
    fn SelectObject(dc: H, obj: H) -> H;
    fn GetPixel(dc: H, x: i32, y: i32) -> u32;
    fn SetPixel(dc: H, x: i32, y: i32, value: u32) -> u32;
    fn DeleteDC(dc: H) -> i32;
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
        let fields = [
            40, 854, -480, 0x200001, 3, 0, 0, 0, 0, 0, 0xff0000, 0xff00, 0xff,
        ];
        let mut pixels = core::ptr::null_mut();
        let image = CreateDIBSection(0, fields.as_ptr(), 0, &mut pixels, 0, 0);
        let surface = CreateCompatibleDC(0);
        check!(
            "dib.bitfields",
            image != 0 && !pixels.is_null() && surface != 0
        );
        if image != 0 && !pixels.is_null() && surface != 0 {
            let old = SelectObject(surface, image);
            pixels.write(0x123456);
            pixels.add(854 * 480 - 1).write(0x654321);
            check!(
                "dib.bitfields.rgb",
                old != 0
                    && GetPixel(surface, 0, 0) == 0x563412
                    && GetPixel(surface, 853, 479) == 0x214365
            );
            check!("dib.bitfields.restore", SelectObject(surface, old) == image);
        }
        check!(
            "dib.bitfields.free",
            DeleteDC(surface) != 0 && DeleteObject(image) != 0
        );
        let mut v5 = [0i32; 31];
        v5[..13].copy_from_slice(&fields);
        v5[0] = 124;
        v5[1] = 32;
        v5[2] = 32;
        v5[13] = 0xff000000u32 as i32;
        let mut bgra = core::ptr::null_mut();
        let cursor = CreateDIBSection(0, v5.as_ptr(), 0, &mut bgra, 0, 0);
        let mask = CreateBitmap(32, 32, 1, 1, core::ptr::null());
        check!("dib.v5", cursor != 0 && !bgra.is_null());
        check!("dib.mask", mask != 0);
        if !bgra.is_null() {
            bgra.add(1023).write(0xffabcdef);
            check!("dib.alpha", bgra.add(1023).read() == 0xffabcdef);
        }
        check!("dib.v5.free", DeleteObject(cursor) != 0);
        check!("dib.mask.free", DeleteObject(mask) != 0);
        let info = [40, 3, -2, 0x200001, 0, 0, 0, 0, 0, 0];
        let mapping =
            CreateFileMappingW(H::MAX, core::ptr::null(), 4, 0, 131072, core::ptr::null());
        let view = MapViewOfFile(mapping, 2, 0, 0, 131072);
        check!("dib.view", mapping != 0 && !view.is_null());
        if mapping != 0 && !view.is_null() {
            let mut bits = core::ptr::null_mut();
            let short = CreateDIBSection(0, info.as_ptr(), 0, &mut bits, mapping, 131068);
            record("dib.short.error", GetLastError());
            check!("dib.short", short == 0 && bits.is_null());
            if short != 0 {
                DeleteObject(short);
            }
            let data = view.add(65540).cast::<u32>();
            data.write_volatile(0x123456);
            let bitmap = CreateDIBSection(0, info.as_ptr(), 0, &mut bits, mapping, 65540);
            check!("dib.create", bitmap != 0 && !bits.is_null());
            if bitmap != 0 && !bits.is_null() {
                let mut ds = [0u64; 13];
                record("dib.size", GetObjectW(bitmap, 104, ds.as_mut_ptr()) as u32);
                record("dib.height", (ds[5] & 0xffffffff) as u32);
                record("dib.bytes", (ds[6] >> 32) as u32);
                check!(
                    "dib.description",
                    ds[3] == bits as u64 && ds[11] == mapping as u64 && ds[12] as u32 == 65540
                );
                let dc = CreateCompatibleDC(0);
                let old = SelectObject(dc, bitmap);
                let rgn = CreateRectRgn(1, 0, 5, 4);
                let copy = CreateRectRgn(0, 0, 0, 0);
                let mut bounds = [0i32; 4];
                check!(
                    "clip.initial",
                    GetClipRgn(dc, copy) == 0
                        && GetClipBox(dc, bounds.as_mut_ptr()) == 2
                        && bounds == [0, 0, 3, 2]
                );
                check!(
                    "clip.select",
                    SelectClipRgn(dc, rgn) == 2 && DeleteObject(rgn) != 0
                );
                check!(
                    "clip.copy",
                    GetClipRgn(dc, copy) == 1
                        && GetRgnBox(copy, bounds.as_mut_ptr()) == 2
                        && bounds == [1, 0, 5, 4]
                );
                check!(
                    "clip.extent",
                    GetClipBox(dc, bounds.as_mut_ptr()) == 2 && bounds == [1, 0, 3, 2]
                );
                check!(
                    "clip.clear",
                    SelectClipRgn(dc, 0) == 2
                        && GetClipRgn(dc, copy) == 0
                        && DeleteObject(copy) != 0
                );
                let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                let mut matrix = [0.0; 6];
                check!(
                    "xform.compat",
                    GetGraphicsMode(dc) == 1 && SetWorldTransform(dc, &identity) == 0
                );
                check!(
                    "xform.advanced",
                    SetGraphicsMode(dc, 2) == 1 && GetGraphicsMode(dc) == 2
                );
                check!(
                    "xform.identity",
                    SetWorldTransform(dc, &identity) != 0
                        && GetWorldTransform(dc, &mut matrix) != 0
                        && matrix == identity
                );
                check!(
                    "xform.reset",
                    ModifyWorldTransform(dc, core::ptr::null(), 1) != 0
                        && SetGraphicsMode(dc, 1) == 2
                );
                check!(
                    "xform.invalid",
                    SetGraphicsMode(dc, 0) == 0 && GetGraphicsMode(dc) == 1
                );
                check!(
                    "dib.read",
                    old != 0 && bits.read_volatile() == 0x123456 && GetPixel(dc, 0, 0) == 0x563412
                );
                check!(
                    "dib.write",
                    SetPixel(dc, 2, 1, 0x214365) == 0x214365
                        && data.add(5).read_volatile() & 0xffffff == 0x654321
                );
                check!(
                    "dib.dc",
                    SelectObject(dc, old) == bitmap && DeleteDC(dc) != 0
                );
                check!("dib.close", super::CloseHandle(mapping) != 0);
                data.write_volatile(0xabcdef);
                check!("dib.retain", bits.read_volatile() == 0xabcdef);
                check!(
                    "dib.destroy",
                    DeleteObject(bitmap) != 0 && data.read_volatile() == 0xabcdef
                );
            } else {
                super::CloseHandle(mapping);
            }
        } else if mapping != 0 {
            super::CloseHandle(mapping);
        }
        if !view.is_null() {
            check!("dib.unmap", UnmapViewOfFile(view) != 0);
        }
    }
    failures
}
