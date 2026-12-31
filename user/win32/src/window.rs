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
const _: () = {
    assert!(size_of::<Position>() == if cfg!(target_pointer_width = "64") { 40 } else { 28 });
    assert!(core::mem::offset_of!(Position, flags) == size_of::<Handle>() * 2 + 16);
};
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

pub(super) const MINIMUM_TRACK: deados_bindings::Point = deados_bindings::Point { x: 120, y: 80 };

pub(super) unsafe fn tracking_limits(window: Handle) -> deados_bindings::MinMaxInfo {
    let screen = deados_bindings::Point {
        x: unsafe { GetSystemMetrics(0) },
        y: unsafe { GetSystemMetrics(1) },
    };
    let mut limits = deados_bindings::MinMaxInfo {
        maximum_size: screen,
        minimum_track_size: MINIMUM_TRACK,
        maximum_track_size: screen,
        ..deados_bindings::MinMaxInfo::default()
    };
    unsafe { SendMessageW(window, 0x24, 0, (&raw mut limits) as isize) };
    limits
}

// The HWND must exist when the application receives WM_GETMINMAXINFO.
// Resize the provisional surface without sending placement notifications
// before WM_NCCREATE. A callback can destroy the window synchronously.
pub(super) unsafe fn initial_size(
    window: Handle,
    requested: (i32, i32),
    provisional: &abi::Create,
) -> Option<(i32, i32)> {
    let limits = unsafe { tracking_limits(window) };
    unsafe { window_record(window) }?;
    let min = limits.minimum_track_size;
    let max = limits.maximum_track_size;
    let width = requested.0.min(max.x).max(min.x).max(32);
    let height = requested.1.min(max.y).max(min.y).max(48);
    if (width, height) != (provisional.width, provisional.height) {
        let position = abi::MoveWindow {
            x: provisional.x,
            y: provisional.y,
            width,
            height,
            repaint: 0,
        };
        if native(abi::MOVE_WINDOW, window as u64, (&raw const position) as u64, 0) != 1 {
            unsafe {
                destroy(window, false);
                SetLastError(8);
            }
            return None;
        }
    }
    Some((width, height))
}

const MOVE_SIZE_START: u32 = 0xa;
const MOVE_SIZE_END: u32 = 0xb;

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
            let limits = tracking_limits(window);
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
            winevent::NotifyWinEvent(MOVE_SIZE_START, window, 0, 0);
            return Some(0);
        }
        let drag = RESIZING.filter(|drag| drag.window == window)?;
        match msg {
            0xa0 => update_resize(drag, screen_point(lp)),
            0xa2 => {
                RESIZING = None;
                update_resize(drag, screen_point(lp));
                winevent::NotifyWinEvent(MOVE_SIZE_END, window, 0, 0);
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
                winevent::NotifyWinEvent(MOVE_SIZE_END, window, 0, 0);
                SendMessageW(window, 0x232, 0, 0);
            }
            _ => return None,
        }
        Some(0)
    }
}
pub(crate) fn insets(record: Window) -> (i32, i32) {
    if record.full_client && record.style & WS_CAPTION == WS_CAPTION {
        return (0, 0);
    }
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
/// Top-level popups receive their client dimensions on creation. An
/// overlapped window defers the initial pair until its first show.
pub(super) unsafe fn initial_geometry(window: Handle) {
    unsafe {
        let mut pending = false;
        change_window(window, |w| {
            pending = core::mem::take(&mut w.initial_geometry);
        });
        if !pending {
            return;
        }
        let mut client = Rect::default();
        if GetClientRect(window, &mut client) == 0 {
            return;
        }
        let packed = |x: i32, y: i32| {
            ((x as u32 & 0xffff) | ((y as u32 & 0xffff) << 16)) as isize
        };
        let state = if IsIconic(window) != 0 {
            1
        } else if IsZoomed(window) != 0 {
            2
        } else {
            0
        };
        SendMessageW(window, 5, state, packed(client.right, client.bottom));
        // WM_SIZE can move or destroy the window.
        let mut origin = Point { x: 0, y: 0 };
        if procedure(window).is_some() && ClientToScreen(window, &mut origin) != 0 {
            SendMessageW(window, 3, 0, packed(origin.x, origin.y));
        }
    }
}

pub(crate) unsafe fn position_changed(window: Handle, lp: isize) -> isize {
    if lp == 0 {
        return 0;
    }
    unsafe {
        let position = &*(lp as *const Position);
        if position.flags & 1 == 0 {
            change_window(window, |w| w.initial_geometry = false);
            let mut client = Rect::default();
            GetClientRect(window, &mut client);
            SendMessageW(
                window,
                5,
                if IsIconic(window) != 0 { 1 } else if IsZoomed(window) != 0 { 2 } else { 0 },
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
    let mut position = Position {
        window,
        after: 0,
        x,
        y,
        width,
        height,
        flags: 0x14 | if repaint == 0 { 8 } else { 0 },
    };
    unsafe { placement::apply(core::slice::from_mut(&mut position)) }
}

pub(super) unsafe fn prepare_position(position: &mut Position, mode: &mut u32) -> i32 {
    let window = position.window;
    unsafe {
        let Some(record) = window_record(window) else {
            SetLastError(1400);
            return 0;
        };
        if !placement::supported(record, position.after, position.flags) {
            SetLastError(50);
            return 0;
        }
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
        if position.flags & 0x400 == 0 {
            SendMessageW(window, 0x46, 0, position as *mut Position as isize);
        }
        let Some(record) = window_record(window) else {
            SetLastError(1400);
            return 0;
        };
        if !placement::supported(record, position.after, position.flags)
            || position.window != window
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
        // An application may lay itself out again from WM_SIZE. Only notify
        // changes that remain after WM_WINDOWPOSCHANGING and normalization.
        if (position.width, position.height) == (old.right - old.left, old.bottom - old.top) {
            position.flags |= 1;
        }
        if (position.x, position.y) == (old.left - origin.0, old.top - origin.1) {
            position.flags |= 2;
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
        if position.flags & 0x20 != 0
            || position.width != old.right - old.left
            || position.height != old.bottom - old.top
        {
            let expected = client_rectangle(record, outer);
            let mut calculation = ClientCalculation {
                rectangles: [outer, old, client_rectangle(record, old)],
                position,
            };
            let result = SendMessageW(window, 0x83, 1, &mut calculation as *mut _ as isize);
            if window_record(window).is_none() {
                SetLastError(1400);
                return 0;
            }
            let client = calculation.rectangles[0];
            let bounds = |r: Rect| (r.left, r.top, r.right, r.bottom);
            // The Windows comparison also accepts all four alignment bits
            // with an unchanged outer rectangle. Repaint the full client in
            // that case; no individual edge has unambiguous precedence.
            let align_all = result == 0xf0 && position.flags & 8 == 0;
            if (result == 0 || align_all)
                && bounds(client) == bounds(outer)
                && record.style & 0x40000000 == 0
                && record.exstyle & 0x200 == 0
                && record.menu == 0
            {
                if !record.full_client {
                    *mode |= abi::MOVE_CLIENT_ONLY;
                } else if align_all {
                    *mode |= abi::MOVE_DISCARD;
                }
            } else if result != 0 || bounds(client) != bounds(expected) {
                SetLastError(50);
                return 0;
            }
        }
        1
    }
}

fn extra<T>(record: Window, index: i32) -> Option<*mut T> {
    let offset = usize::try_from(index).ok()?;
    (offset.checked_add(core::mem::size_of::<T>())? <= record.extra_bytes)
        .then(|| (record.extra + offset) as *mut T)
}
/// Styles are public for windows of every thread and process. Other window
/// data belongs to the creating thread's provider state.
fn foreign_long(window: Handle, index: i32) -> isize {
    if matches!(index, -20 | -16) {
        let styles = native(abi::WINDOW_INFO, window as u64, 0, abi::WINDOW_STYLES);
        if styles != u64::MAX {
            return if index == -16 { styles as u32 } else { (styles >> 32) as u32 } as isize;
        }
    }
    unsafe { SetLastError(1400) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowLongPtrW(window: Handle, index: i32) -> isize {
    let Some(record) = (unsafe { window_record(window) }) else {
        return foreign_long(window, index);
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
        _ => match extra::<isize>(record, index) {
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
        -16 if record.style & WS_CAPTION == WS_CAPTION
            && record.style & 0x40000000 == 0
            && record.menu == 0
            && record.exstyle & 0x200 == 0
            && value as u32 == record.style & !WS_CAPTION =>
        {
            // STYLESTRUCT consists of two DWORDs, including on 64-bit Windows.
            let mut styles = [record.style, value as u32];
            unsafe {
                SendMessageW(window, 0x7c, index as usize, styles.as_mut_ptr() as isize);
            }
            if !unsafe { window_record(window) }.is_some_and(|w| w.style == record.style)
                || styles[1] != value as u32
            {
                unsafe { SetLastError(50) };
                return 0;
            }
            unsafe {
                change_window(window, |w| w.style = styles[1]);
                native(abi::WINDOW_INFO, window as u64, u64::from(styles[1]), abi::WINDOW_RESTYLE);
                SendMessageW(window, 0x7d, index as usize, styles.as_mut_ptr() as isize);
            }
            return record.style as isize;
        }
        -20 | -16 | -8 => {
            unsafe { SetLastError(50) };
            return 0;
        }
        _ => {
            let Some(pointer) = extra::<isize>(record, index) else {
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
/// Retire provider records while the owning thread can still run callbacks.
/// The kernel separately retires any remaining windows at thread exit.
pub(crate) unsafe fn detach_thread() {
    for i in 0..WINDOW_CAPACITY {
        let id = crate::local_window(i).id;
        if id != 0 {
            unsafe { destroy(id, true) };
        }
    }
    if unsafe { GetCurrentThreadId() } == queue::thread() {
        crate::oleacc::detach();
    }
}

pub(crate) unsafe fn destroy(window: Handle, created: bool) -> i32 {
    unsafe { destroy_in(window, created, false) }
}
/// `nested` marks a window destroyed because its parent is. The kernel does
/// not report nested child windows to event observers.
unsafe fn destroy_in(window: Handle, created: bool, nested: bool) -> i32 {
    let Some(_) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    unsafe { change_window(window, |w| w.hidden_active = None) };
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
            let child = crate::local_window(i);
            (child.id != 0 && child.parent == window).then_some(child.id)
        });
        let Some(child) = child else {
            break;
        };
        let destroyed = unsafe { destroy_in(child, true, true) };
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
        update::release(record);
        if GetCurrentThreadId() == queue::thread() {
            modal::release_modeless(window);
            crate::menu::bar::release_window(window);
            if RESIZING.is_some_and(|drag| drag.window == window) {
                RESIZING = None;
                winevent::NotifyWinEvent(MOVE_SIZE_END, window, 0, 0);
            }
        }
    }
    let result = native(abi::DESTROY, window as u64, u64::from(nested), 0);
    if result != u64::MAX && result >> 32 != 0 {
        bitmap::release_style((result >> 32) as Handle);
    }
    unsafe {
        change_window(window, |record| *record = Window::EMPTY);
        if record.owned_icon != 0 {
            icon::DestroyIcon(record.owned_icon);
        }
        if record.extra != 0 {
            HeapFree(GetProcessHeap(), 0, record.extra as *mut core::ffi::c_void);
        }
    }
    if unsafe { GetCurrentThreadId() } == queue::thread() {
        crate::window_properties::remove(window);
    }
    crate::graphics_api::remove_window(window);
    crate::ole::remove_drop(window);
    i32::from(result != u64::MAX)
}

unsafe fn window_long(window: Handle, index: i32, value: Option<i32>) -> i32 {
    if index < 0 {
        if index == -4 && cfg!(target_pointer_width = "64") {
            unsafe { SetLastError(1413) };
            return 0;
        }
        return unsafe {
            match value {
                Some(v) => SetWindowLongPtrW(window, index, v as isize) as i32,
                None => GetWindowLongPtrW(window, index) as i32,
            }
        };
    }
    let Some(record) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    let Some(p) = extra::<i32>(record, index) else {
        unsafe { SetLastError(1413) };
        return 0;
    };
    let old = unsafe { p.read_unaligned() };
    if let Some(v) = value {
        unsafe { p.write_unaligned(v) }
    }
    old
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowLongW(window: Handle, index: i32) -> i32 {
    unsafe { window_long(window, index, None) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowLongW(window: Handle, index: i32, value: i32) -> i32 {
    unsafe { window_long(window, index, Some(value)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowLongA(window: Handle, index: i32, value: i32) -> i32 {
    if index == -4 {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { window_long(window, index, Some(value)) }
}

#[repr(C)]
pub struct WindowInformation {
    size: u32,
    outer: Rect,
    client: Rect,
    style: u32,
    exstyle: u32,
    status: u32,
    border_x: u32,
    border_y: u32,
    atom: u16,
    version: u16,
}
const _: () = {
    assert!(size_of::<WindowInformation>() == 60);
    assert!(core::mem::offset_of!(WindowInformation, client) == 20);
    assert!(core::mem::offset_of!(WindowInformation, atom) == 56);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowInfo(window: Handle, out: *mut WindowInformation) -> i32 {
    if out.is_null() || unsafe { (*out).size } != size_of::<WindowInformation>() as u32 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let Some(w) = (unsafe { window_record(window) }) else {
        unsafe {
            SetLastError(if crate::window_query::query(window).is_some() {
                50
            } else {
                1400
            })
        };
        return 0;
    };
    let mut outer = Rect::default();
    let mut client = Rect::default();
    let mut origin = Point::default();
    unsafe {
        if GetWindowRect(window, &mut outer) == 0
            || GetClientRect(window, &mut client) == 0
            || crate::geometry::ClientToScreen(window, &mut origin) == 0
        {
            return 0;
        }
        client.left += origin.x;
        client.right += origin.x;
        client.top += origin.y;
        client.bottom += origin.y;
        let side = insets(w).0 as u32;
        out.write(WindowInformation {
            size: 60,
            outer,
            client,
            style: w.style,
            exstyle: w.exstyle,
            status: u32::from(crate::geometry::GetActiveWindow() == window),
            border_x: side,
            border_y: side,
            atom: (w.class_index + 1) as u16,
            // Build 26100 reports 0x0500 for ordinary Win32 windows.
            version: 0x0500,
        });
    }
    1
}
