//! Shared popup interaction. Menu data, keyboard/mouse handling and HWND
//! lifetime belong to USER; callers receive ordinary menu notifications.
use super::{DISABLED, Item, Menu, OWNERDRAW, SEPARATOR, any_menus, edit, snapshot};
use crate::*;
use alloc::vec::Vec;
use core::{cell::UnsafeCell, ptr};

const PADDING: i32 = 3;
const ROW: i32 = 18;
const SWITCH_TIMER: usize = 0x4d454e57;
const SCROLL_TIMER: usize = 0x4d454e56;
static mut CLASS: u16 = 0;
static mut FONT: Handle = 0;
static mut BOLD: Handle = 0;
static mut ACTIVE: *mut Track = ptr::null_mut();
#[repr(C)]
pub struct TrackParameters {
    pub size: u32,
    pub exclude: Rect,
}
#[derive(Clone, Copy)]
struct Track {
    menu: Handle,
    owner: Handle,
    measured: [u16; 256],
    flags: u32,
    window: Handle,
    selected: Option<usize>,
    scroll: usize,
    width: i32,
    height: i32,
    done: bool,
    back: bool,
    command: u32,
    error: u32,
    open: bool,
    notify: bool,
    mouse: bool,
    suspended: bool,
    scroll_direction: i32,
    last_point: Option<(i32, i32)>,
    switch_at: Option<(i32, i32)>,
    parent: *mut Track,
}
#[derive(Clone, Copy)]
struct Outcome {
    command: u32,
    back: bool,
}
unsafe fn read(pointer: *mut Track) -> Track {
    unsafe { pointer.read() }
}
// Every mutable reference ends before a callback, message send or GUI call.
unsafe fn update<T>(pointer: *mut Track, f: impl FnOnce(&mut Track) -> T) -> T {
    f(unsafe { &mut *pointer })
}
struct ActiveGuard {
    previous: *mut Track,
    suspended: bool,
}
impl ActiveGuard {
    unsafe fn enter(current: *mut Track) -> Self {
        let previous = unsafe { ACTIVE };
        let suspended = if previous.is_null() {
            false
        } else {
            unsafe { read(previous) }.suspended
        };
        if !previous.is_null() {
            unsafe { update(previous, |t| t.suspended = true) };
        }
        unsafe { ACTIVE = current };
        Self {
            previous,
            suspended,
        }
    }
}
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        unsafe {
            ACTIVE = self.previous;
            if !self.previous.is_null() {
                update(self.previous, |t| t.suspended = self.suspended);
            }
        }
    }
}
pub(super) fn release_unused_font() {
    if !any_menus() {
        unsafe {
            if FONT != 0 {
                DeleteObject(FONT);
                FONT = 0;
            }
            if BOLD != 0 {
                DeleteObject(BOLD);
                BOLD = 0;
            }
        }
    }
}
fn font(bold: bool) -> Result<Handle, u32> {
    unsafe {
        let existing = if bold { BOLD } else { FONT };
        if existing != 0 {
            return Ok(existing);
        }
        const FAMILY: [u16; 7] = abi::ascii_wide("Tahoma\0");
        let value = CreateFontW(
            -11,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            FAMILY.as_ptr(),
        );
        if value == 0 {
            return Err(GetLastError());
        }
        if bold {
            BOLD = value;
        } else {
            FONT = value;
        }
        Ok(value)
    }
}
fn row_height(item: &Item) -> i32 {
    if item.flags & SEPARATOR != 0 { 9 } else { ROW }
}
fn measured_height(track: Track, item: &Item, index: usize) -> i32 {
    if item.flags & OWNERDRAW != 0 {
        i32::from(track.measured.get(index).copied().unwrap_or(0)).max(1)
    } else {
        row_height(item)
    }
}

fn selectable(item: &Item) -> bool {
    item.flags & (SEPARATOR | DISABLED) == 0
}
fn visual(text: &[u16]) -> Vec<u16> {
    let mut result = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if text[at] == 38 {
            if text.get(at + 1) == Some(&38) {
                result.push(38);
                at += 2;
            } else {
                at += 1;
            }
        } else {
            result.push(text[at]);
            at += 1;
        }
    }
    result
}
fn dimensions(window: Handle, owner: Handle, menu: &Menu) -> Result<(i32, i32, [u16; 256]), u32> {
    unsafe {
        let dc = GetDC(window);
        if dc == 0 {
            return Err(GetLastError());
        }
        let result = (|| {
            let mut width = 100;
            let mut height = PADDING * 2;
            let mut measured = [0u16; 256];
            for (index, item) in menu.items.iter().enumerate() {
                if item.flags & OWNERDRAW != 0 {
                    let mut info = deados_bindings::MeasureItem {
                        control_type: 1,
                        control_id: 0,
                        item_id: item.id,
                        width: 0,
                        height: 0,
                        data: item.data,
                    };
                    if SendMessageW(owner, 0x2c, 0, (&raw mut info) as isize) == 0
                        || !(1..=8192).contains(&info.width)
                        || !(1..=8192).contains(&info.height)
                    {
                        return Err(87);
                    }
                    measured[index] = info.height as u16;
                    width = width.max(info.width as i32 + PADDING * 2);
                    height += info.height as i32;
                    continue;
                }
                height += row_height(item);
                let face = font(item.flags & 0x1000 != 0)?;
                let old = SelectObject(dc, face);
                let split = item.text.iter().position(|u| *u == 9);
                let label = visual(&item.text[..split.unwrap_or(item.text.len())]);
                let mut size = Size::default();
                let ok = GetTextExtentPoint32W(dc, label.as_ptr(), label.len() as i32, &mut size);
                let mut required = size.width + 48;
                if let Some(at) = split {
                    let tail = &item.text[at + 1..];
                    let mut shortcut = Size::default();
                    if GetTextExtentPoint32W(dc, tail.as_ptr(), tail.len() as i32, &mut shortcut)
                        == 0
                    {
                        SelectObject(dc, old);
                        return Err(GetLastError());
                    }
                    required += shortcut.width + 24;
                }
                SelectObject(dc, old);
                if ok == 0 {
                    return Err(GetLastError());
                }
                width = width.max(required);
            }
            Ok((width, height, measured))
        })();
        ReleaseDC(window, dc);
        result
    }
}
fn rectangle(track: Track, menu: &Menu, index: usize) -> Option<Rect> {
    if index < track.scroll {
        return None;
    }
    let mut top = PADDING;
    for (i, item) in menu.items.iter().enumerate().skip(track.scroll) {
        let bottom = top + measured_height(track, item, i);
        if bottom > track.height - PADDING {
            return None;
        }
        if i == index {
            return Some(Rect {
                left: if item.flags & OWNERDRAW != 0 {
                    PADDING
                } else {
                    5
                },
                top,
                right: track.width
                    - if item.flags & OWNERDRAW != 0 {
                        PADDING
                    } else {
                        1
                    },
                bottom,
            });
        }
        top = bottom;
    }
    None
}
pub(super) fn screen_rect(handle: Handle, menu: &Menu, index: usize) -> Option<Rect> {
    // The tracker stack lives for the duration of the nested popup loops.
    let mut at = unsafe { ACTIVE };
    while !at.is_null() {
        let track = unsafe { read(at) };
        if track.menu == handle && track.window != 0 {
            let row = rectangle(track, menu, index)?;
            let mut bounds = Rect::default();
            if unsafe { GetWindowRect(track.window, &mut bounds) } == 0 {
                return None;
            }
            return Some(Rect {
                left: bounds.left + row.left,
                right: bounds.left + row.right,
                top: bounds.top + row.top,
                bottom: bounds.top + row.bottom,
            });
        }
        at = track.parent;
    }
    None
}

fn hit(track: Track, menu: &Menu, x: i32, y: i32) -> Option<usize> {
    (0..menu.items.len()).find(|i| {
        rectangle(track, menu, *i)
            .is_some_and(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    })
}
unsafe fn select(pointer: *mut Track, index: Option<usize>, mouse: bool) {
    let current = unsafe { read(pointer) };
    if current.selected == index && current.mouse == mouse {
        return;
    }
    unsafe {
        update(pointer, |t| {
            t.selected = index;
            t.mouse = mouse;
            t.notify = true;
        })
    };
    let value = match snapshot(current.menu) {
        Ok(m) => m,
        Err(_) => return,
    };
    if let Some(index) = index {
        unsafe {
            update(pointer, |t| {
                if index < t.scroll {
                    t.scroll = index;
                }
                while rectangle(*t, &value, index).is_none() && t.scroll < index {
                    t.scroll += 1;
                }
            })
        };
    }
    unsafe {
        InvalidateRect(current.window, ptr::null(), 0);
    }
    if mouse
        && index
            .and_then(|i| value.items.get(i))
            .is_some_and(|i| i.submenu != 0 && selectable(i))
    {
        unsafe {
            update(pointer, |t| t.open = true);
        }
    }
}
unsafe fn advance(pointer: *mut Track, direction: i32) {
    let current = unsafe { read(pointer) };
    let Ok(menu) = snapshot(current.menu) else {
        return;
    };
    let length = menu.items.len();
    if length == 0 {
        return;
    }
    let mut next = current
        .selected
        .unwrap_or(if direction > 0 { length - 1 } else { 0 });
    for _ in 0..length {
        next = if direction > 0 {
            (next + 1) % length
        } else {
            (next + length - 1) % length
        };
        if selectable(&menu.items[next]) {
            unsafe { select(pointer, Some(next), false) };
            return;
        }
    }
}
unsafe fn activate(pointer: *mut Track) {
    let current = unsafe { read(pointer) };
    let Ok(menu) = snapshot(current.menu) else {
        return;
    };
    let Some(item) = current.selected.and_then(|i| menu.items.get(i)) else {
        return;
    };
    if !selectable(item) {
        return;
    }
    unsafe {
        update(pointer, |t| {
            if item.submenu != 0 {
                t.open = true;
            } else {
                t.command = item.id;
                t.done = true;
            }
        })
    };
}
fn mnemonic(item: &Item) -> Option<u16> {
    let mut at = 0;
    while at < item.text.len() {
        if item.text[at] == 38 {
            if item.text.get(at + 1) == Some(&38) {
                at += 2;
                continue;
            }
            return item.text.get(at + 1).copied();
        }
        at += 1;
    }
    item.text.first().copied()
}
fn upper(unit: u16) -> u16 {
    let Some(character) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    let mut mapped = character.to_uppercase();
    let first = mapped.next().unwrap();
    if mapped.next().is_none() && first as u32 <= 65535 {
        first as u16
    } else {
        unit
    }
}
unsafe fn character(pointer: *mut Track, unit: u16) {
    let current = unsafe { read(pointer) };
    let Ok(menu) = snapshot(current.menu) else {
        return;
    };
    let choices: Vec<usize> = menu
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| selectable(i) && mnemonic(i).is_some_and(|m| upper(m) == upper(unit)))
        .map(|(i, _)| i)
        .collect();
    if choices.is_empty() {
        let result = unsafe {
            SendMessageW(
                current.owner,
                0x120,
                usize::from(unit) | (0x10 << 16),
                current.menu as isize,
            )
        } as u32;
        let index = (result & 0xffff) as usize;
        match result >> 16 {
            1 => unsafe { update(pointer, |t| t.done = true) },
            op @ (2 | 3) if menu.items.get(index).is_some_and(selectable) => unsafe {
                select(pointer, Some(index), false);
                if op == 2 {
                    activate(pointer);
                }
            },
            _ => {}
        }
        return;
    }
    let next = choices
        .iter()
        .copied()
        .find(|i| current.selected.is_none_or(|old| *i > old))
        .unwrap_or(choices[0]);
    unsafe {
        select(pointer, Some(next), false);
        if choices.len() == 1 {
            activate(pointer);
        }
    }
}
fn fill(pixels: &mut [u32], width: i32, height: i32, rect: Rect, color: u32) {
    for y in rect.top.clamp(0, height)..rect.bottom.clamp(0, height) {
        let start = (y * width + rect.left.clamp(0, width)) as usize;
        let end = (y * width + rect.right.clamp(0, width)) as usize;
        if start <= end {
            pixels[start..end].fill(color);
        }
    }
}
unsafe fn paint(pointer: *mut Track, dc: Handle) -> Result<(), u32> {
    let current = unsafe { read(pointer) };
    let menu = snapshot(current.menu)?;
    let length = (current.width as usize)
        .checked_mul(current.height as usize)
        .ok_or(8u32)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(length).map_err(|_| 8u32)?;
    pixels.resize(length, 0x00d4d0c8);
    for y in 0..current.height {
        for x in 0..current.width {
            pixels[(y * current.width + x) as usize] = if y == 0 || x == 0 {
                abi::SYSTEM_COLORS_RGB[20]
            } else if x == current.width - 1 || y == current.height - 1 {
                abi::SYSTEM_COLORS_RGB[21]
            } else if x == current.width - 2 || y == current.height - 2 {
                abi::SYSTEM_COLORS_RGB[16]
            } else {
                abi::SYSTEM_COLORS_RGB[4]
            };
        }
    }
    for (index, item) in menu.items.iter().enumerate() {
        let Some(rect) = rectangle(current, &menu, index) else {
            continue;
        };
        if item.flags & OWNERDRAW != 0 {
            continue;
        }
        if item.flags & SEPARATOR != 0 {
            let y = (rect.top + rect.bottom) / 2;
            fill(
                &mut pixels,
                current.width,
                current.height,
                Rect {
                    left: 21,
                    top: y,
                    right: current.width - 8,
                    bottom: y + 1,
                },
                0x00808080,
            );
        } else {
            if current.selected == Some(index) {
                fill(&mut pixels, current.width, current.height, rect, 0x000a246a);
            }
            let ink = if item.flags & 1 != 0 {
                0x00808080
            } else {
                if current.selected == Some(index) {
                    0xffffff
                } else {
                    0
                }
            };
            let mark = item.checks[usize::from(item.flags & 8 != 0)];
            if mark != 0 {
                crate::bitmap::menu_mark(mark, |dx, dy, color| {
                    let x = 13 + dx;
                    let y = (rect.top + rect.bottom) / 2 + dy;
                    if (0..current.width).contains(&x) && (rect.top..rect.bottom).contains(&y)
                        && (0..current.height).contains(&y)
                    {
                        pixels[(y * current.width + x) as usize] = color;
                    }
                });
            } else if item.flags & (super::RADIO | 8) == super::RADIO | 8 {
                let y = (rect.top + rect.bottom) / 2;
                for row in -2i32..=2 {
                    let inset = i32::from(row.abs() == 2);
                    fill(
                        &mut pixels,
                        current.width,
                        current.height,
                        Rect {
                            left: 11 + inset,
                            top: y + row,
                            right: 16 - inset,
                            bottom: y + row + 1,
                        },
                        ink,
                    );
                }
            } else if item.flags & 8 != 0 {
                let y = (rect.top + rect.bottom) / 2;
                for step in 0..3 {
                    fill(
                        &mut pixels,
                        current.width,
                        current.height,
                        Rect {
                            left: 10 + step,
                            top: y + step - 1,
                            right: 12 + step,
                            bottom: y + step + 1,
                        },
                        ink,
                    );
                }
                for step in 0..5 {
                    fill(
                        &mut pixels,
                        current.width,
                        current.height,
                        Rect {
                            left: 13 + step,
                            top: y + 1 - step,
                            right: 15 + step,
                            bottom: y + 3 - step,
                        },
                        ink,
                    );
                }
            }
            if item.submenu != 0 {
                let y = (rect.top + rect.bottom) / 2;
                for step in 0..5 {
                    fill(
                        &mut pixels,
                        current.width,
                        current.height,
                        Rect {
                            left: current.width - 14 + step,
                            top: y - 4 + step,
                            right: current.width - 13 + step,
                            bottom: y + 5 - step,
                        },
                        ink,
                    );
                }
            }
        }
    }
    // The top/bottom padding doubles as an auto-scroll target for long menus.
    for (visible, y) in [
        (current.scroll > 0, 3),
        (
            menu.items
                .len()
                .checked_sub(1)
                .is_some_and(|i| rectangle(current, &menu, i).is_none()),
            current.height - 6,
        ),
    ] {
        if visible {
            fill(
                &mut pixels,
                current.width,
                current.height,
                Rect {
                    left: current.width / 2 - 3,
                    top: y,
                    right: current.width / 2 + 4,
                    bottom: y + 2,
                },
                0x00808080,
            );
        }
    }
    let info = BitmapInfoHeader::top_down_32(current.width, current.height);
    if unsafe {
        SetDIBitsToDevice(
            dc,
            0,
            0,
            current.width as u32,
            current.height as u32,
            0,
            0,
            0,
            current.height as u32,
            pixels.as_ptr().cast(),
            &info,
            0,
        )
    } == 0
    {
        return Err(unsafe { GetLastError() });
    }
    unsafe {
        for (index, item) in menu.items.iter().enumerate() {
            let Some(rect) = rectangle(current, &menu, index) else {
                continue;
            };
            if item.flags & OWNERDRAW != 0 {
                let state = if current.selected == Some(index) {
                    1
                } else {
                    0
                } | if item.flags & 1 != 0 { 2 } else { 0 }
                    | if item.flags & 2 != 0 { 4 } else { 0 }
                    | if item.flags & 8 != 0 { 8 } else { 0 }
                    | if item.flags & 0x1000 != 0 { 0x20 } else { 0 };
                let info = deados_bindings::DrawItem {
                    control_type: 1,
                    control_id: 0,
                    item_id: item.id,
                    action: 1,
                    state,
                    window: current.menu as deados_bindings::Handle,
                    dc: dc as deados_bindings::Handle,
                    rect: deados_bindings::Rect {
                        left: rect.left,
                        top: rect.top,
                        right: rect.right,
                        bottom: rect.bottom,
                    },
                    data: item.data,
                };
                if SendMessageW(current.owner, 0x2b, 0, (&raw const info) as isize) == 0 {
                    return Err(87);
                }
                if window_record(current.window).is_none() {
                    return Err(1400);
                }
                continue;
            }
            if item.flags & SEPARATOR != 0 {
                continue;
            }
            let old = SelectObject(dc, font(item.flags & 0x1000 != 0)?);
            SetTextColor(
                dc,
                if item.flags & 1 != 0 {
                    GetSysColor(17)
                } else if current.selected == Some(index) {
                    GetSysColor(14)
                } else {
                    GetSysColor(7)
                },
            );
            SetBkColor(
                dc,
                if current.selected == Some(index) {
                    GetSysColor(13)
                } else {
                    GetSysColor(4)
                },
            );
            let split = item.text.iter().position(|u| *u == 9);
            let text = &item.text[..split.unwrap_or(item.text.len())];
            let mut label = Rect {
                left: 21,
                right: current.width - 24,
                ..rect
            };
            if DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut label, 0x20 | 4) == 0
                && !text.is_empty()
            {
                let error = GetLastError();
                SelectObject(dc, old);
                return Err(if error == 0 { 87 } else { error });
            }
            if let Some(at) = split {
                let tail = &item.text[at + 1..];
                DrawTextW(
                    dc,
                    tail.as_ptr(),
                    tail.len() as i32,
                    &mut label,
                    0x20 | 4 | 2 | 0x800,
                );
            }
            SelectObject(dc, old);
        }
    }
    Ok(())
}
// Keep a diagonal path into an open submenu usable. Ordinary row changes
// never wait for a timer. Project the last motion onto the child's near
// edge, including menus that opened to the left of their parent.
fn toward_child(previous: Option<(i32, i32)>, x: i32, y: i32, child: Rect) -> bool {
    let Some((px, py)) = previous else {
        return false;
    };
    let dx = i64::from(x) - i64::from(px);
    let dy = i64::from(y) - i64::from(py);
    if dx == 0 || dy.abs() > 2 * dx.abs() {
        return false;
    }
    let edge = if dx > 0 { child.left } else { child.right };
    let remaining = i64::from(edge) - i64::from(x);
    if remaining.signum() != dx.signum() {
        return false;
    }
    let projected = i64::from(y) + dy * remaining / dx;
    (i64::from(child.top)..i64::from(child.bottom)).contains(&projected)
}

unsafe fn cancel_switch(pointer: *mut Track) {
    let t = unsafe { read(pointer) };
    if t.switch_at.is_some() {
        unsafe {
            KillTimer(t.window, SWITCH_TIMER);
            update(pointer, |t| t.switch_at = None);
        }
    }
}

// Capture belongs to the deepest popup. If the pointer returns to an
// ancestor, hit-test that popup in its own coordinates before treating
// the event as an outside click. Leave a child open over its spawning row.
unsafe fn ancestor_input(pointer: *mut Track, x: i32, y: i32, message: u32) -> bool {
    let mut child = pointer;
    let mut ancestor = unsafe { read(child) }.parent;
    while !ancestor.is_null() {
        let parent = unsafe { read(ancestor) };
        let mut bounds = Rect::default();
        if unsafe { GetWindowRect(parent.window, &mut bounds) } != 0
            && (bounds.left..bounds.right).contains(&x)
            && (bounds.top..bounds.bottom).contains(&y)
        {
            let Ok(menu) = snapshot(parent.menu) else {
                return false;
            };
            let row = hit(parent, &menu, x - bounds.left, y - bounds.top);
            let same = row.is_some() && row == parent.selected;
            let current = unsafe { read(pointer) };
            if message == 0x200 {
                unsafe { update(pointer, |t| t.last_point = Some((x, y))) };
                let mut target = Rect::default();
                if !same
                    && unsafe { GetWindowRect(read(child).window, &mut target) } != 0
                    && toward_child(current.last_point, x, y, target)
                    && (current.switch_at.is_some()
                        || unsafe { SetTimer(current.window, SWITCH_TIMER, 120, None) } != 0)
                {
                    // Update the destination without extending the deadline.
                    unsafe { update(pointer, |t| t.switch_at = Some((x, y))) };
                    return true;
                }
            }
            unsafe { cancel_switch(pointer) };
            // Each nested loop restores the previous focus and capture on
            // return. Unwind to the row's owner, or its already open child.
            let keep = if same { child } else { ancestor };
            let mut at = pointer;
            while at != keep {
                at = unsafe {
                    update(at, |t| {
                        t.done = true;
                        t.back = true;
                        t.parent
                    })
                };
            }
            if !same {
                unsafe { select(ancestor, row, true) };
                if matches!(message, 0x202 | 0x205) {
                    unsafe { activate(ancestor) };
                }
            }
            return true;
        }
        child = ancestor;
        ancestor = parent.parent;
    }
    false
}

unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    if message == 0x81 {
        return 1;
    }
    let pointer = unsafe { GetWindowLongPtrW(window, -21) } as *mut Track;
    if pointer.is_null() {
        return unsafe { DefWindowProcW(window, message, wp, lp) };
    }
    let current = unsafe { read(pointer) };
    if current.switch_at.is_some() && matches!(message, 0x100 | 0x201..=0x205) {
        unsafe { cancel_switch(pointer) };
    }
    if !current.parent.is_null()
        && (matches!(message, 0x200..=0x202 | 0x204)
            || (message == 0x205 && current.flags & 2 != 0))
    {
        let x = i32::from(lp as i16);
        let y = i32::from((lp >> 16) as i16);
        if x < 0 || y < 0 || x >= current.width || y >= current.height {
            let mut bounds = Rect::default();
            if unsafe { GetWindowRect(window, &mut bounds) } != 0
                && unsafe { ancestor_input(pointer, bounds.left + x, bounds.top + y, message) }
            {
                return 0;
            }
        }
    }
    match message {
        0x14 => 1,
        WM_PAINT => {
            let mut data = PaintStruct::new();
            let dc = unsafe { BeginPaint(window, &mut data) };
            if dc != 0 {
                if let Err(error) = unsafe { paint(pointer, dc) } {
                    unsafe {
                        update(pointer, |t| {
                            t.error = error;
                            t.done = true;
                        })
                    };
                }
            }
            unsafe { EndPaint(window, &data) };
            0
        }
        0x200 => {
            let x = i32::from(lp as i16);
            let y = i32::from((lp >> 16) as i16);
            let mut bounds = Rect::default();
            unsafe {
                GetWindowRect(window, &mut bounds);
                cancel_switch(pointer);
                update(pointer, |t| {
                    t.last_point = Some((bounds.left + x, bounds.top + y))
                });
            }
            if super::bar::switch_at(bounds.left + x, bounds.top + y) {
                return 0;
            }
            if let Ok(menu) = snapshot(current.menu) {
                let direction = if y < PADDING && current.scroll > 0 {
                    -1
                } else if y >= current.height - PADDING
                    && menu
                        .items
                        .len()
                        .checked_sub(1)
                        .is_some_and(|i| rectangle(current, &menu, i).is_none())
                {
                    1
                } else {
                    0
                };
                if direction != current.scroll_direction {
                    unsafe {
                        update(pointer, |t| t.scroll_direction = direction);
                        KillTimer(window, SCROLL_TIMER);
                        if direction != 0 {
                            SetTimer(window, SCROLL_TIMER, 100, None);
                        }
                    }
                }
                unsafe { select(pointer, hit(current, &menu, x, y), true) };
            }
            0
        }
        0x201 | 0x204 => {
            let x = i32::from(lp as i16);
            let y = i32::from((lp >> 16) as i16);
            if x < 0 || y < 0 || x >= current.width || y >= current.height {
                unsafe {
                    update(pointer, |t| {
                        t.done = true;
                        t.back = false;
                    });
                }
            }
            0
        }
        0x202 | 0x205 if message == 0x202 || current.flags & 2 != 0 => {
            let x = i32::from(lp as i16);
            let y = i32::from((lp >> 16) as i16);
            if x < 0 || y < 0 || x >= current.width || y >= current.height {
                unsafe { update(pointer, |t| t.done = true) };
            } else if let Ok(menu) = snapshot(current.menu) {
                let selected = hit(current, &menu, x, y);
                unsafe {
                    select(pointer, selected, true);
                    activate(pointer);
                }
            }
            0
        }
        0x100 => {
            match wp as u32 {
                38 => unsafe { advance(pointer, -1) },
                40 => unsafe { advance(pointer, 1) },
                36 | 35 => {
                    if let Ok(menu) = snapshot(current.menu) {
                        let next = if wp == 36 {
                            menu.items.iter().position(selectable)
                        } else {
                            menu.items.iter().rposition(selectable)
                        };
                        unsafe { select(pointer, next, false) };
                    }
                }
                13 | 32 => unsafe { activate(pointer) },
                39 => {
                    if snapshot(current.menu)
                        .ok()
                        .and_then(|m| {
                            current
                                .selected
                                .and_then(|i| m.items.get(i).map(|item| item.submenu != 0))
                        })
                        .unwrap_or(false)
                    {
                        unsafe { activate(pointer) };
                    } else if current.parent.is_null() {
                        super::bar::switch_step(1);
                    }
                }
                27 => unsafe {
                    update(pointer, |t| {
                        t.done = true;
                        t.back = !t.parent.is_null();
                    })
                },
                37 if current.parent.is_null() => {
                    super::bar::switch_step(-1);
                }
                37 if !current.parent.is_null() => unsafe {
                    update(pointer, |t| {
                        t.done = true;
                        t.back = true;
                    })
                },
                18 | 121 => unsafe { update(pointer, |t| t.done = true) },
                _ => {}
            }
            0
        }
        0x102 | 0x106 => {
            if wp >= 32 && wp != 127 {
                unsafe { character(pointer, wp as u16) };
            }
            0
        }
        0x113 if wp == SWITCH_TIMER => {
            unsafe {
                KillTimer(window, SWITCH_TIMER);
                if let Some((x, y)) = update(pointer, |t| t.switch_at.take()) {
                    ancestor_input(pointer, x, y, message);
                }
            }
            0
        }
        0x113 if wp == SCROLL_TIMER => {
            if let Ok(menu) = snapshot(current.menu) {
                unsafe {
                    update(pointer, |t| {
                        t.scroll = if t.scroll_direction < 0 {
                            t.scroll.saturating_sub(1)
                        } else {
                            (t.scroll + 1).min(menu.items.len().saturating_sub(1))
                        };
                        t.selected = None;
                    });
                    InvalidateRect(window, ptr::null(), 0);
                }
            }
            0
        }
        0x8 | 0x215 if !current.suspended && !current.done => {
            // Losing keyboard focus or capture outside a submenu ends tracking.
            // A queued transition can precede a completed submenu round trip.
            let lost = if message == 0x215 {
                (unsafe { GetCapture() }) != window
            } else {
                (unsafe { GetFocus() }) != window
            };
            if lost {
                unsafe { update(pointer, |t| t.done = true) };
            }
            0
        }
        0x82 => {
            unsafe {
                update(pointer, |t| t.done = true);
                SetWindowLongPtrW(window, -21, 0);
            }
            0
        }
        WM_CLOSE => {
            unsafe { update(pointer, |t| t.done = true) };
            0
        }
        _ => unsafe { DefWindowProcW(window, message, wp, lp) },
    }
}
fn register() -> Result<(), u32> {
    unsafe {
        if CLASS != 0 {
            return Ok(());
        }
        const NAME: [u16; 7] = abi::ascii_wide("#32768\0");
        let class = WindowClass {
            size: core::mem::size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 0,
            instance: 0,
            icon: 0,
            cursor: 0,
            background: 0,
            menu_name: ptr::null(),
            class_name: NAME.as_ptr(),
            small_icon: 0,
        };
        CLASS = RegisterClassExW(&class);
        if CLASS == 0 {
            Err(GetLastError())
        } else {
            Ok(())
        }
    }
}
unsafe fn track(
    menu: Handle,
    owner: Handle,
    flags: u32,
    x: i32,
    y: i32,
    exclude: Option<Rect>,
    parent: *mut Track,
    index: usize,
    depth: usize,
) -> Result<Outcome, u32> {
    if depth >= 32 {
        return Err(8);
    }
    let value = snapshot(menu)?;
    if !value.popup {
        return Err(87);
    }
    register()?;
    let context = UnsafeCell::new(Track {
        menu,
        owner,
        measured: [0; 256],
        flags,
        window: 0,
        selected: None,
        scroll: 0,
        width: 0,
        height: 0,
        done: false,
        back: false,
        command: 0,
        error: 0,
        open: false,
        notify: false,
        mouse: false,
        suspended: false,
        scroll_direction: 0,
        last_point: if parent.is_null() {
            None
        } else {
            unsafe { read(parent) }.last_point
        },
        switch_at: None,
        parent,
    });
    let pointer = context.get();
    let _active = unsafe { ActiveGuard::enter(pointer) };
    let old_focus = unsafe { GetFocus() };
    let old_capture = unsafe { GetCapture() };
    let mut quit = None;
    let result = (|| -> Result<Outcome, u32> {
        if flags & 0x80 == 0 {
            if parent.is_null() {
                unsafe {
                    SendMessageW(owner, 0x211, 1, 0);
                    SendMessageW(owner, 0x116, menu, 0);
                }
            }
            unsafe {
                SendMessageW(owner, 0x117, menu, index as isize);
            }
        }
        if unsafe { read(pointer) }.done {
            return Ok(Outcome {
                command: 0,
                back: false,
            });
        }
        let mut value = snapshot(menu)?;
        if value.items.is_empty() {
            return Err(2);
        }
        if value.window != 0
            && (value.owner != owner || unsafe { window_record(value.window) }.is_none())
        {
            if unsafe { window_record(value.window) }.is_some() {
                unsafe { DestroyWindow(value.window) };
            }
            edit(menu, |m| m.window = 0)?;
            value.window = 0;
        }
        let window = if value.window != 0 {
            value.window
        } else {
            unsafe {
                let name: [u16; 7] = abi::ascii_wide("#32768\0");
                let window = CreateWindowExW(
                    0x08000000,
                    name.as_ptr(),
                    ptr::null(),
                    0x80000000,
                    0,
                    0,
                    240,
                    1,
                    owner,
                    0,
                    0,
                    ptr::null(),
                );
                if window == 0 {
                    return Err(GetLastError());
                }
                edit(menu, |m| {
                    m.window = window;
                    m.owner = owner;
                })?;
                window
            }
        };
        unsafe {
            update(pointer, |t| t.window = window);
            SetWindowLongPtrW(window, -21, pointer as isize);
        }
        let screen_w = unsafe { GetSystemMetrics(0) };
        let screen_h = unsafe { GetSystemMetrics(1) };
        let (width, height, measured) = dimensions(window, owner, &value)?;
        let width = width.min(screen_w);
        let height = height.min(screen_h - 16);
        if width <= 0 || height < ROW + PADDING * 2 {
            return Err(8);
        }
        let mut left = x - if flags & 8 != 0 {
            width
        } else if flags & 4 != 0 {
            width / 2
        } else {
            0
        };
        let mut top = y - if flags & 0x20 != 0 {
            height
        } else if flags & 0x10 != 0 {
            height / 2
        } else {
            0
        };
        if !parent.is_null() && left + width > screen_w {
            let mut bounds = Rect::default();
            unsafe { GetWindowRect(read(parent).window, &mut bounds) };
            left = bounds.left - width + 1;
        }
        left = left.clamp(0, (screen_w - width).max(0));
        top = top.clamp(0, (screen_h - height).max(0));
        if let Some(rect) = exclude {
            if left < rect.right
                && left + width > rect.left
                && top < rect.bottom
                && top + height > rect.top
            {
                if rect.top >= height {
                    top = rect.top - height;
                } else if rect.bottom + height <= screen_h {
                    top = rect.bottom;
                } else if rect.left >= width {
                    left = rect.left - width;
                } else if rect.right + width <= screen_w {
                    left = rect.right;
                }
            }
        }
        unsafe {
            update(pointer, |t| {
                t.width = width;
                t.height = height;
                t.measured = measured;
            });
            if MoveWindow(window, left, top, width, height, 0) == 0 {
                return Err(GetLastError());
            }
            // Focus changes go through SetFocus's synchronous USER callbacks;
            // ShowWindow must not enqueue a second, stale focus transition.
            ShowWindow(window, SW_SHOWNOACTIVATE);
            SetFocus(window);
            SetCapture(window);
        }
        loop {
            let current = unsafe { read(pointer) };
            if current.done {
                break;
            }
            let value = snapshot(menu)?;
            if current.notify {
                unsafe { update(pointer, |t| t.notify = false) };
                if flags & 0x80 == 0 {
                    if let Some((at, item)) = current
                        .selected
                        .and_then(|i| value.items.get(i).map(|item| (i, item)))
                    {
                        let info = item.flags
                            | 0x80
                            | if current.mouse { 0x8000 } else { 0 }
                            | if item.submenu != 0 { 0x10 } else { 0 };
                        let id = if item.submenu != 0 {
                            at as u32
                        } else {
                            item.id
                        };
                        unsafe {
                            SendMessageW(
                                owner,
                                0x11f,
                                ((info << 16) | (id & 0xffff)) as usize,
                                menu as isize,
                            );
                        }
                    }
                }
            }
            if current.open {
                unsafe {
                    update(pointer, |t| t.open = false);
                }
                if let Some((at, item)) = current
                    .selected
                    .and_then(|i| value.items.get(i).map(|item| (i, item)))
                    .filter(|(_, item)| item.submenu != 0 && selectable(item))
                {
                    if let Some(row) = rectangle(current, &value, at) {
                        let mut bounds = Rect::default();
                        unsafe { GetWindowRect(window, &mut bounds) };
                        let nested = unsafe {
                            track(
                                item.submenu,
                                owner,
                                flags & !(0x3c),
                                bounds.right - 1,
                                bounds.top + row.top - PADDING,
                                None,
                                pointer,
                                at,
                                depth + 1,
                            )
                        }?;
                        if nested.command != 0 || !nested.back {
                            unsafe {
                                update(pointer, |t| {
                                    t.command = nested.command;
                                    t.done = true;
                                })
                            };
                        }
                        continue;
                    }
                }
            }
            let mut message = Message::default();
            let got = unsafe { GetMessageW(&mut message, 0, 0, 0) };
            if got <= 0 {
                if got == 0 {
                    quit = Some(message.wparam as i32);
                } else {
                    unsafe { update(pointer, |t| t.error = GetLastError()) };
                }
                unsafe { update(pointer, |t| t.done = true) };
                break;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let current = unsafe { read(pointer) };
        if current.error != 0 {
            Err(current.error)
        } else {
            Ok(Outcome {
                command: current.command,
                back: current.back,
            })
        }
    })();
    let current = unsafe { read(pointer) };
    unsafe {
        update(pointer, |t| t.done = true);
    }
    // Restore focus while this tracking context is still installed. Hiding an
    // active cached HWND first would queue a focus-loss notification that could
    // be mistaken for a new loss on its next use.
    if old_focus == 0 || unsafe { window_record(old_focus) }.is_some() {
        unsafe { SetFocus(old_focus) };
    }
    if current.window != 0 && unsafe { window_record(current.window) }.is_some() {
        unsafe {
            update(pointer, |t| t.done = true);
            KillTimer(current.window, SCROLL_TIMER);
            KillTimer(current.window, SWITCH_TIMER);
            if GetCapture() == current.window {
                ReleaseCapture();
            }
            ShowWindow(current.window, 0);
            SetWindowLongPtrW(current.window, -21, 0);
        }
    }
    if old_capture != 0 && unsafe { window_record(old_capture) }.is_some() {
        unsafe { SetCapture(old_capture) };
    }
    if flags & 0x80 == 0 {
        unsafe {
            SendMessageW(owner, 0x125, menu, 0);
        }
    }
    if parent.is_null() {
        unsafe {
            SendMessageW(owner, 0x11f, 0xffff0000, 0);
            if flags & 0x80 == 0 {
                SendMessageW(owner, 0x212, 1, 0);
            }
        }
    }
    if let Some(code) = quit {
        unsafe { PostQuitMessage(code) };
    }
    result
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EndMenu() -> i32 {
    let mut current = unsafe { ACTIVE };
    if current.is_null() {
        unsafe { SetLastError(1446) };
        return 0;
    }
    while !current.is_null() {
        let parent = unsafe { read(current) }.parent;
        unsafe {
            update(current, |t| {
                t.done = true;
                t.back = false;
            })
        };
        current = parent;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TrackPopupMenuEx(
    menu: Handle,
    flags: u32,
    x: i32,
    y: i32,
    owner: Handle,
    parameters: *const TrackParameters,
) -> i32 {
    let result = (|| -> Result<Outcome, u32> {
        if flags & !(0x17fff) != 0 {
            return Err(50);
        }
        if flags & 0x0c == 0x0c || flags & 0x30 == 0x30 {
            return Err(87);
        }
        if owner == 0 || unsafe { window_record(owner) }.is_none() {
            return Err(1400);
        }
        let mut active = unsafe { ACTIVE };
        if !active.is_null() && flags & 1 == 0 {
            return Err(1446);
        }
        while !active.is_null() {
            let current = unsafe { read(active) };
            if current.menu == menu {
                return Err(1446);
            }
            active = current.parent;
        }
        let exclude = if parameters.is_null() {
            None
        } else {
            let parameters = unsafe { &*parameters };
            if parameters.size as usize != core::mem::size_of::<TrackParameters>() {
                return Err(87);
            }
            Some(parameters.exclude)
        };
        unsafe { track(menu, owner, flags, x, y, exclude, ptr::null_mut(), 0, 0) }
    })();
    match result {
        Ok(outcome) => {
            unsafe { SetLastError(0) };
            if flags & 0x100 != 0 {
                outcome.command as i32
            } else {
                if outcome.command != 0
                    && flags & 0x80 == 0
                    && unsafe { PostMessageW(owner, 0x111, (outcome.command & 0xffff) as usize, 0) }
                        == 0
                {
                    return 0;
                }
                1
            }
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TrackPopupMenu(
    menu: Handle,
    flags: u32,
    x: i32,
    y: i32,
    reserved: i32,
    owner: Handle,
    _ignored: *const Rect,
) -> i32 {
    if reserved != 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { TrackPopupMenuEx(menu, flags, x, y, owner, ptr::null()) }
}
