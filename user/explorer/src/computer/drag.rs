//! File transfers within one browser. The browser captures the pointer
//! only for writable directory rows, leaving headers and scrollbars alone.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Folder(usize),
    Parent,
}

pub(super) struct Gesture {
    start: (i32, i32),
    deferred: Option<(Handle, usize, isize)>,
    motion: Option<isize>,
    target: Option<Target>,
    copy: bool,
}

impl Gesture {
    pub(super) fn over(&self, target: Target) -> bool {
        self.target == Some(target)
    }

    pub(super) fn status(&self, b: &Browser) -> Option<String> {
        self.motion?;
        let action = if self.copy { "Copy" } else { "Move" };
        let destination = match self.target {
            Some(Target::Folder(i)) => &b.rows.get(i)?.name,
            Some(Target::Parent) => "parent folder",
            None => {
                return Some("Drop on a folder   |   Ctrl to copy   |   Esc to cancel".to_string());
            }
        };
        let n = b.marked.len();
        Some(format!(
            "{action} {n} item{} to {destination}",
            if n == 1 { "" } else { "s" }
        ))
    }
}

fn hit(w: Handle, b: &Browser, x: i32, y: i32) -> Option<usize> {
    if !b.details {
        return view::hit(w, b, x, y);
    }
    unsafe {
        let list = child(w, LIST);
        let mut info: ListHitTest = core::mem::zeroed();
        info.point = Point { x, y };
        MapWindowPoints(w, list, &mut info.point, 1);
        let index = SendMessageW(list, LVM_SUBITEMHITTEST, 0, (&raw mut info) as isize);
        (index >= 0 && (index as usize) < b.rows.len()).then_some(index as usize)
    }
}

// Intercept the press before the report control collapses a multiple
// selection. A plain click still goes through the normal control handler.
pub(super) fn press(w: Handle, msg: &Message) -> bool {
    unsafe {
        let Some(b) = (&*(&raw const STATE)).as_ref() else {
            return false;
        };
        if !b.writable
            || b.layout() != Layout::Folder
            || b.running.is_some()
            || msg.window != if b.details { child(w, LIST) } else { w }
            || !GetCapture().is_null()
        {
            return false;
        }
        let (x, y) = gui::coordinates(msg.lparam);
        let mut point = Point { x, y };
        if b.details {
            MapWindowPoints(msg.window, w, &mut point, 1);
        }
        let Some(i) = hit(w, b, point.x, point.y) else {
            return false;
        };
        let defer = b.marked.contains(&i)
            && GetKeyState(16) >= 0
            && (b.marked.len() > 1 || GetKeyState(17) < 0);
        SetFocus(msg.window);
        SetCapture(w);
        if GetCapture() != w {
            return false;
        }
        if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
            b.gesture = Some(Gesture {
                start: (point.x, point.y),
                motion: None,
                deferred: defer.then_some((msg.window, msg.wparam, msg.lparam)),
                target: None,
                copy: false,
            });
            return defer;
        }
        ReleaseCapture();
        false
    }
}

fn mark(w: Handle, target: Option<Target>, enabled: bool) {
    let Some(Target::Folder(i)) = target else {
        return;
    };
    unsafe {
        if (&*(&raw const STATE)).as_ref().is_some_and(|b| b.details) {
            let mut item: ListItem = core::mem::zeroed();
            item.state_mask = LVIS_DROPHILITED;
            if enabled {
                item.state = LVIS_DROPHILITED;
            }
            SendMessageW(
                child(w, LIST),
                LVM_SETITEMSTATE,
                i,
                (&raw const item) as isize,
            );
        }
    }
}

fn take(w: Handle) -> Option<Gesture> {
    unsafe {
        let gesture = (&mut *(&raw mut STATE)).as_mut()?.gesture.take()?;
        mark(w, gesture.target, false);
        if GetCapture() == w {
            ReleaseCapture();
        }
        InvalidateRect(w, null(), 0);
        Some(gesture)
    }
}

pub(super) fn cancel(w: Handle) {
    take(w);
}

// Modifier transitions can change the pending action without a mouse move.
// Use the last captured coordinates so the displayed action tracks release.
pub(super) fn key(w: Handle, key: usize) -> bool {
    let Some(gesture) = (unsafe { &*(&raw const STATE) })
        .as_ref()
        .and_then(|b| b.gesture.as_ref())
    else {
        return false;
    };
    if key == 27 {
        cancel(w);
    } else if matches!(key, 17 | 18) {
        if let Some(lp) = gesture.motion {
            pointer(w, 0x200, lp);
        }
    }
    true
}

pub(super) fn pointer(w: Handle, msg: u32, lp: isize) -> bool {
    unsafe {
        let Some(b) = (&*(&raw const STATE)).as_ref() else {
            return false;
        };
        let Some(g) = b.gesture.as_ref() else {
            return false;
        };
        // The original grid press still needs to update the selection.
        if msg == 0x201 {
            return false;
        }
        if matches!(msg, 0x215 | 0x204 | 0x203) || GetCapture() != w {
            cancel(w);
            return true;
        }
        if !matches!(msg, 0x200 | WM_LBUTTONUP) {
            return true;
        }
        let (x, y) = gui::coordinates(lp);
        if g.motion.is_none() && (x - g.start.0).abs() < 4 && (y - g.start.1).abs() < 4 {
            if msg == WM_LBUTTONUP {
                if let Some((window, wp, lp)) = take(w).and_then(|g| g.deferred) {
                    SendMessageW(window, 0x201, wp, lp);
                }
            }
            return true;
        }
        let copy = GetKeyState(17) < 0;
        let target = if b.marked.is_empty() || GetKeyState(18) < 0 {
            None
        } else if view::over_up(w, b, x, y)
            && b.directory
                .as_deref()
                .and_then(operations::parent)
                .is_some()
        {
            Some(Target::Parent)
        } else {
            hit(w, b, x, y)
                .filter(|&i| {
                    b.rows[i].directory
                        && b.rows[i].attributes & 0x400 == 0
                        && !b.marked.contains(&i)
                })
                .map(Target::Folder)
        };
        if msg == WM_LBUTTONUP {
            let path = match target {
                Some(Target::Folder(i)) => Some(b.rows[i].path.clone()),
                Some(Target::Parent) => b.directory.as_deref().and_then(operations::parent),
                None => None,
            };
            take(w);
            if let Some(path) = path {
                commands::change(w, PASTE, Some((path, !copy)));
            }
        } else {
            let changed = g.motion.is_none() || g.target != target || g.copy != copy;
            let old = g.target;
            if let Some(g) = (&mut *(&raw mut STATE))
                .as_mut()
                .and_then(|b| b.gesture.as_mut())
            {
                g.motion = Some(lp);
                g.target = target;
                g.copy = copy;
            }
            if !changed {
                return true;
            }
            if old != target {
                mark(w, old, false);
                mark(w, target, true);
            }
            InvalidateRect(w, null(), 0);
        }
        true
    }
}
