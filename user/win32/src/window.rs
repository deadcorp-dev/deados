//! Pointer-width window data and callback lifetime shared by standard controls
//! and application windows. Extra storage is private to each HWND, zeroed
//! before WM_NCCREATE and retained through the final WM_NCDESTROY callback.
use crate::*;
#[repr(C)]
pub(crate) struct Creation {
    pub parameter: *const core::ffi::c_void,
    pub instance: Handle,
    pub menu: Handle,
    pub parent: Handle,
    pub height: i32,
    pub width: i32,
    pub y: i32,
    pub x: i32,
    pub style: u32,
    pub title: *const u16,
    pub class: *const u16,
    pub exstyle: u32,
}
#[repr(C)]
pub(crate) struct Position {
    pub window: Handle,
    pub after: Handle,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub flags: u32,
}
#[repr(C)]
struct ClientCalculation {
    rectangles: [Rect; 3],
    position: *mut Position,
}
#[derive(Clone, Copy)]
struct Resize {
    window: Handle,
    hit: usize,
    origin: Point,
    outer: Rect,
    minimum: Point,
    maximum: Point,
}
// The current process has a single GUI dispatch thread. USER's kernel
// owner routes the entire nonclient gesture to the original HWND.
static mut RESIZING: Option<Resize> = None;

fn screen_point(lp: isize) -> Point {
    Point {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    }
}

unsafe fn sizing_target(window: Handle) -> Option<Rect> {
    unsafe {
        let record = window_record(window)?;
        if record.style & (0x40000000 | 0x00040000 | WS_CAPTION) != (0x00040000 | WS_CAPTION)
            || IsZoomed(window) != 0
            || IsIconic(window) != 0
        {
            return None;
        }
        let mut bounds = Rect::default();
        (GetWindowRect(window, &mut bounds) != 0).then_some(bounds)
    }
}

unsafe fn hit_test(window: Handle, lp: isize) -> isize {
    unsafe {
        let mut bounds = Rect::default();
        if GetWindowRect(window, &mut bounds) == 0 {
            return 0;
        }
        let p = screen_point(lp);
        if p.x < bounds.left || p.x >= bounds.right || p.y < bounds.top || p.y >= bounds.bottom {
            return 0;
        }
        if sizing_target(window).is_some() {
            let border = window_record(window).map_or(abi::FRAME_BORDER, |r| insets(r).0);
            let hit = abi::sizing_hit(
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                border,
                p.x - bounds.left,
                p.y - bounds.top,
            );
            if hit != 0 {
                return hit as isize;
            }
        }
        1
    }
}

unsafe fn update_resize(drag: Resize, point: Point) {
    unsafe {
        if sizing_target(drag.window).is_none() {
            return;
        }
        let dx = point.x - drag.origin.x;
        let dy = point.y - drag.origin.y;
        let mut next = drag.outer;
        let width = drag.outer.right - drag.outer.left;
        let height = drag.outer.bottom - drag.outer.top;
        if matches!(drag.hit, 10 | 13 | 16) {
            next.left = next.right - (width - dx).clamp(drag.minimum.x, drag.maximum.x);
        } else if matches!(drag.hit, 11 | 14 | 17) {
            next.right = next.left + (width + dx).clamp(drag.minimum.x, drag.maximum.x);
        }
        if matches!(drag.hit, 12 | 13 | 14) {
            next.top = next.bottom - (height - dy).clamp(drag.minimum.y, drag.maximum.y);
        } else if matches!(drag.hit, 15 | 16 | 17) {
            next.bottom = next.top + (height + dy).clamp(drag.minimum.y, drag.maximum.y);
        }
        // WM_SIZING receives the WMSZ_* edge and a writable screen RECT.
        SendMessageW(drag.window, 0x214, drag.hit - 9, (&raw mut next) as isize);
        let mut current = Rect::default();
        if GetWindowRect(drag.window, &mut current) != 0
            && (current.left, current.top, current.right, current.bottom)
                != (next.left, next.top, next.right, next.bottom)
        {
            MoveWindow(
                drag.window,
                next.left,
                next.top,
                next.right.saturating_sub(next.left),
                next.bottom.saturating_sub(next.top),
                1,
            );
        }
    }
}

pub(crate) unsafe fn nonclient_sizing(
    window: Handle,
    msg: u32,
    wp: usize,
    lp: isize,
) -> Option<isize> {
    unsafe {
        if msg == 0x84 {
            return Some(hit_test(window, lp));
        }
        if msg == 0xa1 && (10..=17).contains(&wp) {
            let outer = sizing_target(window)?;
            let mut limits = deados_bindings::MinMaxInfo {
                minimum_track_size: deados_bindings::Point { x: 120, y: 80 },
                maximum_track_size: deados_bindings::Point {
                    x: GetSystemMetrics(0),
                    y: GetSystemMetrics(1),
                },
                ..deados_bindings::MinMaxInfo::default()
            };
            SendMessageW(window, 0x24, 0, (&raw mut limits) as isize);
            if sizing_target(window).is_none() {
                return Some(0);
            }
            let minimum = Point {
                x: limits.minimum_track_size.x.clamp(32, 8192),
                y: limits.minimum_track_size.y.clamp(48, 8192),
            };
            RESIZING = Some(Resize {
                window,
                hit: wp,
                origin: screen_point(lp),
                outer,
                minimum,
                maximum: Point {
                    x: limits.maximum_track_size.x.clamp(minimum.x, 8192),
                    y: limits.maximum_track_size.y.clamp(minimum.y, 8192),
                },
            });
            SendMessageW(window, 0x231, 0, 0);
            return Some(0);
        }
        let drag = RESIZING.filter(|drag| drag.window == window)?;
        match msg {
            0xa0 => update_resize(drag, screen_point(lp)),
            0xa2 => {
                RESIZING = None;
                update_resize(drag, screen_point(lp));
                SendMessageW(window, 0x232, 0, 0);
            }
            0x1f => {
                RESIZING = None;
                if sizing_target(window).is_some() && IsWindowVisible(window) != 0 {
                    MoveWindow(
                        window,
                        drag.outer.left,
                        drag.outer.top,
                        drag.outer.right - drag.outer.left,
                        drag.outer.bottom - drag.outer.top,
                        1,
                    );
                }
                SendMessageW(window, 0x232, 0, 0);
            }
            _ => return None,
        }
        Some(0)
    }
}
pub(crate) fn insets(record: Window) -> (i32, i32) {
    let border = if record.style & WS_CAPTION == WS_CAPTION {
        abi::FRAME_BORDER
    } else {
        i32::from(record.style & 0x800000 != 0)
    } + if record.exstyle & 0x200 != 0 { 2 } else { 0 };
    (
        border,
        border
            + if record.style & WS_CAPTION == WS_CAPTION {
                abi::CAPTION_HEIGHT
            } else {
                0
            }
            + if record.menu != 0 {
                abi::MENU_BAR_HEIGHT
            } else {
                0
            },
    )
}
fn client_rectangle(record: Window, outer: Rect) -> Rect {
    let (side, top) = insets(record);
    Rect {
        left: outer.left + side,
        top: outer.top + top,
        right: outer.right - side,
        bottom: outer.bottom - side,
    }
}
pub(crate) unsafe fn calculate_client(window: Handle, wp: usize, lp: isize) -> isize {
    if lp == 0 {
        return 0;
    }
    if let Some(record) = unsafe { window_record(window) } {
        // RECT is the first field for both forms of WM_NCCALCSIZE.
        let rectangle = lp as *mut Rect;
        unsafe {
            rectangle.write(client_rectangle(record, rectangle.read()));
        }
    }
    let _ = wp;
    0
}
pub(crate) unsafe fn position_changed(window: Handle, lp: isize) -> isize {
    if lp == 0 {
        return 0;
    }
    unsafe {
        let position = &*(lp as *const Position);
        if position.flags & 1 == 0 {
            let mut client = Rect::default();
            GetClientRect(window, &mut client);
            SendMessageW(
                window,
                5,
                0,
                ((client.right as u32 & 65535) | (client.bottom as u32 & 65535) << 16) as isize,
            );
        }
        if position.flags & 2 == 0 {
            if let Some(record) = window_record(window) {
                let (left, top) = insets(record);
                SendMessageW(
                    window,
                    3,
                    0,
                    (((position.x + left) as u32 & 65535)
                        | ((position.y + top) as u32 & 65535) << 16) as isize,
                );
            }
        }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MoveWindow(
    window: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    repaint: i32,
) -> i32 {
    unsafe {
        let Some(record) = window_record(window) else {
            SetLastError(1400);
            return 0;
        };
        let mut old = Rect::default();
        if GetWindowRect(window, &mut old) == 0 {
            return 0;
        }
        let mut origin = (0, 0);
        if record.style & 0x40000000 != 0 {
            let Some(parent) = window_record(record.parent) else {
                SetLastError(1400);
                return 0;
            };
            let mut rect = Rect::default();
            if GetWindowRect(record.parent, &mut rect) == 0 {
                return 0;
            }
            let (left, top) = insets(parent);
            origin = (rect.left + left, rect.top + top);
        }
        let mut position = Position {
            window,
            after: 0,
            x,
            y,
            width,
            height,
            flags: 0x14 | if repaint == 0 { 8 } else { 0 },
        };
        SendMessageW(window, 0x46, 0, &mut position as *mut Position as isize);
        if window_record(window).is_none() {
            SetLastError(1400);
            return 0;
        }
        if position.flags & !0x1f != 0
            || position.flags & 0x14 != 0x14
            || position.window != window
            || position.after != 0
        {
            SetLastError(50);
            return 0;
        }
        if position.flags & 1 != 0 {
            position.width = old.right - old.left;
            position.height = old.bottom - old.top;
        }
        if position.flags & 2 != 0 {
            position.x = old.left - origin.0;
            position.y = old.top - origin.1;
        }
        let outer = Rect {
            left: position.x.saturating_add(origin.0),
            top: position.y.saturating_add(origin.1),
            right: position
                .x
                .saturating_add(origin.0)
                .saturating_add(position.width),
            bottom: position
                .y
                .saturating_add(origin.1)
                .saturating_add(position.height),
        };
        if position.width != old.right - old.left || position.height != old.bottom - old.top {
            let expected = client_rectangle(record, outer);
            let mut calculation = ClientCalculation {
                rectangles: [outer, old, client_rectangle(record, old)],
                position: &mut position,
            };
            let result = SendMessageW(window, 0x83, 1, &mut calculation as *mut _ as isize);
            if window_record(window).is_none() {
                SetLastError(1400);
                return 0;
            }
            let client = calculation.rectangles[0];
            if result != 0
                || (client.left, client.top, client.right, client.bottom)
                    != (expected.left, expected.top, expected.right, expected.bottom)
            {
                SetLastError(50);
                return 0;
            }
        }
        let packet = abi::MoveWindow {
            x: position.x,
            y: position.y,
            width: position.width,
            height: position.height,
            repaint: u32::from(position.flags & 8 == 0),
        };
        if native(
            abi::MOVE_WINDOW,
            window as u64,
            &packet as *const _ as u64,
            0,
        ) == u64::MAX
        {
            SetLastError(8);
            return 0;
        }
        SendMessageW(window, 0x47, 0, &position as *const _ as isize);
        if packet.repaint != 0 && window_record(window).is_some() {
            SendMessageW(window, 0xf, 0, 0);
            if GetMenu(window) != 0 {
                DrawMenuBar(window);
            }
        }
        1
    }
}

fn extra(record: Window, index: i32) -> Option<*mut isize> {
    let offset = usize::try_from(index).ok()?;
    (offset.checked_add(core::mem::size_of::<isize>())? <= record.extra_bytes)
        .then(|| (record.extra + offset) as *mut isize)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowLongPtrW(window: Handle, index: i32) -> isize {
    let Some(record) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    match index {
        -21 => record.user_data,
        -20 => record.exstyle as isize,
        -16 => {
            let mut style = record.style;
            if let Some(info) = crate::window_query::query(window) {
                style &= !(0x20000000 | 0x01000000);
                style |= if info.minimized != 0 {
                    0x20000000
                } else if info.maximized != 0 {
                    0x01000000
                } else {
                    0
                };
            }
            style as isize
        }
        -12 => record.control_id as isize,
        -8 => record.parent as isize,
        -6 => record.instance as isize,
        -4 => record.procedure.map_or(0, |p| p as usize as isize),
        _ => match extra(record, index) {
            Some(pointer) => unsafe { pointer.read_unaligned() },
            None => {
                unsafe { SetLastError(1413) };
                0
            }
        },
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowLongPtrW(window: Handle, index: i32, value: isize) -> isize {
    let Some(record) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    let previous = match index {
        -21 => record.user_data,
        -6 => record.instance as isize,
        -12 if record.style & 0x40000000 != 0 => record.control_id as isize,
        -4 if value != 0 => record.procedure.map_or(0, |p| p as usize as isize),
        -4 | -12 => {
            unsafe { SetLastError(87) };
            return 0;
        }
        -20 | -16 | -8 => {
            unsafe { SetLastError(50) };
            return 0;
        }
        _ => {
            let Some(pointer) = extra(record, index) else {
                unsafe { SetLastError(1413) };
                return 0;
            };
            let previous = unsafe { pointer.read_unaligned() };
            unsafe { pointer.write_unaligned(value) };
            return previous;
        }
    };
    unsafe {
        change_window(window, |record| match index {
            -21 => record.user_data = value,
            -6 => record.instance = value as Handle,
            -12 => record.control_id = value as Handle,
            -4 => record.procedure = Some(core::mem::transmute::<isize, WindowProc>(value)),
            _ => unreachable!(),
        })
    };
    previous
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CallWindowProcW(
    previous: Option<WindowProc>,
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match previous {
        Some(callback) => unsafe { callback(window, message, wparam, lparam) },
        None => {
            unsafe { SetLastError(87) };
            0
        }
    }
}
pub(crate) unsafe fn destroy(window: Handle, created: bool) -> i32 {
    let Some(_) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    // The parent's WM_DESTROY runs while its children still exist; the final
    // nonclient callback runs only after every child has been destroyed.
    if created {
        if let Some(callback) = unsafe { procedure(window) } {
            unsafe { callback(window, WM_DESTROY, 0, 0) };
        }
    }
    // Callbacks can destroy this HWND recursively. Only the invocation still
    // owning its live record may retire the native window and extra storage.
    if unsafe { window_record(window) }.is_none() {
        return 1;
    }
    loop {
        let child = (0..WINDOW_CAPACITY).find_map(|i| {
            let child = unsafe { (&raw const WINDOWS).cast::<Window>().add(i).read() };
            (child.id != 0 && child.parent == window).then_some(child.id)
        });
        let Some(child) = child else {
            break;
        };
        let destroyed = unsafe { DestroyWindow(child) };
        if unsafe { window_record(window) }.is_none() {
            return 1;
        }
        if destroyed == 0 {
            return 0;
        }
    }
    if let Some(callback) = unsafe { procedure(window) } {
        unsafe { callback(window, 0x82, 0, 0) };
    }
    let Some(record) = (unsafe { window_record(window) }) else {
        return 1;
    };
    unsafe {
        crate::menu::bar::release_window(window);
        if RESIZING.is_some_and(|drag| drag.window == window) {
            RESIZING = None;
        }
    }
    let result = native(abi::DESTROY, window as u64, 0, 0);
    unsafe {
        change_window(window, |record| *record = Window::EMPTY);
        if record.extra != 0 {
            HeapFree(GetProcessHeap(), 0, record.extra as *mut core::ffi::c_void);
        }
    }
    i32::from(result != u64::MAX)
}
