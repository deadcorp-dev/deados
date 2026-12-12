//! USER drawing and GDI pixel operations on live window DCs.
use crate::*;

pub(super) fn coordinates(x: i32, y: i32) -> u64 {
    u64::from(x as u32) | ((y as u64) << 32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPixel(dc: Handle, x: i32, y: i32) -> u32 {
    if bitmap::local(dc) {
        return bitmap::pixel(dc, x, y, None);
    }
    native(abi::READ_PIXEL, dc as u64, coordinates(x, y), 0) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPixel(dc: Handle, x: i32, y: i32, color: u32) -> u32 {
    let Some(color) = bitmap::resolve_pixel(dc, x, y, color) else {
        return u32::MAX;
    };
    if color & 0xff000000 != 0 {
        unsafe { SetLastError(50) };
        return u32::MAX;
    }
    if bitmap::local(dc) {
        return bitmap::pixel(dc, x, y, Some(color));
    }
    native(
        abi::WRITE_PIXEL,
        dc as u64,
        coordinates(x, y),
        u64::from(color),
    ) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNearestColor(dc: Handle, color: u32) -> u32 {
    // The current true-color BGRX target can represent every RGB triple.
    if color & 0xff000000 != 0 || unsafe { GetCurrentObject(dc, 6) } == 0 {
        return u32::MAX;
    }
    color
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawFocusRect(dc: Handle, rect: *const Rect) -> i32 {
    i32::from(native(abi::FOCUS_RECT, dc as u64, rect as u64, 0) == 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetRectEmpty(rect: *mut Rect) -> i32 {
    unsafe { SetRect(rect, 0, 0, 0, 0) }
}

unsafe fn decode(text: *const u8, count: i32, out: &mut [u16; 512]) -> Option<i32> {
    if count > 512 || count < -1 || (text.is_null() && count != 0) {
        return None;
    }
    for i in 0..=512 {
        if count == i as i32 {
            return Some(count);
        }
        let byte = unsafe { text.add(i).read() };
        if count == -1 && byte == 0 {
            return Some(i as i32);
        }
        *out.get_mut(i)? = nls::codepage::decode_byte(byte);
    }
    None
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawTextA(
    dc: Handle,
    text: *const u8,
    count: i32,
    rect: *mut Rect,
    format: u32,
) -> i32 {
    let mut wide = [0; 512];
    let Some(n) = (unsafe { decode(text, count, &mut wide) }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    unsafe { DrawTextW(dc, wide.as_ptr(), n, rect, format) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextExtentPoint32A(
    dc: Handle,
    text: *const u8,
    count: i32,
    size: *mut Size,
) -> i32 {
    if count < 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut wide = [0; 512];
    let Some(n) = (unsafe { decode(text, count, &mut wide) }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    unsafe { GetTextExtentPoint32W(dc, wide.as_ptr(), n, size) }
}
