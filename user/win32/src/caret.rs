//! Each GUI thread owns at most one initially hidden system caret.
//! Visibility uses a per-caret hide count. The current solid and gray
//! carets invert client pixels on a visibility transition or move.
use crate::{Handle, Point, SetLastError, WINDOW_CAPACITY, local_slot, local_window};
#[derive(Clone, Copy)]
struct Caret {
    position: Point,
    size: Point,
    hidden: u32,
    gray: bool,
}
static mut CARETS: [Option<Caret>; WINDOW_CAPACITY] = [None; WINDOW_CAPACITY];
fn slot(index: usize) -> *mut Option<Caret> {
    unsafe { (&raw mut CARETS).cast::<Option<Caret>>().add(index) }
}
pub(super) fn release(index: usize) {
    unsafe { slot(index).write(None) }
}
fn current() -> Option<usize> {
    (0..WINDOW_CAPACITY).find(|&i| local_slot(i) && unsafe { slot(i).read().is_some() })
}
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateCaret(
    hwnd: Handle,
    bitmap: Handle,
    width: i32,
    height: i32,
) -> i32 {
    let hwnd = if hwnd == 0 {
        unsafe { crate::GetFocus() }
    } else {
        hwnd
    };
    let Some(i) = (0..WINDOW_CAPACITY).find(|&i| hwnd != 0 && local_window(i).id == hwnd) else {
        return fail(1400);
    };
    if bitmap > 1 {
        return fail(50);
    }
    if width < 0 || height < 0 {
        return fail(87);
    }
    if let Some(old) = current() {
        retire(old);
    }
    unsafe {
        slot(i).write(Some(Caret {
            position: Point { x: 0, y: 0 },
            size: Point {
                x: width.max(1),
                y: height.max(1),
            },
            hidden: 1,
            gray: bitmap == 1,
        }))
    };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyCaret() -> i32 {
    let Some(i) = current() else {
        return fail(5);
    };
    retire(i);
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCaretPos(x: i32, y: i32) -> i32 {
    let Some(i) = current() else {
        return fail(5);
    };
    if let Some(caret) = unsafe { &mut *slot(i) } {
        if caret.hidden == 0 {
            invert(i, *caret);
        }
        caret.position = Point { x, y };
        if caret.hidden == 0 {
            invert(i, *caret);
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCaretPos(out: *mut Point) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    let Some(c) = current().and_then(|i| unsafe { slot(i).read() }) else {
        return fail(5);
    };
    unsafe { out.write(c.position) };
    1
}

fn invert(i: usize, caret: Caret) {
    let h = local_window(i).id;
    let mut r = crate::Rect::default();
    unsafe {
        if crate::GetClientRect(h, &mut r) == 0 {
            return;
        }
        let dc = crate::GetDC(h);
        if dc == 0 {
            return;
        }
        let p = caret.position;
        for y in p.y.max(0)..p.y.saturating_add(caret.size.y).min(r.bottom) {
            for x in p.x.max(0)..p.x.saturating_add(caret.size.x).min(r.right) {
                if caret.gray && (x ^ y) & 1 != 0 {
                    continue;
                }
                let c = crate::GetPixel(dc, x, y);
                if c != u32::MAX {
                    crate::SetPixel(dc, x, y, c ^ 0xffffff);
                }
            }
        }
        crate::ReleaseDC(h, dc);
    }
}
fn retire(i: usize) {
    if let Some(caret) = unsafe { slot(i).read() }
        && caret.hidden == 0
    {
        invert(i, caret)
    }
    release(i);
}
fn visibility(hwnd: Handle, show: bool) -> i32 {
    let Some(i) = current() else { return fail(5) };
    if hwnd != 0 && local_window(i).id != hwnd {
        return fail(5);
    }
    let Some(caret) = (unsafe { &mut *slot(i) }) else {
        return fail(5);
    };
    let old = caret.hidden;
    caret.hidden = if show {
        old.saturating_sub(1)
    } else {
        old.saturating_add(1)
    };
    if (old == 0) != (caret.hidden == 0) {
        invert(i, *caret)
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShowCaret(hwnd: Handle) -> i32 {
    visibility(hwnd, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HideCaret(hwnd: Handle) -> i32 {
    visibility(hwnd, false)
}

pub(super) fn snapshot() -> Option<(Handle, crate::Rect, bool)> {
    let i = current()?;
    let c = unsafe { slot(i).read()? };
    let rect = crate::Rect {
        left: c.position.x,
        top: c.position.y,
        right: c.position.x.saturating_add(c.size.x),
        bottom: c.position.y.saturating_add(c.size.y),
    };
    Some((local_window(i).id, rect, c.hidden == 0))
}
