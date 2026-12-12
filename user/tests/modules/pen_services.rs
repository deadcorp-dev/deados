//! GDI drawing, clipping, pattern and logical palette checks. Pass k for guest inspection.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}

unsafe fn drawing(dc: Handle) {
    unsafe {
        let nil = null_mut();
        let mem = CreateCompatibleDC(dc);
        let target = CreateCompatibleBitmap(dc, 64, 48);
        let old = SelectObject(mem, target);
        require(!mem.is_null() && !target.is_null() && !old.is_null(), 8);
        let white = GetStockObject(0);
        let original = GetCurrentObject(mem, 2);
        require(!white.is_null() && original == white, 9);
        let all = Rect {
            left: 0,
            top: 0,
            right: 64,
            bottom: 48,
        };
        require(
            FillRect(mem, &all, white) != 0 && GetPixel(mem, 4, 5) == 0xffffff,
            10,
        );
        let pen = CreatePen(0, 1, 0x0000cc);
        let oldpen = SelectObject(mem, pen);
        require(
            !pen.is_null() && !oldpen.is_null() && GetCurrentObject(mem, 1) == pen,
            11,
        );
        let mut prev = Point { x: 123, y: 123 };
        require(
            MoveToEx(mem, 4, 5, &mut prev) != 0 && prev.x == 0 && prev.y == 0,
            12,
        );
        require(
            LineTo(mem, 50, 5) != 0
                && GetPixel(mem, 4, 5) == 0xcc
                && GetPixel(mem, 49, 5) == 0xcc
                && GetPixel(mem, 50, 5) == 0xffffff,
            13,
        );
        require(
            MoveToEx(mem, 2, 2, &mut prev) != 0 && prev.x == 50 && prev.y == 5,
            14,
        );
        let blue = CreateSolidBrush(0xee4400);
        require(
            SelectObject(mem, blue) == white && Rectangle(mem, 8, 9, 38, 28) != 0,
            15,
        );
        require(
            GetPixel(mem, 8, 9) == 0xcc
                && GetPixel(mem, 37, 27) == 0xcc
                && GetPixel(mem, 36, 26) == 0xee4400
                && GetPixel(mem, 38, 20) == 0xffffff,
            16,
        );
        let clip = IntersectClipRect(mem, 12, 12, 28, 21);
        // Windows 26100 reports COMPLEXREGION for this rectangular intersection.
        require(matches!(clip, 2 | 3), 36);
        require(FillRect(mem, &all, white) != 0, 17);
        require(
            ExtSelectClipRgn(mem, nil, 5) != 0
                && GetPixel(mem, 12, 12) == 0xffffff
                && GetPixel(mem, 11, 12) == 0xee4400,
            18,
        );
        let r = CreateRectRgn(40, 8, 48, 25);
        require(
            ExtSelectClipRgn(mem, r, 5) == 2
                && DeleteObject(r) != 0
                && FillRect(mem, &all, blue) != 0
                && ExtSelectClipRgn(mem, nil, 5) != 0,
            19,
        );
        require(
            GetPixel(mem, 40, 9) == 0xee4400 && GetPixel(mem, 48, 9) == 0xffffff,
            20,
        );
        let mut bits = null_mut();
        let tile = CreateDIBSection(
            dc,
            &BitmapInfoHeader::top_down_32(2, 2),
            0,
            &mut bits,
            nil,
            0,
        );
        require(!tile.is_null() && !bits.is_null(), 21);
        let p = bits.cast::<u32>();
        p.write(0x008833);
        p.add(1).write(0x0044cc);
        p.add(2).write(0x0044cc);
        p.add(3).write(0x008833);
        let pattern = CreatePatternBrush(tile);
        require(!pattern.is_null() && DeleteObject(tile) != 0, 22);
        require(
            SetBrushOrgEx(mem, 1, 0, &mut prev) != 0
                && prev.x == 0
                && prev.y == 0
                && SelectObject(mem, pattern) == blue,
            23,
        );
        require(
            Rectangle(mem, 8, 30, 48, 45) != 0
                && GetPixel(mem, 11, 32) == 0x338800
                && GetPixel(mem, 12, 32) == 0xcc4400,
            24,
        );
        require(
            SelectObject(mem, white) == pattern
                && DeleteObject(pattern) != 0
                && DeleteObject(blue) != 0
                && SelectObject(mem, oldpen) == pen
                && DeleteObject(pen) != 0,
            25,
        );
        let p = LogPalette {
            version: 0x300,
            count: 1,
            entries: [PaletteEntry {
                red: 1,
                green: 2,
                blue: 3,
                flags: 0,
            }],
        };
        let palette = CreatePalette(&p);
        let previous = SelectPalette(mem, palette, 0);
        require(
            !palette.is_null() && !previous.is_null() && GetCurrentObject(mem, 5) == palette,
            26,
        );
        let changed = RealizePalette(mem);
        let sample = SetPixel(mem, 58, 40, 0x01000000);
        require(sample != u32::MAX && GetPixel(mem, 58, 40) == 0x030201, 34);
        let updated = UpdateColors(mem);
        #[repr(C)]
        struct Indexed {
            header: BitmapInfoHeader,
            entries: [RgbQuad; 2],
        }
        let mut indexed = Indexed {
            header: BitmapInfoHeader::top_down_32(4, 4),
            entries: [RgbQuad::default(); 2],
        };
        indexed.header.bit_count = 1;
        indexed.entries[1].red = 255;
        let mono = CreateDIBSection(dc, &indexed.header, 0, &mut bits, nil, 0);
        require(!mono.is_null() && SelectObject(mem, mono) == target, 31);
        let realized = RealizePalette(mem);
        let remapped = UpdateColors(mem);
        let mut entry = RgbQuad::default();
        require(GetDIBColorTable(mem, 0, 1, &mut entry) == 1, 32);
        require(realized == 0 && remapped == 0 && entry.red == 0, 35);
        require(
            SelectObject(mem, target) == mono && DeleteObject(mono) != 0,
            33,
        );

        // On this true-color display Windows reports no palette remapping.
        require(changed == 0 && updated == 0 && UpdateColors(dc) == 0, 27);
        require(
            SelectPalette(mem, previous, 0) == palette && DeleteObject(palette) != 0,
            28,
        );
        require(
            SetStretchBltMode(dc, 3) > 0
                && StretchBlt(dc, 4, 4, 224, 144, mem, 0, 0, 64, 48, 0xcc0020) != 0,
            29,
        );
        require(
            SelectObject(mem, old) == target && DeleteObject(target) != 0 && DeleteDC(mem) != 0,
            30,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide(b"Drawing test - press K\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(DefWindowProcW),
            background: 6usize as Handle,
            ..Default::default()
        };
        require(RegisterClassW(&class) != 0, 2);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0xcf0000,
            80,
            80,
            320,
            205,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!w.is_null(), 3);
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        let interactive = *end.sub(1) == 107;
        ShowWindow(w, 4);
        ShowWindow(w, if interactive { 5 } else { 4 });
        let mut m = Message::new();
        while PeekMessageW(&mut m, null_mut(), 0, 0, 1) != 0 {
            DispatchMessageW(&m);
        }
        let dc = GetDC(w);
        require(!dc.is_null(), 4);
        drawing(dc);
        require(ReleaseDC(w, dc) != 0, 5);
        if interactive {
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                if m.message == 0x100 && m.wparam == 75 {
                    break;
                }
                DispatchMessageW(&m);
            }
        }
        require(DestroyWindow(w) != 0, 6);
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
