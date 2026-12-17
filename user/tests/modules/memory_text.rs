//! Font selection, metrics and actual clipped glyph pixels in a memory DC.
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

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let desktop = GetDesktopWindow();
        let screen = GetDC(desktop);
        let mut extent = Size::default();
        require(!desktop.is_null() && !screen.is_null(), 21);
        require(
            GetTextExtentPoint32W(screen, [77u16].as_ptr(), 1, &mut extent) != 0
                && extent.height > 0,
            22,
        );
        require(ReleaseDC(desktop, screen) == 1, 23);
        // NONCLIENTMETRICSA with and without the padded border field.
        for len in [340u32, 344] {
            let mut fields = [0xaaaaaaaa_u32; 87];
            fields[0] = len;
            require(
                SystemParametersInfoA(0x29, len, fields.as_mut_ptr().cast(), 0) != 0,
                24,
            );
            require(
                fields[0] == len && fields[len as usize / 4] == 0xaaaaaaaa,
                25,
            );
            require((fields[70] as i32).abs() < 100 && fields[77] & 255 != 0, 26);
        }
        let dc = CreateCompatibleDC(null_mut());
        let mut pixels = null_mut();
        let image = CreateDIBSection(
            dc,
            &BitmapInfoHeader::top_down_32(192, 32),
            0,
            &mut pixels,
            null_mut(),
            0,
        );
        require(!dc.is_null() && !image.is_null() && !pixels.is_null(), 1);
        let old = SelectObject(dc, image);
        let src = CreateCompatibleDC(dc);
        let mut data = null_mut();
        let tile = CreateDIBSection(
            dc,
            &BitmapInfoHeader::top_down_32(16, 8),
            0,
            &mut data,
            null_mut(),
            0,
        );
        require(!src.is_null() && !tile.is_null(), 10);
        let prev = SelectObject(src, tile);
        require(
            SetPixel(src, 2, 4, 0x112233) == 0x112233 && SetPixel(dc, 2, 19, 0x654321) == 0x654321,
            11,
        );
        require(BitBlt(dc, 0, 8, 16, 16, src, 0, 0, 0xcc0020) != 0, 12);
        require(
            GetPixel(dc, 2, 12) == 0x112233 && GetPixel(dc, 2, 19) == 0x654321,
            13,
        );
        require(
            SelectObject(src, prev) == tile && DeleteObject(tile) != 0 && DeleteDC(src) != 0,
            14,
        );
        // Check a LISTBOX painting into a supplied offscreen DC.
        let class = [76u16, 73, 83, 84, 66, 79, 88, 0];
        let list = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x80000000,
            0,
            0,
            192,
            32,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        require(!list.is_null(), 15);
        for message in [0x318, 15] {
            let color = GetSysColor(5);
            require(SetPixel(dc, 160, 20, color ^ 0xffffff) != u32::MAX, 16);
            SendMessageW(
                list,
                message,
                dc as usize,
                if message == 15 { 0 } else { 4 },
            );
            require(
                GetPixel(dc, 160, 20)
                    == if message == 15 {
                        color ^ 0xffffff
                    } else {
                        color
                    },
                if message == 15 { 17 } else { 18 },
            );
            require(GetCurrentObject(dc, 7) == image, 19);
        }
        require(DestroyWindow(list) != 0, 20);
        let request = LogFont::new(-12, 400, "Tahoma");
        let font = CreateFontIndirectW(&request);
        require(!font.is_null() && !old.is_null(), 2);
        let mut result = LogFont::new(0, 0, "");
        require(
            GetObjectW(font, 92, (&raw mut result).cast()) == 92
                && result.height == -12
                && result.face[0] == 84,
            3,
        );
        let original = SelectObject(dc, font);
        require(!original.is_null() && GetCurrentObject(dc, 6) == font, 4);
        let text = [77u16; 20];
        let mut size = Size::default();
        require(
            GetTextExtentPoint32W(dc, text.as_ptr(), 20, &mut size) != 0
                && size.width > 128
                && size.height > 0,
            5,
        );
        let clip = Rect {
            left: 4,
            top: 0,
            right: 156,
            bottom: 32,
        };
        require(
            ExtTextOutW(dc, 0, 0, 6, &clip, text.as_ptr(), 20, null()) != 0,
            6,
        );
        let mut dark = false;
        let mut light = false;
        for x in 128..156 {
            for y in 0..size.height.min(32) {
                let v = GetPixel(dc, x, y);
                dark |= v & 255 < 128;
                light |= v == 0xffffff;
            }
        }
        require(dark && light, 7);
        require(
            SelectObject(dc, original) == font && DeleteObject(font) != 0,
            8,
        );
        require(
            SelectObject(dc, old) == image && DeleteObject(image) != 0 && DeleteDC(dc) != 0,
            9,
        );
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
