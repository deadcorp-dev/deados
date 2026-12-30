//! Rectangles, the session's single display and USER coordinate conversion.
use crate::*;
use deados_bindings::{MonitorInfo, MonitorInfoExA, MonitorInfoExW};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetRect(
    rect: *mut Rect,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    if rect.is_null() {
        return 0;
    }
    unsafe {
        rect.write(Rect {
            left,
            top,
            right,
            bottom,
        })
    };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopyRect(output: *mut Rect, source: *const Rect) -> i32 {
    if output.is_null() || source.is_null() {
        return 0;
    }
    unsafe { output.write(source.read()) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EqualRect(first: *const Rect, second: *const Rect) -> i32 {
    let (Some(a), Some(b)) = (unsafe { first.as_ref() }, unsafe { second.as_ref() }) else {
        return 0;
    };
    i32::from((a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OffsetRect(rect: *mut Rect, x: i32, y: i32) -> i32 {
    let Some(r) = (unsafe { rect.as_mut() }) else {
        return 0;
    };
    r.left = r.left.wrapping_add(x);
    r.right = r.right.wrapping_add(x);
    r.top = r.top.wrapping_add(y);
    r.bottom = r.bottom.wrapping_add(y);
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InflateRect(rect: *mut Rect, x: i32, y: i32) -> i32 {
    let Some(r) = (unsafe { rect.as_mut() }) else {
        return 0;
    };
    r.left = r.left.wrapping_sub(x);
    r.right = r.right.wrapping_add(x);
    r.top = r.top.wrapping_sub(y);
    r.bottom = r.bottom.wrapping_add(y);
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PtInRect(rect: *const Rect, point: Point) -> i32 {
    let Some(r) = (unsafe { rect.as_ref() }) else {
        return 0;
    };
    i32::from((r.left..r.right).contains(&point.x) && (r.top..r.bottom).contains(&point.y))
}

// HMONITOR is opaque. Mode changes preserve the identity of DISPLAY1.
pub(super) const PRIMARY: Handle = 0x10001;
pub(super) fn appearance() -> abi::Appearance {
    abi::Appearance::from_id(native(abi::SCREEN, abi::SCREEN_APPEARANCE, 0, 0)).unwrap_or_default()
}
pub(super) fn modern() -> bool {
    appearance().modern()
}
pub(super) fn work_height(height: i32) -> i32 {
    (height - abi::taskbar_height(modern())).max(0)
}
pub(super) fn screen() -> Option<Rect> {
    let dims = native(abi::SCREEN, 0, 0, 0);
    let (right, bottom) = (dims as i32, (dims >> 32) as i32);
    (right > 0 && bottom > 0).then_some(Rect {
        left: 0,
        top: 0,
        right,
        bottom,
    })
}
fn select(intersects: bool, flags: u32) -> Handle {
    match flags {
        0 if !intersects => 0,
        0..=2 => PRIMARY,
        _ => {
            unsafe { SetLastError(87) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MonitorFromPoint(point: Point, flags: u32) -> Handle {
    let Some(r) = screen() else { return 0 };
    select(unsafe { PtInRect(&r, point) } != 0, flags)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MonitorFromRect(rect: *const Rect, flags: u32) -> Handle {
    let (Some(r), Some(s)) = (unsafe { rect.as_ref() }, screen()) else {
        return 0;
    };
    select(
        r.left.max(0) < r.right.min(s.right) && r.top.max(0) < r.bottom.min(s.bottom),
        flags,
    )
}
fn geometry(window: Handle) -> Option<abi::WindowGeometry> {
    let mut data = abi::WindowGeometry::default();
    if window == update::DESKTOP {
        data.bounds = screen()?;
        data.client = data.bounds;
        data.enabled = 1;
        return Some(data);
    }
    if native(
        abi::WINDOW_GEOMETRY,
        window as u64,
        (&raw mut data) as u64,
        0,
    ) != 1
    {
        unsafe { SetLastError(1400) };
        return None;
    }
    Some(data)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MonitorFromWindow(window: Handle, flags: u32) -> Handle {
    let Some(data) = geometry(window) else {
        return select(false, flags);
    };
    unsafe { MonitorFromRect(&data.bounds, flags) }
}
unsafe fn monitor_info(monitor: Handle, info: *mut MonitorInfo, extended: usize) -> i32 {
    let Some(s) = screen().filter(|_| monitor == PRIMARY) else {
        unsafe { SetLastError(1461) };
        return 0;
    };
    if info.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let size = unsafe { (*info).size } as usize;
    if size != size_of::<MonitorInfo>() && size != extended {
        unsafe { SetLastError(87) };
        return 0;
    }
    let r = deados_bindings::Rect {
        left: 0,
        top: 0,
        right: s.right,
        bottom: s.bottom,
    };
    let base = MonitorInfo {
        size: size as u32,
        monitor: r,
        work: deados_bindings::Rect {
            bottom: work_height(r.bottom),
            ..r
        },
        flags: 1,
    };
    unsafe { info.write(base) };
    if size == extended {
        let device = b"\\\\.\\DISPLAY1\0";
        if extended == size_of::<MonitorInfoExW>() {
            unsafe {
                (&mut (*info.cast::<MonitorInfoExW>()).device)[..13]
                    .copy_from_slice(&wide::<13>("\\\\.\\DISPLAY1\0"))
            }
        } else {
            unsafe { (&mut (*info.cast::<MonitorInfoExA>()).device)[..13].copy_from_slice(device) }
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMonitorInfoW(
    monitor: Handle,
    info: *mut deados_bindings::MonitorInfo,
) -> i32 {
    unsafe { monitor_info(monitor, info, size_of::<MonitorInfoExW>()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMonitorInfoA(
    monitor: Handle,
    info: *mut deados_bindings::MonitorInfo,
) -> i32 {
    unsafe { monitor_info(monitor, info, size_of::<MonitorInfoExA>()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWindow(window: Handle) -> i32 {
    i32::from(window != 0 && window_query::query(window).is_some())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWindowUnicode(window: Handle) -> i32 {
    unsafe { i32::from(IsWindow(window) != 0 && !ansi_window(window)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWindowEnabled(window: Handle) -> i32 {
    i32::from(geometry(window).is_some_and(|g| g.enabled != 0))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetParent(window: Handle) -> Handle {
    let Some(g) = geometry(window) else { return 0 };
    if g.popup != 0 && g.parent == 0 {
        g.owner as Handle
    } else {
        g.parent as Handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAncestor(window: Handle, flags: u32) -> Handle {
    let mut id = window;
    if !(1..=3).contains(&flags) {
        unsafe { SetLastError(87) };
        return 0;
    }
    loop {
        let Some(g) = geometry(id) else { return 0 };
        if flags == 1 {
            // GA_PARENT includes the desktop, unlike GW_OWNER.
            if g.parent != 0 || id == update::DESKTOP {
                return g.parent as Handle;
            }
            // No separately addressable message-only root yet.
            if unsafe { window_record(id) }.is_some_and(|w| w.parent == Handle::MAX - 2) {
                return 0;
            }
            return update::DESKTOP;
        }
        if g.parent != 0 {
            id = g.parent as Handle
        } else if flags == 3 && g.popup != 0 && g.owner != 0 {
            id = g.owner as Handle
        } else {
            return id;
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsChild(parent: Handle, child: Handle) -> i32 {
    if parent == 0 {
        return 0;
    }
    let mut id = child;
    while let Some(g) = geometry(id) {
        if g.parent == 0 {
            break;
        }
        id = g.parent as Handle;
        if id == parent {
            return 1;
        }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChildWindowFromPoint(parent: Handle, point: Point) -> Handle {
    unsafe { ChildWindowFromPointEx(parent, point, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChildWindowFromPointEx(
    parent: Handle,
    point: Point,
    flags: u32,
) -> Handle {
    if flags > 7 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let packed = point.x as u32 as u64 | ((point.y as u64) << 32);
    match native(abi::CHILD_AT_POINT, parent as u64, packed, flags as u64) {
        u64::MAX => {
            unsafe { SetLastError(1400) };
            0
        }
        id => id as Handle,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WindowFromPoint(point: Point) -> Handle {
    match native(abi::WINDOW_AT_POINT, point.x as u64, point.y as u64, 0) {
        u64::MAX => 0,
        id => id as Handle,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetActiveWindow() -> Handle {
    let id = unsafe { GetForegroundWindow() };
    if id != 0 && window_query::query(id).is_some_and(|w| {
        native(abi::INPUT_LINK, u64::from(w.pid), 0, 2) == 1
    })
    {
        id
    } else {
        placement::hidden_active().map_or(0, |w| w.id)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCursorPos(point: *mut Point) -> i32 {
    if native(abi::CURSOR_POSITION, point as u64, 0, 0) != 1 {
        unsafe { SetLastError(998) };
        return 0;
    }
    1
}
// There is one USER queue per GUI process in the current provider.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMessagePos() -> u32 {
    (native(abi::LAST_MESSAGE, 0, 0, 0) >> 32) as u32
}

fn origin(window: Handle) -> Option<(i32, i32)> {
    if window == 0 {
        return Some((0, 0));
    }
    let r = geometry(window)?.client;
    Some((r.left, r.top))
}
unsafe fn map(from: Handle, to: Handle, points: *mut Point, count: u32) -> Option<i32> {
    if points.is_null() && count != 0 {
        unsafe { SetLastError(998) };
        return None;
    }
    let (x, y) = origin(from)?;
    let (tx, ty) = origin(to)?;
    let (dx, dy) = (x.wrapping_sub(tx), y.wrapping_sub(ty));
    for i in 0..count as usize {
        let p = unsafe { &mut *points.add(i) };
        p.x = p.x.wrapping_add(dx);
        p.y = p.y.wrapping_add(dy);
    }
    Some(dx as u16 as i32 | dy.wrapping_shl(16))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MapWindowPoints(
    from: Handle,
    to: Handle,
    points: *mut Point,
    count: u32,
) -> i32 {
    unsafe { map(from, to, points, count) }.unwrap_or(0)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ClientToScreen(window: Handle, point: *mut Point) -> i32 {
    i32::from(window != 0 && unsafe { map(window, 0, point, 1) }.is_some())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScreenToClient(window: Handle, point: *mut Point) -> i32 {
    i32::from(window != 0 && unsafe { map(0, window, point, 1) }.is_some())
}

// The desktop uses one physical coordinate space, without DPI virtualization.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPhysicalCursorPos(point: *mut Point) -> i32 {
    unsafe { GetCursorPos(point) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WindowFromPhysicalPoint(point: Point) -> Handle {
    unsafe { WindowFromPoint(point) }
}
