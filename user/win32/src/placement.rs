//! Deferred window placement for same-parent windows on this GUI queue.
use crate::*;
use alloc::vec::Vec;
use window::Position;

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

pub(super) fn supported(w: Window, after: Handle, flags: u32) -> bool {
    // HWND_NOTOPMOST leaves an ordinary non-topmost window in place.
    let unchanged = flags & 4 != 0
        || (after == (-2isize) as Handle && w.style & 0x40000000 == 0 && w.exstyle & 8 == 0);
    unchanged && flags & 0x10 != 0 && flags & !0x5bf == 0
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
    if !supported(w, after, flags) {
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
    unsafe { apply(core::slice::from_mut(&mut position)) }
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
        requests[i] = abi::Placement {
            window: window as u32,
            position: abi::MoveWindow {
                x: pos.x,
                y: pos.y,
                width: pos.width,
                height: pos.height,
                repaint: mode
                    | u32::from(pos.flags & 8 == 0)
                    | if pos.flags & 0x80 != 0 {
                        abi::MOVE_DISCARD
                    } else {
                        0
                    },
            },
        };
    }
    let unchanged = |pos: &Position| pos.flags & 0xa3 == 3;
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
        if request.position.repaint & abi::MOVE_CLIENT_ONLY != 0 {
            unsafe { change_window(pos.window, |w| w.full_client = true) };
        }
    }
    for pos in items {
        let window = pos.window;
        unsafe {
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
