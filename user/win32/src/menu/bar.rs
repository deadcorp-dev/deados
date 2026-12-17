//! Single-row nonclient menu bar. Menu objects and interaction remain USER-owned;
//! the kernel only reserves its band and clips the drawing context to that band.
use super::{DISABLED, DestroyMenu, SEPARATOR, TrackPopupMenu, edit, snapshot};
use crate::*;
use alloc::vec::Vec;
use core::ptr;

pub(crate) fn can_attach(menu: Handle) -> Result<(), u32> {
    let value = snapshot(menu)?;
    if value.popup || value.parent != 0 || value.attached != 0 {
        return Err(1401);
    }
    Ok(())
}

pub(crate) unsafe fn attach(window: Handle, menu: Handle, notify: bool) -> Result<(), u32> {
    let record = unsafe { window_record(window) }.ok_or(1400u32)?;
    if record.style & 0x40000000 != 0
        || record.style & WS_CAPTION != WS_CAPTION
        || record.exstyle & 0x200 != 0
    {
        return Err(50);
    }
    if record.menu == menu {
        return Ok(());
    }
    if menu != 0 {
        can_attach(menu)?;
    }
    if (record.menu == 0) != (menu == 0)
        && native(abi::SET_MENU_BAR, window as u64, u64::from(menu != 0), 0) != 1
    {
        return Err(8);
    }
    if record.menu != 0 {
        edit(record.menu, |m| m.attached = 0)?;
    }
    unsafe {
        change_window(window, |w| {
            w.menu = menu;
            w.menu_selected = -1;
        });
    }
    if menu != 0 {
        edit(menu, |m| m.attached = window)?;
    }
    if notify {
        let mut client = Rect::default();
        unsafe {
            if GetClientRect(window, &mut client) != 0 {
                let dimensions =
                    (client.right as u32 & 65535) | ((client.bottom as u32 & 65535) << 16);
                SendMessageW(window, 5, 0, dimensions as isize);
            }
            if window_record(window).is_some() {
                InvalidateRect(window, ptr::null(), 1);
                if menu != 0 {
                    DrawMenuBar(window);
                }
            }
        }
    }
    Ok(())
}

/// Called after the final WM_NCDESTROY callback; detach first so DestroyMenu
/// cannot recurse through the HWND being retired.
pub(crate) unsafe fn release_window(window: Handle) {
    if let Some(record) = unsafe { window_record(window) } {
        if record.menu != 0 {
            unsafe {
                change_window(window, |w| {
                    w.menu = 0;
                    w.menu_selected = -1;
                });
            }
            let _ = edit(record.menu, |m| m.attached = 0);
            unsafe {
                DestroyMenu(record.menu);
            }
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetMenu(window: Handle, menu: Handle) -> i32 {
    match unsafe { attach(window, menu, true) } {
        Ok(()) => 1,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenu(window: Handle) -> Handle {
    unsafe { window_record(window) }.map_or(0, |w| w.menu)
}

fn caption_rect(window: Handle) -> Option<Rect> {
    let record = unsafe { window_record(window) }?;
    if record.menu == 0 {
        return None;
    }
    let mut rect = Rect::default();
    if unsafe { GetWindowRect(window, &mut rect) } == 0 {
        return None;
    }
    let border = abi::FRAME_BORDER;
    let top = rect.top + border + abi::CAPTION_HEIGHT;
    Some(Rect {
        left: rect.left + border,
        right: rect.right - border,
        top,
        bottom: top + abi::MENU_BAR_HEIGHT,
    })
}
fn item_rects(window: Handle) -> Result<Vec<Rect>, u32> {
    let record = unsafe { window_record(window) }.ok_or(1400u32)?;
    let menu = snapshot(record.menu)?;
    let mut x = 2i32;
    let mut rects = Vec::new();
    rects
        .try_reserve_exact(menu.items.len())
        .map_err(|_| 8u32)?;
    let font = unsafe { GetStockObject(17) };
    for item in &menu.items {
        let width = if item.flags & super::OWNERDRAW != 0 {
            let mut measure = deados_bindings::MeasureItem {
                control_type: 1,
                control_id: 0,
                item_id: item.id,
                width: 0,
                height: abi::MENU_BAR_HEIGHT as u32,
                data: item.data,
            };
            unsafe { SendMessageW(window, 0x2c, 0, (&raw mut measure) as isize) };
            if unsafe { GetMenu(window) } != record.menu || measure.width > 8192 {
                return Err(87);
            }
            // The fixed 96-DPI menu bar includes side margins outside
            // the owner's measured content (68 -> 82 on Windows 26100).
            measure.width as i32 + 14
        } else {
            let mut visible = [0u16; 512];
            let count = controls::display_text(&item.text, false, &mut visible);
            let packet = abi::Text {
                text: visible.as_ptr() as u64,
                units: count as u32,
                ..abi::Text::default()
            };
            let mut size = Size::default();
            if native(
                abi::FONT_EXTENT,
                font as u64,
                (&raw const packet) as u64,
                (&raw mut size) as u64,
            ) == u64::MAX
            {
                return Err(87);
            }
            (size.width + 12).max(18)
        };
        let right = x.checked_add(width).ok_or(8u32)?;
        rects.push(Rect {
            left: x,
            right,
            top: 0,
            bottom: abi::MENU_BAR_HEIGHT - 1,
        });
        x = right;
    }
    if let Some(first) = menu.items.iter().position(|i| i.flags & super::RIGHT_JUSTIFY != 0) {
        let bar = caption_rect(window).ok_or(1400u32)?;
        let offset = (bar.right - bar.left - x - 2).max(0);
        for rect in &mut rects[first..] {
            rect.left += offset;
            rect.right += offset;
        }
    }
    Ok(rects)
}
pub(super) fn screen_rect(window: Handle, index: usize) -> Option<Rect> {
    let area = caption_rect(window)?;
    let cell = *item_rects(window).ok()?.get(index)?;
    let left = area.left + cell.left;
    let right = (area.left + cell.right).min(area.right);
    (left < right).then_some(Rect {
        left,
        right,
        top: area.top + cell.top,
        bottom: area.top + cell.bottom,
    })
}

fn hit(window: Handle, x: i32, y: i32) -> Option<usize> {
    let area = caption_rect(window)?;
    if x < area.left || x >= area.right || y < area.top || y >= area.bottom {
        return None;
    }
    item_rects(window)
        .ok()?
        .iter()
        .position(|r| x - area.left >= r.left && x - area.left < r.right)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawMenuBar(window: Handle) -> i32 {
    let Some(record) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    if record.menu == 0 {
        return 1;
    }
    let Ok(menu) = snapshot(record.menu) else {
        return 0;
    };
    let Some(area) = caption_rect(window) else {
        return 0;
    };
    let Ok(rects) = item_rects(window) else {
        return 0;
    };
    let dc = native(abi::MENU_DC, window as u64, 0, 0) as Handle;
    if dc == 0 || dc == usize::MAX {
        return 0;
    }
    unsafe {
        let old = SelectObject(dc, GetStockObject(17));
        let bounds = Rect {
            left: 0,
            top: 0,
            right: area.right - area.left,
            bottom: abi::MENU_BAR_HEIGHT,
        };
        FillRect(dc, &bounds, GetSysColorBrush(4));
        for (i, (item, r)) in menu.items.iter().zip(rects).enumerate() {
            let selected = record.menu_selected == i as i32;
            let disabled = item.flags & DISABLED != 0;
            let mut cell = Rect {
                right: r.right.min(bounds.right),
                ..r
            };
            if cell.right <= cell.left {
                break;
            }
            if item.flags & super::OWNERDRAW != 0 {
                let info = deados_bindings::DrawItem {
                    control_type: 1,
                    control_id: 0,
                    item_id: item.id,
                    action: 1,
                    state: u32::from(selected) | (item.flags & 3) << 1 | (item.flags & 8),
                    window: record.menu as _,
                    dc: dc as _,
                    rect: deados_bindings::Rect {
                        left: cell.left, top: cell.top, right: cell.right, bottom: cell.bottom,
                    },
                    data: item.data,
                };
                SendMessageW(window, 0x2b, 0, (&raw const info) as isize);
                if GetMenu(window) != record.menu {
                    break;
                }
                continue;
            }
            if selected {
                FillRect(dc, &cell, GetSysColorBrush(13));
            }
            SetTextColor(
                dc,
                GetSysColor(if disabled {
                    17
                } else if selected {
                    14
                } else {
                    7
                }),
            );
            SetBkColor(dc, GetSysColor(if selected { 13 } else { 4 }));
            cell.left += 6;
            cell.right = (cell.right - 5).max(cell.left);
            DrawTextW(
                dc,
                item.text.as_ptr(),
                item.text.len() as i32,
                &mut cell,
                0x20 | 4,
            );
        }
        if old != 0 {
            SelectObject(dc, old);
        }
        ReleaseDC(window, dc);
    }
    1
}
fn enabled(menu: Handle, index: usize) -> bool {
    snapshot(menu)
        .ok()
        .and_then(|m| m.items.get(index).cloned())
        .is_some_and(|item| item.flags & (DISABLED | SEPARATOR) == 0)
}
fn select(window: Handle, index: i32) {
    unsafe {
        change_window(window, |w| w.menu_selected = index);
        DrawMenuBar(window);
    }
}
// The current profile has one GUI thread per process. A popup requests a
// different menu-bar item, unwinds its nested tracking contexts, and lets
// this loop reopen the adjacent menu without recursive popup tracking.
static mut TRACKING: Handle = 0;
static mut NEXT: Option<usize> = None;

fn request(window: Handle, index: usize) -> bool {
    let Some(record) = (unsafe { window_record(window) }) else {
        return false;
    };
    if record.menu_selected == index as i32 || !enabled(record.menu, index) {
        return false;
    }
    unsafe {
        NEXT = Some(index);
        super::EndMenu();
    }
    true
}
pub(super) fn switch_at(x: i32, y: i32) -> bool {
    let window = unsafe { TRACKING };
    if window == 0 {
        return false;
    }
    hit(window, x, y).is_some_and(|index| request(window, index))
}
pub(super) fn switch_step(step: i32) -> bool {
    let window = unsafe { TRACKING };
    if window == 0 {
        return false;
    }
    let Some(record) = (unsafe { window_record(window) }) else {
        return false;
    };
    let Ok(menu) = snapshot(record.menu) else {
        return false;
    };
    let len = menu.items.len() as i32;
    if len == 0 {
        return false;
    }
    (1..=len).any(|offset| {
        request(
            window,
            (record.menu_selected + step * offset).rem_euclid(len) as usize,
        )
    })
}
unsafe fn open(window: Handle, mut index: usize) {
    if unsafe { TRACKING } != 0 {
        return;
    }
    loop {
        let Some(record) = (unsafe { window_record(window) }) else {
            break;
        };
        let Ok(menu) = snapshot(record.menu) else {
            break;
        };
        let Some(item) = menu.items.get(index) else {
            break;
        };
        if item.flags & (DISABLED | SEPARATOR) != 0 {
            break;
        }
        let Some(area) = caption_rect(window) else {
            break;
        };
        let Ok(rects) = item_rects(window) else {
            break;
        };
        let Some(rect) = rects.get(index) else {
            break;
        };
        select(window, index as i32);
        if item.submenu != 0 {
            unsafe {
                TRACKING = window;
                NEXT = None;
            }
            let command = unsafe {
                TrackPopupMenu(
                    item.submenu,
                    0x100,
                    area.left + rect.left,
                    area.bottom,
                    0,
                    window,
                    ptr::null(),
                )
            };
            let next = unsafe {
                let next = NEXT;
                NEXT = None;
                TRACKING = 0;
                next
            };
            if unsafe { window_record(window) }.is_none() {
                break;
            }
            if command != 0 {
                unsafe {
                    PostMessageW(window, 0x111, command as usize & 65535, 0);
                }
                break;
            }
            if let Some(next) = next {
                index = next;
                continue;
            }
            break;
        } else {
            unsafe {
                PostMessageW(window, 0x111, item.id as usize & 65535, 0);
            }
            break;
        }
    }
    if unsafe { window_record(window) }.is_some() {
        select(window, -1);
    }
}
pub(crate) unsafe fn nonclient(window: Handle, msg: u32, wp: usize, lp: isize) -> Option<isize> {
    let record = unsafe { window_record(window) }?;
    if record.menu == 0 {
        return None;
    }
    let (x, y) = (i32::from(lp as i16), i32::from((lp >> 16) as i16));
    match msg {
        0x84 if hit(window, x, y).is_some() => Some(5),
        0x85 => {
            unsafe {
                DrawMenuBar(window);
            };
            Some(0)
        }
        0xa1 if wp == 5 => {
            if let Some(i) = hit(window, x, y).filter(|i| enabled(record.menu, *i)) {
                select(window, i as i32);
            }
            Some(0)
        }
        0xa2 if wp == 5 => {
            if let Some(i) = hit(window, x, y).filter(|i| record.menu_selected == *i as i32) {
                unsafe { open(window, i) }
            } else {
                select(window, -1);
            }
            Some(0)
        }
        0x1f => {
            if unsafe { TRACKING } != window {
                select(window, -1);
            }
            None
        }
        _ => None,
    }
}
fn root(mut window: Handle) -> Option<Handle> {
    loop {
        let record = unsafe { window_record(window) }?;
        if record.style & 0x40000000 == 0 {
            return (record.menu != 0).then_some(window);
        }
        window = record.parent;
    }
}
fn mnemonic(item: &super::Item, unit: u16) -> bool {
    let mut i = 0;
    let fold = |u: u16| if (65..=90).contains(&u) { u + 32 } else { u };
    while i + 1 < item.text.len() {
        if item.text[i] == 38 {
            i += 1;
            if item.text[i] != 38 {
                return fold(item.text[i]) == fold(unit);
            }
        }
        i += 1;
    }
    false
}
/// The dialog manager consults menu mnemonics before dialog accelerators.
pub(crate) unsafe fn key(message: &Message) -> bool {
    if !matches!(message.message, 0x100 | 0x104 | 0x105 | 0x106) {
        return false;
    }
    let Some(window) = root(message.window as Handle) else {
        return false;
    };
    let Some(record) = (unsafe { window_record(window) }) else {
        return false;
    };
    let Ok(menu) = snapshot(record.menu) else {
        return false;
    };
    let key = message.wparam as u32;
    if message.message == 0x106 {
        if let Some(index) = menu
            .items
            .iter()
            .position(|item| item.flags & DISABLED == 0 && mnemonic(item, key as u16))
        {
            unsafe { open(window, index) };
            return true;
        }
        return false;
    }
    if (message.message == 0x104 && key == 121) || (message.message == 0x105 && key == 18) {
        if record.menu_selected >= 0 {
            select(window, -1);
        } else if let Some(i) = menu
            .items
            .iter()
            .position(|i| i.flags & (DISABLED | SEPARATOR) == 0)
        {
            select(window, i as i32);
        }
        return true;
    }
    if message.message != 0x100 || record.menu_selected < 0 {
        return false;
    }
    let index = record.menu_selected as usize;
    match key {
        37 | 39 => {
            let length = menu.items.len();
            if length > 0 {
                for offset in 1..=length {
                    let next = if key == 39 {
                        (index + offset) % length
                    } else {
                        (index + length - offset) % length
                    };
                    if enabled(record.menu, next) {
                        select(window, next as i32);
                        break;
                    }
                }
            }
            true
        }
        13 | 40 => {
            unsafe { open(window, index) };
            true
        }
        27 => {
            select(window, -1);
            true
        }
        _ => false,
    }
}

#[repr(C)]
pub struct BarInfo {
    size: u32,
    rect: Rect,
    menu: Handle,
    window: Handle,
    focus: u32,
}
const _: () = {
    assert!(size_of::<BarInfo>() == if size_of::<Handle>() == 8 { 48 } else { 32 });
    assert!(core::mem::offset_of!(BarInfo, menu) == if size_of::<Handle>() == 8 { 24 } else { 20 });
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuBarInfo(
    h: Handle,
    object: i32,
    item: i32,
    out: *mut BarInfo,
) -> i32 {
    let Some(info) = (unsafe { out.as_mut() }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    if info.size as usize != size_of::<BarInfo>() || item < 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    if object != -3 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Some(record) = (unsafe { window_record(h) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    let Some(rect) = (if item == 0 {
        caption_rect(h)
    } else {
        screen_rect(h, (item - 1) as usize)
    }) else {
        return 0;
    };
    if record.menu == 0 {
        return 0;
    }
    info.rect = rect;
    info.menu = record.menu;
    info.window = 0;
    info.focus = u32::from(record.menu_selected >= 0)
        | (u32::from(record.menu_selected >= 0 && (item == 0 || item - 1 == record.menu_selected))
            << 1);
    1
}
