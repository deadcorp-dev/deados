//! Window services for the primary GUI queue.
use crate::*;
use alloc::vec::Vec;

// Outside the session's monotonically allocated HWND range. The desktop
// surface has no application window record, owner thread or procedure.
pub(super) const DESKTOP: Handle = 0x40000000;
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDesktopWindow() -> Handle {
    DESKTOP
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReplyMessage(result: isize) -> i32 {
    // No cross-thread synchronous sends enter this dispatcher. Posted
    // messages and direct calls to the local procedure have no waiting sender.
    let _ = result;
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MessageBeep(kind: u32) -> i32 {
    if !matches!(kind, 0 | 0x10 | 0x20 | 0x30 | 0x40 | u32::MAX) {
        return fail(87);
    }
    if native(abi::ALERT_TONE, 0, 0, 0) == 1 {
        1
    } else {
        fail(50)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AttachThreadInput(from: u32, to: u32, attach: i32) -> i32 {
    let status = native(
        abi::INPUT_LINK,
        from.into(),
        to.into(),
        u64::from(attach != 0),
    );
    if status == 0 {
        1
    } else {
        fail(u32::try_from(status).unwrap_or(87))
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetParent(window: Handle, parent: Handle) -> Handle {
    let Some(item) = (unsafe { window_record(window) }) else {
        return fail(1400) as Handle;
    };
    if parent == 0 || parent == DESKTOP || item.style & 0x40000000 == 0 {
        return fail(50) as Handle;
    }
    if unsafe { window_record(parent) }.is_none() {
        return fail(1400) as Handle;
    }
    let old = native(abi::REPARENT, window as u64, parent as u64, 0);
    if old == u64::MAX {
        return fail(87) as Handle;
    }
    unsafe { change_window(window, |w| w.parent = parent) };
    old as Handle
}

pub(super) unsafe fn sync_close(menu: Handle, enabled: bool) {
    for i in 0..WINDOW_CAPACITY {
        if !crate::local_slot(i) { continue; }
        let w = unsafe { (&raw mut WINDOWS).cast::<Window>().add(i) };
        if unsafe { (*w).id != 0 && (*w).system_menu == menu } {
            unsafe {
                (*w).close_enabled = enabled;
                native(abi::CLOSE_ENABLED, (*w).id as u64, u64::from(enabled), 0);
            }
            break;
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemMenu(window: Handle, revert: i32) -> Handle {
    let Some(w) = (unsafe { window_record(window) }) else {
        return fail(1400) as Handle;
    };
    if w.style & 0x80000 == 0 {
        return 0;
    }
    if revert != 0 {
        if w.system_menu != 0 {
            unsafe {
                sync_close(w.system_menu, w.default_close);
                change_window(window, |w| w.system_menu = 0);
                DestroyMenu(w.system_menu);
            }
        }
        return 0;
    }
    if w.system_menu != 0 && unsafe { IsMenu(w.system_menu) } != 0 {
        return w.system_menu;
    }
    let menu = unsafe { CreatePopupMenu() };
    if menu == 0 {
        return 0;
    }
    let minimized = unsafe { IsIconic(window) } != 0;
    let maximized = unsafe { IsZoomed(window) } != 0;
    for (id, label, enabled) in [
        (0xf120, "&Restore", minimized || maximized),
        (0xf010, "&Move", !maximized),
        (
            0xf000,
            "&Size",
            !minimized && !maximized && w.style & 0x40000 != 0,
        ),
        (0xf020, "Mi&nimize", !minimized && w.style & 0x20000 != 0),
        (0xf030, "Ma&ximize", !maximized && w.style & 0x10000 != 0),
        (0, "", true),
        (0xf060, "&Close\tAlt+F4", w.close_enabled),
    ] {
        let mut title = [0u16; 24];
        for (unit, c) in title.iter_mut().zip(label.encode_utf16()) {
            *unit = c;
        }
        let flags = if id == 0 {
            0x800
        } else if enabled {
            0
        } else {
            3
        };
        if unsafe { AppendMenuW(menu, flags, id, title.as_ptr()) } == 0 {
            unsafe { DestroyMenu(menu) };
            return 0;
        }
    }
    unsafe {
        change_window(window, |record| {
            record.system_menu = menu;
            record.default_close = w.close_enabled;
        })
    };
    menu
}

// One slot per local window. Never hold a reference across dispatch.
#[derive(Default)]
struct Pending {
    bands: Vec<Rect>,
    erase: bool,
    internal: bool,
}
static mut PAINT: [Pending; WINDOW_CAPACITY] = [const {
    Pending {
        bands: Vec::new(),
        erase: false,
        internal: false,
    }
}; WINDOW_CAPACITY];

fn slot(window: Handle) -> Result<*mut Pending, u32> {
    if window != 0 {
        for i in 0..WINDOW_CAPACITY {
            if crate::local_window(i).id == window {
                return Ok(unsafe { (&raw mut PAINT).cast::<Pending>().add(i) });
            }
        }
    }
    Err(1400)
}
pub(super) unsafe fn release(w: Window) {
    if let Ok(p) = slot(w.id) {
        unsafe { *p = Pending::default() }
    }
    if w.system_menu != 0 {
        unsafe { DestroyMenu(w.system_menu) };
    }
}
fn client(window: Handle) -> Result<Rect, u32> {
    let mut r = Rect::default();
    if unsafe { GetClientRect(window, &mut r) } == 0 {
        return Err(1400);
    }
    Ok(r)
}
fn pending(window: Handle) -> Result<Pending, u32> {
    let p = slot(window)?;
    match native(abi::PAINT_STATE, window as u64, 0, 0) {
        1 => Ok(Pending {
            bands: regions::rectangle(client(window)?)?,
            erase: true,
            internal: false,
        }),
        0 => {
            let src = unsafe { &*p };
            Ok(Pending {
                bands: regions::combine(&src.bands, &[client(window)?], 1)?,
                erase: src.erase,
                internal: src.internal,
            })
        }
        _ => Err(1400),
    }
}
fn store(window: Handle, state: Pending) -> Result<(), u32> {
    let p = slot(window)?;
    let action = if state.bands.is_empty() && !state.internal {
        2
    } else {
        1
    };
    if native(abi::PAINT_STATE, window as u64, action, 0) == u64::MAX {
        return Err(1816);
    }
    unsafe { *p = state };
    Ok(())
}
fn bounds(bands: &[Rect]) -> Rect {
    bands
        .iter()
        .copied()
        .reduce(|a, b| Rect {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
        .unwrap_or_default()
}

pub(super) unsafe fn begin(window: Handle, paint: *mut PaintStruct) -> Handle {
    let state = match pending(window) {
        Ok(p) => p,
        Err(e) => return fail(e) as Handle,
    };
    let area = bounds(&state.bands);
    let erase = state.erase && !state.bands.is_empty();
    unsafe { acquire(window, paint, area, Some(state.bands), erase) }
}

// Edit, ListBox, ComboBox and Button also redraw synchronously on state
// changes outside WM_PAINT. Each redraw replaces the full client surface,
// including its background, even when the update region is empty.
pub(super) fn redraw_control(window: Handle, paint: &mut PaintStruct) -> Handle {
    let Ok(area) = client(window) else { return 0 };
    unsafe { acquire(window, paint, area, None, false) }
}

unsafe fn acquire(
    window: Handle,
    paint: *mut PaintStruct,
    area: Rect,
    clip: Option<Vec<Rect>>,
    erase: bool,
) -> Handle {
    let dc = native(abi::BEGIN_PAINT, window as u64, 0, 0) as Handle;
    if dc == usize::MAX {
        return fail(6) as Handle;
    }
    let installed = clip.is_none_or(|bands| bitmap::begin_clip(dc, bands));
    if !installed || store(window, Pending::default()).is_err() {
        match native(abi::END_PAINT, window as u64, dc as u64, 0) {
            1 => bitmap::release_style(dc),
            2 if installed => bitmap::end_clip(dc),
            _ => {}
        }
        return fail(8) as Handle;
    }
    unsafe {
        *paint = PaintStruct::new();
        (*paint).dc = dc;
        (*paint).rect = area;
        if erase && SendMessageW(window, 0x14, dc, 0) == 0 {
            (*paint).erase = 1
        }
    }
    dc
}

fn erase_now(window: Handle, mut p: Pending) -> Result<(), u32> {
    if !p.erase || p.bands.is_empty() {
        return Ok(());
    }
    let clip = regions::combine(&p.bands, &[], 5)?;
    let dc = unsafe { GetDC(window) };
    if dc == 0 {
        return Err(6);
    }
    if !bitmap::begin_clip(dc, clip) {
        unsafe { ReleaseDC(window, dc) };
        return Err(8);
    }
    let result = (|| {
        // Transfer any full-window request into local bands before the
        // callback. A nested query must not start another erase.
        p.erase = false;
        store(window, p)?;
        if unsafe { SendMessageW(window, 0x14, dc, 0) } == 0 {
            if let Ok(ptr) = slot(window) {
                unsafe {
                    (*ptr).erase = !(*ptr).bands.is_empty();
                }
            }
        }
        Ok(())
    })();
    bitmap::end_clip(dc);
    unsafe { ReleaseDC(window, dc) };
    result
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUpdateRect(window: Handle, rect: *mut Rect, erase: i32) -> i32 {
    let p = match pending(window) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    if !rect.is_null() {
        unsafe { rect.write(bounds(&p.bands)) }
    }
    let dirty = !p.bands.is_empty();
    if erase != 0 {
        if let Err(e) = erase_now(window, p) {
            return fail(e);
        }
    }
    i32::from(dirty)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUpdateRgn(window: Handle, region: Handle, erase: i32) -> i32 {
    let p = match pending(window) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let kind = match unsafe { regions::assign(region, &p.bands) } {
        Ok(k) => k,
        Err(e) => return fail(e),
    };
    if erase != 0 {
        if let Err(e) = erase_now(window, p) {
            return fail(e);
        }
    }
    kind
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ValidateRect(window: Handle, rect: *const Rect) -> i32 {
    unsafe { RedrawWindow(window, rect, 0, 8) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UpdateWindow(window: Handle) -> i32 {
    unsafe { RedrawWindow(window, core::ptr::null(), 0, 0x100) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RedrawWindow(
    window: Handle,
    rect: *const Rect,
    region: Handle,
    flags: u32,
) -> i32 {
    // RDW_FRAME, RDW_NOFRAME and recursive child propagation require
    // separate nonclient and child update regions.
    if flags & !0x37f != 0 {
        return fail(50);
    }
    if flags & 9 == 9 {
        return fail(87);
    }
    let mut p = match pending(window) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    if flags & 9 != 0 {
        let area = match client(window) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let source = if region != 0 {
            unsafe { regions::snapshot(region) }
        } else if !rect.is_null() {
            let r = unsafe { *rect };
            if r.right <= r.left || r.bottom <= r.top {
                return 1;
            }
            regions::rectangle(r)
        } else {
            regions::rectangle(area)
        };
        let add = flags & 1 != 0;
        let result = source
            .and_then(|s| regions::combine(&s, &[area], 1))
            .and_then(|s| {
                if add && flags & 4 != 0 && !s.is_empty() {
                    p.erase = true;
                }
                regions::combine(&p.bands, &s, if add { 2 } else { 4 })
            });
        p.bands = match result {
            Ok(b) => b,
            Err(e) => return fail(e),
        };
    }
    if p.bands.is_empty() || flags & 0x20 != 0 {
        p.erase = false
    }
    if flags & 2 != 0 {
        p.internal = true
    }
    if flags & 16 != 0 {
        p.internal = false
    }
    let send = p.internal || !p.bands.is_empty();
    if flags & 0x3f != 0 {
        if let Err(e) = store(window, p) {
            return fail(e);
        }
    }
    if send && flags & 0x100 != 0 {
        unsafe { SendMessageW(window, WM_PAINT, 0, 0) };
    } else if send && flags & 0x200 != 0 {
        if let Err(e) = pending(window).and_then(|p| erase_now(window, p)) {
            return fail(e);
        }
    }
    1
}
