//! Deferred window placement for same-parent windows on this GUI queue.
use crate::*;
use alloc::vec::Vec;
use window::Position;

#[repr(C)]
pub struct WindowPlacement {
    length: u32,
    flags: u32,
    show: u32,
    minimum: [i32; 2],
    maximum: [i32; 2],
    normal: Rect,
}
const _: () = {
    assert!(size_of::<WindowPlacement>() == 44);
    assert!(core::mem::offset_of!(WindowPlacement, normal) == 28);
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowPlacement(
    window: Handle,
    out: *mut WindowPlacement,
) -> i32 {
    if out.is_null() {
        return error(87);
    }
    let mut normal = Rect::default();
    let state = native(
        abi::WINDOW_INFO,
        window as u64,
        (&raw mut normal) as u64,
        abi::WINDOW_NORMAL_BOUNDS,
    );
    if state == u64::MAX {
        return error(1400);
    }
    let show = if state & abi::WINDOW_STATE_MINIMIZED != 0 {
        2
    } else if state & abi::WINDOW_STATE_MAXIMIZED != 0 {
        3
    } else {
        1
    };
    // Build 26100 writes the full record even for a zero input length.
    // The session has no per-window minimized or maximized point override.
    unsafe {
        out.write_unaligned(WindowPlacement {
            length: size_of::<WindowPlacement>() as u32,
            flags: 0,
            show,
            minimum: [-1; 2],
            maximum: [-1; 2],
            normal,
        });
    }
    1
}

struct Batch {
    id: Handle,
    parent: Option<Handle>,
    items: Vec<Position>,
}
static mut BATCHES: [Option<Batch>; 16] = [const { None }; 16];
static mut NEXT: Handle = 0x5d000000;

fn error(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}

unsafe fn slot(id: Handle) -> Option<*mut Option<Batch>> {
    for i in 0..16 {
        let p = unsafe { (&raw mut BATCHES).cast::<Option<Batch>>().add(i) };
        if unsafe { (*p).as_ref().map_or(0, |b| b.id) } == id {
            return Some(p);
        }
    }
    None
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BeginDeferWindowPos(count: i32) -> Handle {
    if count < 0 {
        return error(87) as Handle;
    }
    if count as usize > abi::MAX_MOVES {
        return error(8) as Handle;
    }
    let Some(p) = (unsafe { slot(0) }) else {
        return error(8) as Handle;
    };
    let mut items = Vec::new();
    if items.try_reserve_exact(count as usize).is_err() {
        return error(8) as Handle;
    }
    unsafe {
        let id = NEXT;
        NEXT = NEXT.checked_add(1).unwrap_or(0x5d000000);
        p.write(Some(Batch {
            id,
            parent: None,
            items,
        }));
        id
    }
}

pub(super) fn hidden_active() -> Option<Window> {
    (0..WINDOW_CAPACITY)
        .map(local_window)
        .find(|w| w.hidden_active.is_some())
}

pub(super) unsafe fn focus_hidden(window: Handle) {
    unsafe {
        if window_record(window).is_some_and(|w| w.hidden_active == Some(false)) {
            change_window(window, |w| w.hidden_active = Some(true));
            SendMessageW(window, 7, 0, 0); // WM_SETFOCUS
        }
    }
}

fn can_activate_hidden(w: Window) -> bool {
    if w.style & 0x58000000 != 0 || w.exstyle & 0x08000000 != 0 || w.parent == usize::MAX - 2 {
        return false;
    }
    let active = unsafe { GetActiveWindow() };
    active == 0 || active == w.id
}

pub(super) fn supported(w: Window, after: Handle, flags: u32) -> bool {
    // HWND_NOTOPMOST leaves an ordinary non-topmost window in place.
    let unchanged = flags & 4 != 0
        || (after == (-2isize) as Handle && w.style & 0x40000000 == 0 && w.exstyle & 8 == 0);
    // SWP_NOOWNERZORDER leaves the owner's stacking alone. A hidden
    // window already meets SWP_HIDEWINDOW. Visibility changes require
    // a separate show transaction and are not admitted here.
    let visibility = flags & 0x80 == 0 || w.style & 0x10000000 == 0;
    let child = w.style & 0x40000000 != 0;
    let child_top = child && after == 0 && flags & 4 == 0;
    let layout = flags & 0x94 == 4 && (child || can_activate_hidden(w));
    visibility && (child_top || unchanged && flags & 0x10 != 0 || layout) && flags & !0x7bf == 0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeferWindowPos(
    batch: Handle,
    window: Handle,
    after: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
) -> Handle {
    let Some(p) = (unsafe { slot(batch) }).filter(|_| batch != 0) else {
        return error(1405) as Handle;
    };
    // Failure consumes the transaction, including all earlier reservations.
    let mut list = unsafe { (*p).take().unwrap() };
    let Some(w) = (unsafe { window_record(window) }) else {
        return error(1400) as Handle;
    };
    // Activation of a top-level window is a single-window operation.
    if (w.style & 0x40000000 == 0 && flags & 0x10 == 0) || !supported(w, after, flags) {
        return error(50) as Handle;
    }
    let parent = if w.style & 0x40000000 != 0 {
        w.parent
    } else {
        0
    };
    if list.parent.is_some_and(|id| id != parent) {
        return error(1441) as Handle;
    }
    list.parent = Some(parent);
    if let Some(old) = list.items.iter_mut().find(|pos| pos.window == window) {
        if flags & 1 == 0 {
            old.width = width;
            old.height = height
        }
        if flags & 2 == 0 {
            old.x = x;
            old.y = y
        }
        if flags & 4 == 0 {
            old.after = after;
        }
        old.flags = (old.flags & flags) | ((old.flags | flags) & 0xa0);
    } else {
        if list.items.len() == abi::MAX_MOVES || list.items.try_reserve(1).is_err() {
            return error(8) as Handle;
        }
        list.items.push(Position {
            window,
            after,
            x,
            y,
            width,
            height,
            flags,
        });
    }
    unsafe { p.write(Some(list)) };
    batch
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EndDeferWindowPos(batch: Handle) -> i32 {
    let Some(p) = (unsafe { slot(batch) }).filter(|_| batch != 0) else {
        return error(1405);
    };
    // Detach before sending messages. A nested call cannot use this handle.
    let mut list = unsafe { (*p).take().unwrap() };
    unsafe { apply(&mut list.items) }
}
// ShowWindow commits visibility directly, outside the SetWindowPos path.
// Notify the owning thread synchronously after both style and session state
// agree. The callback may hide or destroy the window before it returns.
pub(super) unsafe fn show_changed(window: Handle, show: i32, resize: bool, visibility: bool) {
    const SWP_FRAMECHANGED: u32 = 0x20;
    const SWP_SHOWWINDOW: u32 = 0x40;
    const SWP_HIDEWINDOW: u32 = 0x80;
    const SWP_NOACTIVATE: u32 = 0x10;
    const SWP_NOZORDER: u32 = 4;
    const SWP_NOSIZE: u32 = 1;
    const SWP_NOMOVE: u32 = 2;

    let flags = if resize {
        unsafe { change_window(window, |w| w.initial_geometry = false) };
        SWP_FRAMECHANGED
            | if visibility { SWP_SHOWWINDOW } else { 0 }
            | if show == 4 { SWP_NOACTIVATE } else { 0 }
    } else {
        let visibility_flags = match show {
            0 => SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOZORDER,
            1 | 5 => SWP_SHOWWINDOW,
            4 => SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER,
            8 => SWP_SHOWWINDOW | SWP_NOACTIVATE,
            _ => return,
        };
        visibility_flags | SWP_NOSIZE | SWP_NOMOVE
    };
    let mut rect = Rect::default();
    unsafe {
        // Child positions use parent client coordinates. Message-only
        // windows have no on-screen visibility transition.
        if !window_record(window).is_some_and(|w| w.style & 0x40000000 == 0 && w.parent != usize::MAX - 2)
            || GetWindowRect(window, &mut rect) == 0
        {
            return;
        }
        let mut position = Position {
            window,
            after: 0,
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
            flags,
        };
        SendMessageW(window, 0x47, 0, (&raw mut position) as isize);
    }
}

// A pure activation or visibility change needs no geometry transaction.
// Keep these operations out of deferred batches, which commit atomically.
fn standalone(w: Window, after: Handle, flags: u32) -> bool {
    if flags & !0x608 == 0x57 {
        return true; // SHOWWINDOW, NOACTIVATE, NOZORDER, NOMOVE, NOSIZE
    }
    // SHOW with SW_SHOWNOACTIVATE raises a top-level window without
    // transferring focus. HWND_TOP requests that order explicitly.
    if flags & !0x608 == 0x53 && after == 0 && w.style & 0x40000000 == 0 {
        return true;
    }
    if flags & !0x600 == 0x97 {
        return true; // HIDEWINDOW, NOACTIVATE, NOZORDER, NOMOVE, NOSIZE
    }
    after == 0
        && flags & !0x400 == 3
        && w.style & 0x50000000 == 0x10000000
        && w.exstyle & (0x08000000 | 8) == 0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowPos(
    window: Handle,
    after: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
) -> i32 {
    let mut position = Position {
        window,
        after,
        x,
        y,
        width,
        height,
        flags,
    };
    unsafe {
        if window_record(window).is_some_and(|w| standalone(w, after, flags)) {
            if flags & 0x400 == 0 {
                SendMessageW(window, 0x46, 0, (&raw mut position) as isize);
            }
            let Some(w) = window_record(window) else {
                return error(1400);
            };
            if position.window != window || !standalone(w, position.after, position.flags) {
                return error(50);
            }
            if position.flags & 0x80 != 0 {
                if w.style & 0x10000000 == 0 {
                    return 1;
                }
                if native(abi::SHOW, window as u64, 0, 0) == u64::MAX {
                    return error(1400);
                }
                change_window(window, |w| w.style &= !0x10000000);
            } else if position.flags & 0x40 != 0 {
                if w.style & 0x10000000 != 0 {
                    // A callback may repeat the same show. Notify only a
                    // real Z-order change, without another SWP_SHOWWINDOW.
                    if position.flags & 4 != 0 {
                        return 1;
                    }
                    match native(abi::SHOW, window as u64, 4, 2) {
                        0 => return 1,
                        1 => position.flags &= !0x40,
                        _ => return error(50),
                    }
                } else {
                    // SW_SHOWNA keeps a minimized or maximized state.
                    if native(abi::SHOW, window as u64, 8, 0) == u64::MAX {
                        return error(1400);
                    }
                    change_window(window, |w| {
                        w.hidden_active = None;
                        w.style |= 0x10000000;
                    });
                }
            } else if SetForegroundWindow(window) == 0 {
                return error(5);
            }
            SendMessageW(window, 0x47, 0, (&raw mut position) as isize);
            return 1;
        }
        apply(core::slice::from_mut(&mut position))
    }
}

// Positioning a hidden top-level window can activate it on its own
// queue. Do not give it the desktop foreground or route hardware input
// away from the visible application. Each callback can destroy or show it.
unsafe fn activate_layout(window: Handle) {
    unsafe {
        let Some(w) = window_record(window) else { return };
        if w.style & 0x40000000 != 0 {
            SendMessageW(window, 0x22, 0, 0); // WM_CHILDACTIVATE
        } else if w.hidden_active.is_none() && can_activate_hidden(w) {
            change_window(window, |w| w.hidden_active = Some(false));
            SendMessageW(window, 0x86, 0, 0); // WM_NCACTIVATE
            if window_record(window).is_some_and(|w| w.hidden_active.is_some()) {
                SendMessageW(window, 6, 1, 0); // WM_ACTIVATE
                // Build 26100 also assigns focus when a procedure consumes
                // WM_ACTIVATE without calling DefWindowProc or moving focus.
                focus_hidden(window);
            }
        }
    }
}

pub(super) unsafe fn apply(items: &mut [Position]) -> i32 {
    if items.is_empty() {
        return 1;
    }
    let mut requests = [abi::Placement::default(); abi::MAX_MOVES];
    for (i, pos) in items.iter_mut().enumerate() {
        let window = pos.window;
        let mut mode = 0;
        if unsafe { window::prepare_position(pos, &mut mode) } == 0 {
            return 0;
        }
        if pos.flags & 0x14 == 4 && window_query::query(window).is_some_and(|w| w.visible == 0) {
            pos.flags |= 8; // No redraw while the window or an ancestor is hidden.
        }
        requests[i] = abi::Placement {
            window: window as u32,
            position: abi::MoveWindow {
                x: pos.x,
                y: pos.y,
                width: pos.width,
                height: pos.height,
                repaint: mode
                    | u32::from(pos.flags & 8 == 0)
                    | if pos.flags & 0x100 != 0 {
                        abi::MOVE_DISCARD
                    } else {
                        0
                    },
            },
        };
    }
    // A move with identical bounds can still activate a window.
    let unchanged = |pos: &Position| pos.flags & 0x123 == 3 && pos.flags & 0x14 == 0x14;
    if items.iter().all(unchanged) {
        return 1;
    }
    let ok = if items.len() == 1 {
        native(
            abi::MOVE_WINDOW,
            requests[0].window as u64,
            (&raw const requests[0].position) as u64,
            0,
        )
    } else {
        native(
            abi::MOVE_WINDOWS,
            requests.as_ptr() as u64,
            items.len() as u64,
            0,
        )
    };
    if ok != 1 {
        return error(8);
    }
    for (pos, request) in items.iter().zip(&requests) {
        if pos.flags & 4 == 0 && pos.after == 0
            && native(abi::RAISE_CHILD, pos.window as u64, 0, 0) != 1
        {
            return error(1400);
        }
        if request.position.repaint & abi::MOVE_CLIENT_ONLY != 0 {
            unsafe { change_window(pos.window, |w| w.full_client = true) };
        }
    }
    for pos in items {
        let window = pos.window;
        unsafe {
            if pos.flags & 0x14 == 4 {
                activate_layout(window);
            }
            if unchanged(pos) || window_record(window).is_none() {
                continue;
            }
            SendMessageW(window, 0x47, 0, (pos as *mut Position) as isize);
            if pos.flags & 8 == 0 && window_record(window).is_some() {
                SendMessageW(window, WM_PAINT, 0, 0);
                if GetMenu(window) != 0 {
                    DrawMenuBar(window);
                }
            }
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowPlacement(
    window: Handle,
    input: *const WindowPlacement,
) -> i32 {
    if input.is_null() {
        return error(87);
    }
    let p = unsafe { input.read_unaligned() };
    if p.length != size_of::<WindowPlacement>() as u32 {
        return error(87);
    }
    if p.flags != 0 || !matches!(p.show,0..=3|5..=9) {
        return error(50);
    }
    let r = p.normal;
    let (Some(w), Some(h)) = (r.right.checked_sub(r.left), r.bottom.checked_sub(r.top)) else {
        return error(87);
    };
    if w <= 0 || h <= 0 {
        return error(87);
    }
    unsafe {
        if IsWindow(window) == 0 {
            return error(1400);
        }
        if IsIconic(window) != 0 || IsZoomed(window) != 0 {
            return error(50);
        }
        if SetWindowPos(window, 0, r.left, r.top, w, h, 0x14) == 0 {
            return 0;
        }
        ShowWindow(window, p.show as i32);
        IsWindow(window)
    }
}
