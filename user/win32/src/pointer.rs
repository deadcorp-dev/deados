//! USER cursor selection, bounded shared images and client mouse tracking.
use crate::*;
const SYSTEM: Handle = 0x62000000;
const PRIVATE: Handle = 0x63000000;
const ARROW: Handle = SYSTEM + 32512;
static mut ACTIVE: Handle = ARROW;
static mut NEXT: Handle = PRIVATE;
static mut CURSORS: [Option<(Handle, abi::CursorGlyph)>; 16] = [None; 16];
static mut SHARED: [(Handle, Handle); 16] = [(0, 0); 16];

fn fail<T: Default>(error: u32) -> T {
    unsafe { SetLastError(error) };
    T::default()
}
fn system_cursor(id: usize) -> bool {
    matches!(id, 32512 | 32513 | 32515 | 32642..=32645)
}
pub(super) unsafe fn create(x: u32, y: u32, pixels: &abi::CaptionIcon) -> Handle {
    if x >= 16 || y >= 16 {
        return fail(87);
    }
    let mut glyph = abi::CursorGlyph {
        hot_x: x as u16,
        hot_y: y as u16,
        ..Default::default()
    };
    for (i, p) in pixels.iter().enumerate() {
        let bit = 1 << (i % 16);
        match *p {
            0x80000000 => continue,
            0xffffff => glyph.white[i / 16] |= bit,
            0 => {}
            _ => return fail(50),
        }
        glyph.opaque[i / 16] |= bit;
    }
    unsafe {
        for i in 0..16 {
            if CURSORS[i].is_none() && NEXT < PRIVATE + 0x1000000 {
                let h = NEXT;
                NEXT += 1;
                crate::queue::LOCAL_USER.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                CURSORS[i] = Some((h, glyph));
                return h;
            }
        }
    }
    fail(8)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyCursor(cursor: Handle) -> i32 {
    unsafe {
        if cursor == ACTIVE {
            return fail(170);
        }
        for i in 0..16 {
            if CURSORS[i].is_some_and(|(h, _)| h == cursor) {
                CURSORS[i] = None;
                crate::queue::LOCAL_USER.fetch_sub(1, core::sync::atomic::Ordering::Relaxed);
                return 1;
            }
        }
    }
    fail(1402)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCursor(cursor: Handle) -> Handle {
    let mut custom = None;
    let id = if cursor == 0 {
        0
    } else if cursor >= SYSTEM && system_cursor(cursor - SYSTEM) {
        cursor - SYSTEM
    } else {
        for i in 0..16 {
            if let Some((h, g)) = unsafe { CURSORS[i] } {
                if cursor == h {
                    custom = Some(g);
                    break;
                }
            }
        }
        if custom.is_none() {
            return fail(1402);
        }
        1
    };
    let p = custom
        .as_ref()
        .map_or(0, |g| g as *const abi::CursorGlyph as u64);
    if native(abi::CURSOR_SHAPE, id as u64, p, 0) != 1 {
        return fail(50);
    }
    unsafe {
        let old = ACTIVE;
        ACTIVE = cursor;
        old
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShowCursor(show: i32) -> i32 {
    native(abi::CURSOR_COUNT, u64::from(show != 0), 0, 0) as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCursorPos(x: i32, y: i32) -> i32 {
    i32::from(native(abi::CURSOR_MOVE, x as u32 as u64, y as u32 as u64, 0) == 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TrackMouseEvent(event: *mut deados_bindings::MouseTracking) -> i32 {
    let Some(e) = (unsafe { event.as_mut() }) else {
        return fail(87);
    };
    if e.size as usize != size_of::<deados_bindings::MouseTracking>() {
        return fail(87);
    }
    if e.flags != 0x40000000 && e.flags & !0x80000003 != 0 {
        return fail(50);
    }
    let Ok(window) = u32::try_from(e.window as usize) else {
        return fail(1400);
    };
    let mut request = [window, e.flags, e.hover_time];
    if native(abi::MOUSE_TRACKING, (&raw mut request) as u64, 0, 0) != 1 {
        return fail(1400);
    }
    if e.flags == 0x40000000 {
        e.window = request[0] as _;
        e.flags = request[1];
        e.hover_time = request[2];
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlashWindowEx(info: *const deados_bindings::FlashWindowInfo) -> i32 {
    let Some(e) = (unsafe { info.as_ref() }) else {
        return fail(87);
    };
    if e.size as usize != size_of::<deados_bindings::FlashWindowInfo>() {
        return fail(87);
    }
    if !matches!(e.flags, 0 | 1 | 5 | 13) {
        return fail(50);
    }
    let Ok(window) = u32::try_from(e.window as usize) else {
        return fail(1400);
    };
    let request = [window, e.flags, e.count, e.timeout];
    match native(abi::FLASH_CAPTION, (&raw const request) as u64, 0, 0) {
        0 => 0,
        1 => 1,
        _ => fail(1400),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadCursorW(instance: Handle, name: *const u16) -> Handle {
    unsafe { LoadImageW(instance, name, 2, 0, 0, 0x8040) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadIconW(instance: Handle, name: *const u16) -> Handle {
    unsafe { LoadImageW(instance, name, 1, 0, 0, 0x8040) }
}
pub(super) unsafe fn shared_icon(handle: Handle) -> bool {
    (0..16).any(|i| unsafe { SHARED[i].1 == handle })
}
pub(crate) fn application() -> abi::CaptionIcon {
    let mut p = [0x80000000; 256];
    for y in 1..15 {
        for x in 0..16 {
            p[y * 16 + x] = match (x, y) {
                (0 | 15, _) | (_, 1 | 14) => 0x202020,
                (12..=13, 3..=4) => 0xffffff,
                (_, 2..=5) => 0x16458b,
                (_, 6) => 0x707070,
                (2..=9, 8 | 10 | 12) => 0x949494,
                _ => 0xfafafa,
            };
        }
    }
    p
}
unsafe fn resource(
    instance: Handle,
    name: *const u16,
    kind: usize,
) -> Option<(Handle, *const u8, usize)> {
    unsafe {
        let r = FindResourceW(instance, name, kind as _);
        if r == 0 {
            return None;
        }
        let size = SizeofResource(instance, r) as usize;
        let p = LoadResource(instance, r);
        if p == 0 || size == 0 {
            return None;
        }
        Some((r, p as _, size))
    }
}
unsafe fn icon_resource(instance: Handle, name: *const u16) -> Option<(Handle, abi::CaptionIcon)> {
    let (key, p, size) = unsafe { resource(instance, name, 14) }?;
    if size < 6 || size > 65536 {
        return None;
    }
    let data = unsafe { core::slice::from_raw_parts(p, size) };
    if data[..4] != [0, 0, 1, 0] {
        return None;
    }
    let n = u16::from_le_bytes([data[4], data[5]]) as usize;
    let mut best = None;
    let mut depth = 0;
    for row in data.get(6..6 + n * 14)?.chunks_exact(14) {
        if row[..2] != [16, 16] {
            continue;
        }
        let id = u16::from_le_bytes([row[12], row[13]]) as usize;
        let (_, bits, len) = unsafe { resource(instance, id as _, 3) }?;
        if (40..=1392).contains(&len) {
            let dib = unsafe { core::slice::from_raw_parts(bits, len) };
            let bpp = u16::from_le_bytes([dib[14], dib[15]]);
            if bpp > depth
                && let Some(pixels) = icon::parse(dib)
            {
                best = Some((key, pixels));
                depth = bpp;
                if depth == 32 {
                    break;
                }
            }
        }
    }
    best
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadImageW(
    instance: Handle,
    name: *const u16,
    kind: u32,
    width: i32,
    height: i32,
    flags: u32,
) -> Handle {
    if kind == 0 && instance != 0 && flags == 0 && width == 0 && height == 0 {
        let Some((_, p, size)) = (unsafe { resource(instance, name, 2) }) else {
            return fail(1814);
        };
        if size > isize::MAX as usize {
            return fail(13);
        }
        // LoadResource returns the validated, mapped resource in this runtime.
        return bitmap::resource_bitmap(unsafe { core::slice::from_raw_parts(p, size) });
    }
    if flags & !0x8040 != 0 || !matches!(width, 0 | 16) || !matches!(height, 0 | 16) {
        return fail(50);
    }
    let shared = flags & 0x8000 != 0;
    if instance == 0 && !shared {
        return fail(1814);
    }
    if kind == 2 {
        if instance == 0 && system_cursor(name.addr()) {
            return SYSTEM + name.addr();
        }
        return fail(1814);
    }
    if kind != 1 {
        return fail(50);
    }
    let (key, pixels) = if instance == 0 {
        if name.addr() != 32512 {
            return fail(1814);
        }
        (SYSTEM, application())
    } else {
        let Some(image) = (unsafe { icon_resource(instance, name) }) else {
            return fail(1814);
        };
        image
    };
    if !shared {
        return unsafe { icon::insert(pixels) };
    }
    unsafe {
        for i in 0..16 {
            let (id, handle) = SHARED[i];
            if id == key {
                if icon::same(handle, &pixels) {
                    return handle;
                }
            }
            if handle == 0 {
                let h = icon::insert(pixels);
                if h != 0 {
                    SHARED[i] = (key, h);
                }
                return h;
            }
        }
    }
    fail(8)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipCursor(out: *mut crate::Rect) -> i32 {
    if out.is_null() {
        unsafe { crate::SetLastError(87) };
        return 0;
    }
    unsafe {
        out.write(crate::Rect {
            left: 0,
            top: 0,
            right: crate::GetSystemMetrics(0),
            bottom: crate::GetSystemMetrics(1),
        })
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ClipCursor(bounds: *const crate::Rect) -> i32 {
    // The pointer is always constrained to the single desktop.
    if bounds.is_null() {
        return 1;
    }
    unsafe { crate::SetLastError(50) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateCursor(
    _: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    and: *const u8,
    xor: *const u8,
) -> Handle {
    if and.is_null() || xor.is_null() {
        return fail(87);
    }
    if width != 16 || height != 16 {
        return fail(50);
    }
    let mut pixels = [0; 256];
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let bit = 128 >> (i % 8);
        let mask = unsafe { and.add(i / 8).read() } & bit;
        let color = unsafe { xor.add(i / 8).read() } & bit;
        *pixel = match (mask != 0, color != 0) {
            (true, true) => return fail(50),
            (true, false) => 0x80000000,
            (false, true) => 0xffffff,
            _ => 0,
        };
    }
    unsafe { create(x as u32, y as u32, &pixels) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlashWindow(window: Handle, invert: i32) -> i32 {
    let info = deados_bindings::FlashWindowInfo {
        size: size_of::<deados_bindings::FlashWindowInfo>() as u32,
        window: window as _,
        flags: u32::from(invert != 0),
        count: 1,
        timeout: 0,
    };
    unsafe { FlashWindowEx(&info) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadBitmapW(instance: Handle, name: *const u16) -> Handle {
    unsafe { LoadImageW(instance, name, 0, 0, 0, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn _TrackMouseEvent(event: *mut deados_bindings::MouseTracking) -> i32 {
    unsafe { TrackMouseEvent(event) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCursor() -> Handle {
    unsafe { ACTIVE }
}

#[repr(C)]
pub struct CursorInfo {
    size: u32,
    flags: u32,
    cursor: Handle,
    position: Point,
}
const _: () = {
    assert!(size_of::<CursorInfo>() == 16 + size_of::<Handle>());
    assert!(core::mem::offset_of!(CursorInfo, position) == 8 + size_of::<Handle>());
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCursorInfo(info: *mut CursorInfo) -> i32 {
    if info.is_null() || unsafe { (*info).size } as usize != size_of::<CursorInfo>() {
        return fail(87);
    }
    let mut point = Point { x: 0, y: 0 };
    let shape = native(abi::CURSOR_POSITION, (&raw mut point) as u64, 1, 0) as usize;
    let cursor = match shape {
        0 => 0,
        1 => return fail(50),
        id if system_cursor(id) => SYSTEM + id,
        _ => return fail(998),
    };
    unsafe {
        info.write(CursorInfo {
            size: size_of::<CursorInfo>() as u32,
            flags: u32::from(cursor != 0),
            cursor,
            position: point,
        })
    }
    1
}
