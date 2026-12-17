//! Single-line DrawText layout over the selected DC's real font and clip.
use crate::{CreateSolidBrush, DeleteObject, FillRect};
use crate::{GetTextExtentPoint32W, Handle, Rect, SetLastError, Size, TextOutW, native};
use deados_abi as abi;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawTextW(
    dc: Handle,
    text: *const u16,
    count: i32,
    rect: *mut Rect,
    format: u32,
) -> i32 {
    const SINGLE_LINE: u32 = 0x20;
    const NO_CLIP: u32 = 0x100;
    const CALC_RECT: u32 = 0x400;
    const NO_PREFIX: u32 = 0x800;
    const END_ELLIPSIS: u32 = 0x8000;
    const HIDE_PREFIX: u32 = 0x100000;
    const PREFIX_ONLY: u32 = 0x200000;
    const ADMITTED: u32 = 0x1
        | 0x2
        | 0x4
        | 0x8
        | SINGLE_LINE
        | NO_CLIP
        | CALC_RECT
        | NO_PREFIX
        | END_ELLIPSIS
        | HIDE_PREFIX
        | PREFIX_ONLY;
    // Other formatting contracts need their own layout implementation.
    if rect.is_null()
        || format & !ADMITTED != 0
        || format & SINGLE_LINE == 0
        || format & 3 == 3
        || format & 12 == 12
        || count < -1
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    let count = if count == -1 {
        let Some(units) = (unsafe { crate::process::units(text, 512) }) else {
            unsafe { SetLastError(87) };
            return 0;
        };
        units.len()
    } else {
        count as usize
    };
    if count > 512 || (text.is_null() && count != 0) {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut decoded = [0u16; 512];
    let mut underline = None;
    let (mut text, mut count) = if format & NO_PREFIX != 0 {
        (text, count)
    } else {
        let input = if count == 0 {
            &[][..]
        } else {
            unsafe { core::slice::from_raw_parts(text, count) }
        };
        let mut at = 0;
        let mut n = 0;
        while at < input.len() {
            if input[at] == 38 {
                at += 1;
                if at == input.len() {
                    break;
                }
                if input[at] != 38 {
                    underline = Some(n);
                }
            }
            decoded[n] = input[at];
            n += 1;
            at += 1;
        }
        (decoded.as_ptr(), n)
    };
    let mut size = Size::default();
    if unsafe { GetTextExtentPoint32W(dc, text, count as i32, &mut size) } == 0 {
        return 0;
    }
    let area = unsafe { rect.read() };
    if format & CALC_RECT != 0 {
        let (Some(right), Some(bottom)) = (
            area.left.checked_add(size.width),
            area.top.checked_add(size.height),
        ) else {
            unsafe { SetLastError(87) };
            return 0;
        };
        unsafe {
            rect.write(Rect {
                right,
                bottom,
                ..area
            })
        };
        return if count == 0 { 0 } else { size.height };
    }
    let width = i64::from(area.right) - i64::from(area.left);
    let mut shortened = [0u16; 512];
    if format & END_ELLIPSIS != 0 && i64::from(size.width) > width && count != 0 {
        let dots = [46u16; 3];
        let mut dot_extent = Size::default();
        if unsafe { GetTextExtentPoint32W(dc, dots.as_ptr(), 3, &mut dot_extent) } == 0 {
            return 0;
        }
        let input = unsafe { core::slice::from_raw_parts(text, count) };
        let mut prefix = 0usize;
        if width >= i64::from(dot_extent.width) {
            let mut lo = 0usize;
            let mut hi = count.min(509);
            while lo < hi {
                let mid = (lo + hi + 1) / 2;
                let mut extent = Size::default();
                if unsafe { GetTextExtentPoint32W(dc, text, mid as i32, &mut extent) } == 0 {
                    return 0;
                }
                if i64::from(extent.width) + i64::from(dot_extent.width) <= width {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            prefix = lo;
            if prefix > 0
                && prefix < count
                && (0xd800..=0xdbff).contains(&input[prefix - 1])
                && (0xdc00..=0xdfff).contains(&input[prefix])
            {
                prefix -= 1;
            }
        }
        shortened[..prefix].copy_from_slice(&input[..prefix]);
        shortened[prefix..prefix + 3].copy_from_slice(&dots);
        if underline.is_some_and(|at| at >= prefix) {
            underline = None;
        }
        text = shortened.as_ptr();
        count = prefix + 3;
        if unsafe { GetTextExtentPoint32W(dc, text, count as i32, &mut size) } == 0 {
            return 0;
        }
    }
    let height = i64::from(area.bottom) - i64::from(area.top);
    let x = i64::from(area.left)
        + match format & 3 {
            1 => (width - i64::from(size.width)) / 2,
            2 => width - i64::from(size.width),
            _ => 0,
        };
    let y = i64::from(area.top)
        + match format & 12 {
            4 => (height - i64::from(size.height)) / 2,
            8 => height - i64::from(size.height),
            _ => 0,
        };
    let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    let mut success = if format & PREFIX_ONLY != 0 {
        true
    } else if format & NO_CLIP != 0 {
        (unsafe { TextOutW(dc, x, y, text, count as i32) }) != 0
    } else if crate::bitmap::local(dc) {
        unsafe { crate::bitmap::ExtTextOutW(dc, x, y, 4, &area, text, count as u32, core::ptr::null()) != 0 }
    } else {
        let packet = abi::ClippedText {
            text: abi::Text {
                x,
                y,
                text: text as u64,
                units: count as u32,
                reserved: 0,
            },
            clip: area,
        };
        native(abi::TEXT_CLIPPED, dc as u64, (&raw const packet) as u64, 0) != u64::MAX
    };
    if success && format & HIDE_PREFIX == 0 {
        if let Some(index) = underline {
            let mut end = index + 1;
            if (0xd800..=0xdbff).contains(&decoded[index])
                && end < count
                && (0xdc00..=0xdfff).contains(&decoded[end])
            {
                end += 1;
            }
            let mut before = Size::default();
            let mut after = Size::default();
            let mut line = abi::TextDecoration::default();
            success = unsafe {
                GetTextExtentPoint32W(dc, text, index as i32, &mut before) != 0
                    && GetTextExtentPoint32W(dc, text, end as i32, &mut after) != 0
            } && native(abi::TEXT_DECORATION, dc as u64, (&raw mut line) as u64, 0) == 1;
            if success {
                let clip = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                let mut stroke = Rect {
                    left: clip(i64::from(x) + i64::from(before.width)),
                    right: clip(i64::from(x) + i64::from(after.width)),
                    top: clip(i64::from(y) + i64::from(line.underline)),
                    bottom: clip(
                        i64::from(y) + i64::from(line.underline) + i64::from(line.thickness),
                    ),
                };
                if format & NO_CLIP == 0 {
                    stroke.left = stroke.left.max(area.left);
                    stroke.top = stroke.top.max(area.top);
                    stroke.right = stroke.right.min(area.right);
                    stroke.bottom = stroke.bottom.min(area.bottom);
                }
                if stroke.left < stroke.right && stroke.top < stroke.bottom {
                    let brush = unsafe { CreateSolidBrush(line.color) };
                    success = brush != 0 && unsafe { FillRect(dc, &stroke, brush) } != 0;
                    if brush != 0 {
                        unsafe { DeleteObject(brush) };
                    }
                }
            }
        }
    }
    if success && count != 0 {
        // Vertical justification returns the distance from the input top to
        // the bottom of the drawn line, as DrawText specifies.
        i32::try_from(i64::from(y) - i64::from(area.top) + i64::from(size.height)).unwrap_or(0)
    } else {
        0
    }
}

#[repr(C)]
pub struct DrawTextParams {
    size: u32,
    tab_length: i32,
    left: i32,
    right: i32,
    drawn: u32,
}
const _: () = {
    assert!(size_of::<DrawTextParams>() == 20);
    assert!(core::mem::offset_of!(DrawTextParams, drawn) == 16);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawTextExW(
    dc: Handle,
    text: *mut u16,
    count: i32,
    rect: *mut Rect,
    format: u32,
    params: *mut DrawTextParams,
) -> i32 {
    let Some(p) = (unsafe { params.as_mut() }) else {
        return unsafe { DrawTextW(dc, text, count, rect, format) };
    };
    if p.size != size_of::<DrawTextParams>() as u32 || rect.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut area = unsafe { rect.read() };
    area.left = area.left.saturating_add(p.left);
    area.right = area.right.saturating_sub(p.right);
    let result = unsafe { DrawTextW(dc, text, count, &mut area, format) };
    if result != 0 {
        p.drawn = if count < 0 {
            (unsafe { crate::lstrlenW(text) }) as u32
        } else {
            count as u32
        };
        if format & 0x400 != 0 {
            area.left = area.left.saturating_sub(p.left);
            area.right = area.right.saturating_add(p.right);
            unsafe { rect.write(area) }
        }
    }
    result
}
