//! Common control subclass chains belong to the owning window thread.
//! A callback can send a nested message, remove itself, or destroy the window.
use crate::{Handle, SetLastError, WINDOW_CAPACITY, WindowProc, change_window, local_window};
type Callback = unsafe extern "system" fn(Handle, u32, usize, isize, usize, usize) -> isize;
#[derive(Clone, Copy)]
struct Entry {
    proc: Callback,
    id: usize,
    data: usize,
    order: u64,
}
#[derive(Clone, Copy)]
struct Chain {
    base: Option<WindowProc>,
    entries: [Option<Entry>; 16],
    next: u64,
    active: Option<u64>,
}
const EMPTY: Chain = Chain {
    base: None,
    entries: [None; 16],
    next: 1,
    active: None,
};
static mut CHAINS: [Chain; WINDOW_CAPACITY] = [EMPTY; WINDOW_CAPACITY];

// The owner publishes an empty slot before releasing the corresponding HWND.
pub(super) fn release(index: usize) {
    unsafe {
        (&raw mut CHAINS).cast::<Chain>().add(index).write(EMPTY);
    }
}
fn chain(hwnd: Handle) -> Option<*mut Chain> {
    if hwnd == 0 {
        return None;
    }
    let i = (0..WINDOW_CAPACITY).find(|&i| local_window(i).id == hwnd)?;
    Some(unsafe { (&raw mut CHAINS).cast::<Chain>().add(i) })
}
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowSubclass(
    hwnd: Handle,
    callback: Option<Callback>,
    id: usize,
    data: usize,
) -> i32 {
    let Some(proc) = callback else {
        return fail(87);
    };
    let Some(p) = chain(hwnd) else {
        return fail(1400);
    };
    let c = unsafe { &mut *p };
    for slot in c.entries.iter_mut().flatten() {
        if slot.id == id && core::ptr::fn_addr_eq(slot.proc, proc) {
            slot.data = data;
            return 1;
        }
    }
    let Some(empty) = c.entries.iter_mut().find(|e| e.is_none()) else {
        return fail(8);
    };
    let Some(next) = c.next.checked_add(1) else {
        return fail(8);
    };
    if c.base.is_none() {
        unsafe { change_window(hwnd, |w| c.base = w.procedure.replace(dispatch)) };
    }
    *empty = Some(Entry {
        proc,
        id,
        data,
        order: c.next,
    });
    c.next = next;
    1
}
fn restore(hwnd: Handle, c: &mut Chain) {
    if c.active.is_none() && c.entries.iter().all(Option::is_none) {
        // A later GWLP_WNDPROC hook may still chain through our dispatcher.
        unsafe {
            change_window(hwnd, |w| {
                if w.procedure
                    .is_some_and(|p| core::ptr::fn_addr_eq(p, dispatch as WindowProc))
                {
                    w.procedure = c.base.take();
                }
            })
        };
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemoveWindowSubclass(
    hwnd: Handle,
    callback: Option<Callback>,
    id: usize,
) -> i32 {
    let Some(proc) = callback else {
        return fail(87);
    };
    let Some(p) = chain(hwnd) else {
        return fail(1400);
    };
    let c = unsafe { &mut *p };
    let Some(slot) = c
        .entries
        .iter_mut()
        .find(|s| s.is_some_and(|e| e.id == id && core::ptr::fn_addr_eq(e.proc, proc)))
    else {
        return 0;
    };
    *slot = None;
    restore(hwnd, c);
    1
}
unsafe extern "system" fn dispatch(hwnd: Handle, msg: u32, w: usize, l: isize) -> isize {
    unsafe { invoke(hwnd, msg, w, l, u64::MAX) }
}
unsafe fn invoke(hwnd: Handle, msg: u32, w: usize, l: isize, before: u64) -> isize {
    let Some(p) = chain(hwnd) else {
        return 0;
    };
    // Keep only copies across the application callback, never a borrow.
    let entry = unsafe { (*p).entries }
        .into_iter()
        .flatten()
        .filter(|e| e.order < before)
        .max_by_key(|e| e.order);
    let Some(e) = entry else {
        let base = unsafe { (*p).base };
        return unsafe { crate::window::CallWindowProcW(base, hwnd, msg, w, l) };
    };
    let previous = unsafe { (*p).active.replace(e.order) };
    let result = unsafe { (e.proc)(hwnd, msg, w, l, e.id, e.data) };
    if chain(hwnd) == Some(p) {
        unsafe {
            (*p).active = previous;
            restore(hwnd, &mut *p);
        }
    }
    result
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DefSubclassProc(hwnd: Handle, msg: u32, w: usize, l: isize) -> isize {
    let Some(before) = chain(hwnd).and_then(|p| unsafe { (*p).active }) else {
        return unsafe { crate::DefWindowProcW(hwnd, msg, w, l) };
    };
    unsafe { invoke(hwnd, msg, w, l, before) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowSubclass(
    hwnd: Handle,
    callback: Option<Callback>,
    id: usize,
    data: *mut usize,
) -> i32 {
    let Some(proc) = callback else {
        return fail(87);
    };
    let Some(p) = chain(hwnd) else {
        return fail(1400);
    };
    for slot in unsafe { &*p }.entries.iter().flatten() {
        if slot.id == id && core::ptr::fn_addr_eq(slot.proc, proc) {
            if !data.is_null() {
                unsafe { data.write(slot.data) }
            }
            return 1;
        }
    }
    0
}
