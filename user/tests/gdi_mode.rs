//! Imported GDI contracts compared with the authored native Windows fixture.
use super::{require, wide};
use win32::*;

pub unsafe fn check(window: Handle, other: Handle) {
    unsafe {
        let null = core::ptr::null_mut();
        let system = GetStockObject(13);
        require(!system.is_null() && GetStockObject(-1).is_null(), 1101);
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            w!("Selawik").as_ptr(),
        );
        require(!font.is_null(), 1102);
        let dc = GetDC(window);
        let second = GetDC(window);
        require(
            !dc.is_null() && !second.is_null() && dc != second && dc != window,
            1103,
        );
        require(
            GetCurrentObject(dc, 6) == system && GetCurrentObject(second, 6) == system,
            1104,
        );
        for (input, display) in [
            ("A&bc&&d", "Abc&d"),
            ("&A&B", "AB"),
            ("&&A", "&A"),
            ("End&", "End"),
        ] {
            let input = runtime::wide(input);
            let display = runtime::wide(display);
            let mut expected = Size::default();
            require(
                GetTextExtentPoint32W(
                    dc,
                    display.as_ptr(),
                    (display.len() - 1) as i32,
                    &mut expected,
                ) != 0,
                1125,
            );
            for flags in [0x420, 0x100420] {
                let mut rect = Rect {
                    left: 0,
                    top: 0,
                    right: 200,
                    bottom: 40,
                };
                require(
                    DrawTextW(
                        dc,
                        input.as_ptr(),
                        (input.len() - 1) as i32,
                        &mut rect,
                        flags,
                    ) == expected.height
                        && rect.right == expected.width
                        && rect.bottom == expected.height,
                    1126,
                );
            }
            let mut rect = Rect {
                left: 0,
                top: 0,
                right: 200,
                bottom: 40,
            };
            require(
                DrawTextW(
                    dc,
                    input.as_ptr(),
                    (input.len() - 1) as i32,
                    &mut rect,
                    0x200020,
                ) == expected.height,
                1127,
            );
            require(SetTextColor(dc, 0) == 0, 1128);
        }
        require(SelectObject(dc, font) == system, 1105);
        require(
            SelectObject(dc, null).is_null() && SelectObject(dc, 0x1234usize as Handle).is_null(),
            1106,
        );
        require(
            SelectObject(dc, ((font as usize) | (1usize << 32)) as Handle).is_null(),
            1107,
        );
        require(
            GetCurrentObject(dc, 6) == font && GetCurrentObject(second, 6) == system,
            1108,
        );
        require(SelectObject(window, system).is_null(), 1109);
        require(!GetCurrentObject(dc, 6).is_null(), 1110);
        require(DeleteObject(font) != 0 && DeleteObject(font) != 0, 1111);
        let mut size = Size::default();
        require(
            GetTextExtentPoint32W(dc, w!("Alive").as_ptr(), 5, &mut size) != 0 && size.width > 0,
            1112,
        );
        require(
            GetCurrentObject(dc, 6) == font && SelectObject(second, font).is_null(),
            1113,
        );
        require(
            SelectObject(dc, system) == font && DeleteObject(font) == 0,
            1114,
        );
        require(SelectObject(second, font).is_null(), 1115);
        require(
            DeleteObject(system) != 0 && GetStockObject(13) == system,
            1116,
        );
        require(
            ReleaseDC(other, dc) != 0 && GetCurrentObject(dc, 6).is_null(),
            1117,
        );
        require(
            SelectObject(dc, system).is_null() && ReleaseDC(window, dc) == 0,
            1118,
        );
        require(ReleaseDC(window, second) != 0, 1119);
        let mut paint = PaintStruct::new();
        let dc = BeginPaint(window, &mut paint);
        require(
            !dc.is_null() && paint.dc == dc && GetCurrentObject(dc, 6) == system,
            1120,
        );
        require(
            EndPaint(other, &paint) != 0 && GetCurrentObject(dc, 6).is_null(),
            1121,
        );
        require(EndPaint(window, &paint) != 0, 1122);
        require(GetCurrentObject(dc, 6).is_null(), 1123);
        let dc = BeginPaint(window, &mut paint);
        require(
            !dc.is_null() && ReleaseDC(window, dc) != 0 && EndPaint(window, &paint) != 0,
            1124,
        );
    }
}
