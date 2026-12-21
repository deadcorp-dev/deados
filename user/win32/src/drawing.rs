//! USER drawing and GDI pixel operations on live window DCs.
use crate::*;

pub(super) fn coordinates(x: i32, y: i32) -> u64 {
    u64::from(x as u32) | ((y as u64) << 32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPixel(dc: Handle, x: i32, y: i32) -> u32 {
    let (x, y) = bitmap::mapping(dc).device(x, y);
    if bitmap::local(dc) {
        return bitmap::pixel(dc, x, y, None);
    }
    native(abi::READ_PIXEL, dc as u64, coordinates(x, y), 0) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPixel(dc: Handle, x: i32, y: i32, color: u32) -> u32 {
    let (x, y) = bitmap::mapping(dc).device(x, y);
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
    let Some(rect) = (unsafe { rect.as_ref() }) else { return 0 };
    if bitmap::local(dc) {
        return bitmap::focus_rect(dc, *rect);
    }
    let area = bitmap::mapping(dc).rect(*rect);
    i32::from(native(abi::FOCUS_RECT, dc as u64, (&raw const area) as u64, 0) == 1)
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtTextOutA(
    dc: Handle,
    x: i32,
    y: i32,
    options: u32,
    rect: *const Rect,
    text: *const u8,
    count: u32,
    spacing: *const i32,
) -> i32 {
    let mut wide = [0; 512];
    if count > 512 || unsafe { decode(text, count as i32, &mut wide) }.is_none() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { ExtTextOutW(dc, x, y, options, rect, wide.as_ptr(), count, spacing) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TextOutA(
    dc: Handle,
    x: i32,
    y: i32,
    text: *const u8,
    count: i32,
) -> i32 {
    let mut wide = [0; 512];
    if count < 0 || unsafe { decode(text, count, &mut wide) }.is_none() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { TextOutW(dc, x, y, wide.as_ptr(), count) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextExtentExPointA(
    dc: Handle,
    text: *const u8,
    count: i32,
    max: i32,
    fit: *mut i32,
    advances: *mut i32,
    out: *mut Size,
) -> i32 {
    let mut wide = [0; 512];
    if count < 0 || out.is_null() || unsafe { decode(text, count, &mut wide) }.is_none() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { GetTextExtentExPointW(dc, wide.as_ptr(), count, max, fit, advances, out) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextExtentExPointW(
    dc: Handle,
    text: *const u16,
    count: i32,
    max: i32,
    fit: *mut i32,
    advances: *mut i32,
    out: *mut Size,
) -> i32 {
    if count < 0 || out.is_null() || (count > 0 && text.is_null()) {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut size = Size {
        width: 0,
        height: 0,
    };
    if unsafe { GetTextExtentPoint32W(dc, text, count, &mut size) } == 0 {
        return 0;
    }
    if !fit.is_null() || !advances.is_null() {
        let mut n = 0;
        for i in 1..=count {
            let mut prefix = Size {
                width: 0,
                height: 0,
            };
            if unsafe { GetTextExtentPoint32W(dc, text, i, &mut prefix) } == 0 {
                return 0;
            }
            if prefix.width <= max {
                n = i
            }
            if !advances.is_null() {
                unsafe { advances.add(i as usize - 1).write(prefix.width) }
            }
        }
        if !fit.is_null() {
            unsafe { fit.write(n) }
        }
    }
    unsafe { out.write(size) }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawEdge(dc: Handle, rect: *mut Rect, edge: u32, flags: u32) -> i32 {
    if rect.is_null() || edge & !15 != 0 || edge & 3 == 3 || edge & 12 == 12 {
        unsafe { SetLastError(87) };
        return 0;
    }
    if flags & !0x280f != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let mut r = unsafe { rect.read() };
    let paint =
        |area: Rect, color: i32| unsafe { FillRect(dc, &area, GetSysColorBrush(color)) != 0 };
    for (mask, upper, lower) in [(1, 20, 21), (2, 16, 20), (4, 22, 16), (8, 21, 22)] {
        if edge & mask == 0 || r.left >= r.right || r.top >= r.bottom {
            continue;
        }
        if flags & 2 != 0 {
            if !paint(
                Rect {
                    bottom: r.top + 1,
                    ..r
                },
                upper,
            ) {
                return 0;
            }
            r.top += 1
        }
        if flags & 8 != 0 && r.bottom > r.top {
            if !paint(
                Rect {
                    top: r.bottom - 1,
                    ..r
                },
                lower,
            ) {
                return 0;
            }
            r.bottom -= 1
        }
        if flags & 1 != 0 {
            if r.bottom > r.top
                && !paint(
                    Rect {
                        right: r.left + 1,
                        ..r
                    },
                    upper,
                )
            {
                return 0;
            }
            r.left += 1
        }
        if flags & 4 != 0 && r.right > r.left {
            if r.bottom > r.top
                && !paint(
                    Rect {
                        left: r.right - 1,
                        ..r
                    },
                    lower,
                )
            {
                return 0;
            }
            r.right -= 1
        }
    }
    if flags & 0x800 != 0 && !paint(r, 15) {
        return 0;
    }
    if flags & 0x2000 != 0 {
        unsafe { rect.write(r) }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawFrameControl(
    dc: Handle,
    rect: *mut Rect,
    kind: u32,
    state: u32,
) -> i32 {
    // DFC_BUTTON / DFCS_BUTTONPUSH.
    if kind != 4 || state & 0xff != 0x10 || state & !0x2610 != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let edge = if state & 0x600 == 0 { 5 } else { 10 };
    unsafe { DrawEdge(dc, rect, edge, 0x80f | (state & 0x2000)) }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct Vertex {
    x: i32,
    y: i32,
    r: u16,
    g: u16,
    b: u16,
    alpha: u16,
}
const _: () = assert!(size_of::<Vertex>() == 16 && core::mem::offset_of!(Vertex, r) == 8);
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GradientFill(
    dc: Handle,
    vertices: *const Vertex,
    count: u32,
    mesh: *const [u32; 2],
    rects: u32,
    mode: u32,
) -> i32 {
    if mode > 1 {
        unsafe { SetLastError(50) };
        return 0;
    }
    if vertices.is_null()
        || mesh.is_null()
        || rects == 0
        || count < 2
        || count > 65536
        || rects > 65536
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    for i in 0..rects as usize {
        let [a, b] = unsafe { mesh.add(i).read_unaligned() };
        if a >= count || b >= count {
            unsafe { SetLastError(87) };
            return 0;
        }
        let a = unsafe { vertices.add(a as usize).read_unaligned() };
        let b = unsafe { vertices.add(b as usize).read_unaligned() };
        let length = if mode == 0 {
            b.x.saturating_sub(a.x)
        } else {
            b.y.saturating_sub(a.y)
        };
        if b.x <= a.x || b.y <= a.y || length > 32768 {
            unsafe { SetLastError(87) };
            return 0;
        }
        for n in 0..length {
            let channel = |start: u16, end: u16| {
                ((start as u32 * (length - n) as u32 + end as u32 * n as u32) / length as u32) >> 8
            };
            let color = channel(a.r, b.r) | (channel(a.g, b.g) << 8) | (channel(a.b, b.b) << 16);
            let r = if mode == 0 {
                Rect {
                    left: a.x + n,
                    right: a.x + n + 1,
                    top: a.y,
                    bottom: b.y,
                }
            } else {
                Rect {
                    left: a.x,
                    right: b.x,
                    top: a.y + n,
                    bottom: a.y + n + 1,
                }
            };
            unsafe {
                let brush = CreateSolidBrush(color);
                if brush == 0 {
                    return 0;
                }
                let drawn = FillRect(dc, &r, brush);
                DeleteObject(brush);
                if drawn == 0 {
                    return 0;
                }
            }
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextExtentPointA(
    dc: Handle, text: *const u8, count: i32, size: *mut Size,
) -> i32 {
    unsafe { GetTextExtentPoint32A(dc, text, count, size) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextExtentPointW(
    dc: Handle, text: *const u16, count: i32, size: *mut Size,
) -> i32 {
    unsafe { GetTextExtentPoint32W(dc, text, count, size) }
}

fn draw_error(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetSysColors(
    count: i32,
    indices: *const i32,
    values: *const u32,
) -> i32 {
    // The session palette is immutable and shared with the compositor.
    if count < 0 || (count != 0 && (indices.is_null() || values.is_null())) {
        return draw_error(87);
    }
    if count == 0 {
        return 1;
    }
    draw_error(50)
}
unsafe fn tabbed(
    dc: Handle,
    x: i32,
    y: i32,
    text: *const u16,
    count: i32,
    n: i32,
    tabs: *const i32,
    origin: i32,
    draw: bool,
) -> u32 {
    if !(0..=512).contains(&count)
        || !(0..=512).contains(&n)
        || (n > 0 && tabs.is_null())
        || (count > 0 && text.is_null())
    {
        return draw_error(87) as u32;
    }
    if count == 0 {
        return 0;
    }
    let mut metrics = unsafe { core::mem::zeroed() };
    if unsafe { GetTextMetricsW(dc, &mut metrics) } == 0 {
        return 0;
    }
    let interval = if n == 1 {
        unsafe { tabs.read() }
    } else {
        metrics.average_width.saturating_mul(8)
    };
    if interval <= 0 {
        return draw_error(50) as u32;
    }
    let stops = if n > 1 {
        unsafe { core::slice::from_raw_parts(tabs, n as usize) }
    } else {
        &[]
    };
    if stops.iter().any(|&v| v < 0) {
        return draw_error(50) as u32;
    }
    let units = unsafe { core::slice::from_raw_parts(text, count as usize) };
    let mut pos = i64::from(x) - i64::from(origin);
    for (i, word) in units.split(|&v| v == 9).enumerate() {
        if i > 0 {
            let step = i64::from(interval);
            pos = stops
                .iter()
                .map(|&s| i64::from(s))
                .find(|&s| s > pos)
                .unwrap_or_else(|| (pos.div_euclid(step) + 1) * step);
        }
        if word.is_empty() {
            continue;
        }
        let mut size = Size::default();
        let Ok(left) = i32::try_from(pos + i64::from(origin)) else {
            return draw_error(87) as u32;
        };
        unsafe {
            if GetTextExtentPoint32W(dc, word.as_ptr(), word.len() as i32, &mut size) == 0
                || draw && TextOutW(dc, left, y, word.as_ptr(), word.len() as i32) == 0
            {
                return 0;
            }
        }
        pos += i64::from(size.width);
    }
    (metrics.height as u32) << 16 | ((pos + i64::from(origin) - i64::from(x)) as u16 as u32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TabbedTextOutW(
    dc: Handle,
    x: i32,
    y: i32,
    text: *const u16,
    count: i32,
    n: i32,
    tabs: *const i32,
    origin: i32,
) -> i32 {
    unsafe { tabbed(dc, x, y, text, count, n, tabs, origin, true) as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTabbedTextExtentW(
    dc: Handle,
    text: *const u16,
    count: i32,
    n: i32,
    tabs: *const i32,
) -> u32 {
    unsafe { tabbed(dc, 0, 0, text, count, n, tabs, 0, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TabbedTextOutA(
    dc: Handle,
    x: i32,
    y: i32,
    text: *const u8,
    count: i32,
    n: i32,
    tabs: *const i32,
    origin: i32,
) -> i32 {
    let mut wide = [0; 512];
    let Some(count) = (unsafe { decode(text, count, &mut wide) }) else {
        return draw_error(87);
    };
    unsafe { TabbedTextOutW(dc, x, y, wide.as_ptr(), count, n, tabs, origin) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTabbedTextExtentA(
    dc: Handle,
    text: *const u8,
    count: i32,
    n: i32,
    tabs: *const i32,
) -> u32 {
    let mut wide = [0; 512];
    let Some(count) = (unsafe { decode(text, count, &mut wide) }) else {
        return draw_error(87) as u32;
    };
    unsafe { GetTabbedTextExtentW(dc, wide.as_ptr(), count, n, tabs) }
}
pub type DrawProc = unsafe extern "system" fn(Handle, isize, usize, i32, i32) -> i32;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawStateW(
    dc: Handle,
    _brush: Handle,
    callback: Option<DrawProc>,
    data: isize,
    param: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    flags: u32,
) -> i32 {
    if flags & !15 != 0 {
        return draw_error(50);
    }
    unsafe {
        match flags {
            0 => {
                let Some(proc) = callback else {
                    return draw_error(87);
                };
                if x != 0 || y != 0 {
                    return draw_error(50);
                }
                proc(dc, data, param, w, h)
            }
            1 | 2 => {
                if data == 0 || param > 512 {
                    return draw_error(87);
                }
                let text = data as *const u16;
                let count = if param == 0 { -1 } else { param as i32 };
                let format = 0x20 | if flags == 1 { 0x800 } else { 0 };
                let mut rect = Rect {
                    left: x,
                    top: y,
                    right: x.saturating_add(w),
                    bottom: y.saturating_add(h),
                };
                if w == 0 || h == 0 {
                    let mut measured = Rect::default();
                    if DrawTextW(dc, text, count, &mut measured, format | 0x400) == 0 {
                        return 0;
                    }
                    if w == 0 {
                        rect.right = x.saturating_add(measured.right)
                    }
                    if h == 0 {
                        rect.bottom = y.saturating_add(measured.bottom)
                    }
                }
                i32::from(DrawTextW(dc, text, count, &mut rect, format) != 0)
            }
            3 => DrawIconEx(dc, x, y, data as Handle, w, h, 0, 0, 3),
            4 => {
                let mut bitmap: deados_bindings::Bitmap = core::mem::zeroed();
                if GetObjectW(
                    data as Handle,
                    size_of::<deados_bindings::Bitmap>() as i32,
                    (&raw mut bitmap).cast(),
                ) == 0
                {
                    return 0;
                }
                let source = CreateCompatibleDC(dc);
                if source == 0 {
                    return 0;
                }
                let old = SelectObject(source, data as Handle);
                let ok = if old != 0 && old != Handle::MAX {
                    let result = BitBlt(
                        dc,
                        x,
                        y,
                        if w != 0 { w } else { bitmap.width },
                        if h != 0 { h } else { bitmap.height },
                        source,
                        0,
                        0,
                        0xcc0020,
                    );
                    SelectObject(source, old);
                    result
                } else {
                    0
                };
                DeleteDC(source);
                ok
            }
            _ => draw_error(87),
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawStateA(
    dc: Handle,
    brush: Handle,
    callback: Option<DrawProc>,
    data: isize,
    param: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    flags: u32,
) -> i32 {
    if !matches!(flags & 15, 1 | 2) {
        return unsafe { DrawStateW(dc, brush, callback, data, param, x, y, w, h, flags) };
    }
    if data == 0 || param > 512 {
        return draw_error(87);
    }
    let mut wide = [0; 513];
    let mut decoded = [0; 512];
    let Some(count) = (unsafe {
        decode(
            data as *const u8,
            if param == 0 { -1 } else { param as i32 },
            &mut decoded,
        )
    }) else {
        return draw_error(87);
    };
    wide[..512].copy_from_slice(&decoded);
    unsafe {
        DrawStateW(
            dc,
            brush,
            callback,
            wide.as_ptr() as isize,
            count as usize,
            x,
            y,
            w,
            h,
            flags,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InvertRect(dc: Handle, rect: *const Rect) -> i32 {
    if rect.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let r = unsafe { rect.read() };
    let mut clip = Rect::default();
    if unsafe { bitmap::GetClipBox(dc, &mut clip) } == 0 {
        return 0;
    }
    for y in r.top.max(clip.top)..r.bottom.min(clip.bottom) {
        for x in r.left.max(clip.left)..r.right.min(clip.right) {
            let c = unsafe { GetPixel(dc, x, y) };
            if c != u32::MAX && unsafe { SetPixel(dc, x, y, c ^ 0xffffff) } == u32::MAX {
                return 0;
            }
        }
    }
    1
}
// Only the current backing surface is available. Full-content rendering
// of scrolled or occluded content is outside this provider.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PrintWindow(window: Handle, dest: Handle, flags: u32) -> i32 {
    if flags & !1 != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    if window == 0 || dest == 0 {
        unsafe { SetLastError(6) };
        return 0;
    }
    unsafe {
        let mut r = Rect::default();
        let ok = if flags == 1 {
            GetClientRect(window, &mut r)
        } else {
            GetWindowRect(window, &mut r)
        };
        if ok == 0 {
            return 0;
        }
        let src = if flags == 1 {
            GetDC(window)
        } else {
            crate::queue::GetWindowDC(window)
        };
        if src == 0 {
            return 0;
        }
        let result = bitmap::BitBlt(
            dest,
            0,
            0,
            r.right.saturating_sub(r.left),
            r.bottom.saturating_sub(r.top),
            src,
            0,
            0,
            0xcc0020,
        );
        let error = GetLastError();
        ReleaseDC(window, src);
        if result == 0 {
            SetLastError(error)
        }
        result
    }
}
