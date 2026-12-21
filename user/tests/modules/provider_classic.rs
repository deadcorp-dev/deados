//! Classic application painting on an ordinary window and a packed DIB.
use super::{H, record};
use core::ptr::{null, null_mut};

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Default)]
struct IconInfo {
    icon: i32,
    x: u32,
    y: u32,
    mask: H,
    color: H,
}

const _: () = {
    assert!(core::mem::size_of::<IconInfo>() == 32);
    assert!(core::mem::offset_of!(IconInfo, mask) == 16);
};

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: H,
        menu: H,
        instance: H,
        data: H,
    ) -> H;
    fn SetWindowPos(w: H, after: H, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn ShowWindow(w: H, cmd: i32) -> i32;
    fn SetFocus(w: H) -> H;
    fn GetFocus() -> H;
    fn ChildWindowFromPoint(w: H, pt: Point) -> H;
    fn SendMessageW(w: H, msg: u32, wp: H, lp: isize) -> isize;
    fn DestroyWindow(w: H) -> i32;
    fn DrawFocusRect(dc: H, r: *const i32) -> i32;
    fn FillRect(dc: H, r: *const i32, b: H) -> i32;
    fn GetDC(w: H) -> H;
    fn ReleaseDC(w: H, dc: H) -> i32;
    fn DrawTextW(dc: H, text: *const u16, n: i32, r: *mut i32, flags: u32) -> i32;
    fn CreateIconFromResourceEx(
        data: *mut u8,
        len: u32,
        icon: i32,
        version: u32,
        w: i32,
        h: i32,
        flags: u32,
    ) -> H;
    fn GetIconInfo(icon: H, info: *mut IconInfo) -> i32;
    fn DestroyIcon(icon: H) -> i32;
}
#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStockObject(i: i32) -> H;
    fn SaveDC(dc: H) -> i32;
    fn RestoreDC(dc: H, level: i32) -> i32;
    fn SetWindowOrgEx(dc: H, x: i32, y: i32, old: *mut i32) -> i32;
    fn SetViewportOrgEx(dc: H, x: i32, y: i32, old: *mut i32) -> i32;
    fn LPtoDP(dc: H, p: *mut i32, n: i32) -> i32;
    fn DPtoLP(dc: H, p: *mut i32, n: i32) -> i32;
    fn SetTextColor(dc: H, c: u32) -> u32;
    fn GetTextColor(dc: H) -> u32;
    fn IntersectClipRect(dc: H, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn GetClipBox(dc: H, r: *mut i32) -> i32;
    fn CreateDIBSection(
        dc: H,
        info: *const i32,
        usage: u32,
        bits: *mut *mut u32,
        section: H,
        offset: u32,
    ) -> H;
    fn CreateCompatibleDC(dc: H) -> H;
    fn DeleteDC(dc: H) -> i32;
    fn SelectObject(dc: H, obj: H) -> H;
    fn SetPixel(dc: H, x: i32, y: i32, c: u32) -> u32;
    fn GetPixel(dc: H, x: i32, y: i32) -> u32;
    fn DeleteObject(obj: H) -> i32;
}

pub unsafe fn test() -> u32 {
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        record(label, ok as u32);
        failures += u32::from(!ok);
    };
    unsafe {
        let class = (*b"Button\0").map(u16::from);
        let parent = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x80000000,
            0,
            0,
            100,
            60,
            0,
            0,
            0,
            0,
        );
        let child = || {
            CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                0x40000000,
                0,
                0,
                75,
                40,
                parent,
                0,
                0,
                0,
            )
        };
        let back = child();
        let front = child();
        let hit = || ChildWindowFromPoint(parent, Point { x: 5, y: 5 });
        ShowWindow(front, 5);
        check(
            "child.stack",
            parent != 0
                && back != 0
                && front != 0
                && SetWindowPos(front, 0, 0, 0, 0, 0, 0x13) != 0
                && hit() == front,
        );
        ShowWindow(back, 4);
        check("child.show", hit() == front);
        SetFocus(back);
        check("child.focus", GetFocus() == back && hit() == front);
        SetFocus(0);
        check("child.destroy", DestroyWindow(parent) != 0);
        for (kind, state, label) in [(4, 1, "button.radio"), (5, 2, "button.three")] {
            let w = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                0x80000000 | kind,
                0,
                0,
                100,
                60,
                0,
                0,
                0,
                0,
            );
            check(label, w != 0);
            if w == 0 {
                continue;
            }
            SendMessageW(w, 0xf1, state, 0);
            check(
                "button.check",
                SendMessageW(w, 0xf0, 0, 0) == state as isize,
            );
            let dc = GetDC(w);
            let level = SaveDC(dc);
            let before = SetTextColor(dc, 0x123456);
            let mut pt = [0, 0];
            check(
                "dc.origins",
                level > 0
                    && SetWindowOrgEx(dc, -5, -6, null_mut()) != 0
                    && SetViewportOrgEx(dc, 2, 1, null_mut()) != 0
                    && LPtoDP(dc, pt.as_mut_ptr(), 1) != 0
                    && pt == [7, 7]
                    && DPtoLP(dc, pt.as_mut_ptr(), 1) != 0
                    && pt == [0, 0],
            );
            check(
                "dc.nested",
                SaveDC(dc) > level && IntersectClipRect(dc, 1, 2, 12, 15) != 0,
            );
            let mut r = [0, 0, 140, 60];
            let text = (*b"Label").map(u16::from);
            check(
                "dc.label",
                DrawTextW(dc, text.as_ptr(), 5, r.as_mut_ptr(), 0x434) > 0
                    && r[2] > r[0]
                    && r[3] > r[1],
            );
            let words = (*b"Label Label").map(u16::from);
            let height = DrawTextW(dc, text.as_ptr(), 5, r.as_mut_ptr(), 0x420);
            check(
                "dc.wrap",
                DrawTextW(dc, words.as_ptr(), 11, r.as_mut_ptr(), 0x450) == 2 * height
                    && height > 0,
            );
            check(
                "dc.restore",
                RestoreDC(dc, level) != 0
                    && GetTextColor(dc) == before
                    && LPtoDP(dc, pt.as_mut_ptr(), 1) != 0
                    && pt == [0, 0]
                    && RestoreDC(dc, level) == 0,
            );
            check("dc.release", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        }
        let info = [40, 3, -2, 0x180001, 0, 0, 0, 0, 0, 0];
        let mut bits = null_mut();
        let image = CreateDIBSection(0, info.as_ptr(), 0, &mut bits, 0, 0);
        let dc = CreateCompatibleDC(0);
        let old = SelectObject(dc, image);
        check(
            "dib.bgr24",
            image != 0
                && old != 0
                && !bits.is_null()
                && SetWindowOrgEx(dc, -1, 0, null_mut()) != 0
                && SetPixel(dc, 1, 1, 0x123456) == 0x123456
                && bits.cast::<u8>().add(18).read_volatile() == 0x12
                && bits.cast::<u8>().add(20).read_volatile() == 0x56,
        );
        let bounds = [-1, 0, 2, 2];
        let sample = || {
            [
                GetPixel(dc, -1, 0),
                GetPixel(dc, 0, 0),
                GetPixel(dc, 1, 0),
                GetPixel(dc, -1, 1),
                GetPixel(dc, 0, 1),
                GetPixel(dc, 1, 1),
            ]
        };
        let before = sample();
        check(
            "dc.focus",
            DrawFocusRect(dc, bounds.as_ptr()) != 0
                && sample() != before
                && DrawFocusRect(dc, bounds.as_ptr()) != 0
                && sample() == before,
        );
        let brush = SelectObject(dc, GetStockObject(4));
        check(
            "dc.fill",
            brush != 0
                && SetPixel(dc, 0, 0, 1) == 1
                && FillRect(dc, [0, 0, 1, 1].as_ptr(), 0) != 0
                && GetPixel(dc, 0, 0) == 0
                && SelectObject(dc, brush) != 0,
        );
        let mut r = [0; 4];
        check(
            "dc.clip",
            IntersectClipRect(dc, 0, 0, 1, 2) != 0
                && GetClipBox(dc, r.as_mut_ptr()) == 2
                && r == [0, 0, 1, 2],
        );
        check(
            "dib.bgr24.free",
            SelectObject(dc, old) == image && DeleteObject(image) != 0 && DeleteDC(dc) != 0,
        );
        // 16x16, 4-bit, two planes stacked bottom-up. Index 1 is red.
        let mut data = [0u32; 74];
        data[..4].copy_from_slice(&[40, 16, 32, 0x40001]);
        data[11] = 0xff0000;
        data[56] = 0x10;
        let icon = CreateIconFromResourceEx(data.as_mut_ptr().cast(), 296, 1, 0x30000, 16, 16, 0);
        let mut ii = IconInfo::default();
        check(
            "icon.copy",
            icon != 0
                && GetIconInfo(icon, &mut ii) != 0
                && ii.icon != 0
                && ii.mask != 0
                && ii.color != 0
                && DestroyIcon(icon) != 0,
        );
        let dc = CreateCompatibleDC(0);
        let old = SelectObject(dc, ii.color);
        check(
            "icon.indexed",
            old != 0 && GetPixel(dc, 0, 0) == 255 && GetPixel(dc, 1, 0) == 0,
        );
        check(
            "icon.free",
            SelectObject(dc, old) == ii.color
                && DeleteObject(ii.mask) != 0
                && DeleteObject(ii.color) != 0
                && DeleteDC(dc) != 0,
        );
    }
    failures
}
