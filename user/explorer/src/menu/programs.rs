//! Compact owner-drawn rows for the Programs hierarchy.
use super::{OWNERDRAW, POPUP, fill};
use branding::{dib_pixel, program::*};
use core::ptr;
use win32::*;

struct Row {
    label: &'static str,
    art: &'static Art,
    command: usize,
    children: &'static [usize],
}

const fn shortcut(label: &'static str, art: &'static Art, command: usize) -> Row {
    Row {
        label,
        art,
        command,
        children: &[],
    }
}
const fn folder(label: &'static str, children: &'static [usize]) -> Row {
    Row {
        label,
        art: &FOLDER,
        command: 0,
        children,
    }
}

const TOP: &[usize] = &[0, 1, 2, 10, 3, 4];
const ROWS: [Row; 13] = [
    folder("&Accessories", &[5, 6, 7, 11, 12]),
    folder("&Games", &[8, 9]),
    shortcut("&Device Manager", &DEVICES, 5),
    shortcut("&Task Manager", &TASKS, 3),
    shortcut("A&bout DeadOS", &ABOUT, 4),
    shortcut("Ca&lculator", &CALCULATOR, 61),
    shortcut("&Command Prompt", &CONSOLE, 6),
    shortcut("&Notepad", &NOTEPAD, 60),
    shortcut("&Gears", &GEARS, 63),
    shortcut("&Minefield", &MINEFIELD, 62),
    shortcut("&File Explorer", &FOLDER, 64),
    shortcut("Ca&mera", &crate::camera::ICON, 65),
    shortcut("&Bluetooth", &crate::bluetooth::ICON, 66),
];

// Item data is a bounded index. The persistent Start menu owns each
// successfully appended submenu, including its grandchildren.
const BASE: usize = 0x100;
fn populate(menu: Handle, rows: &[usize]) -> bool {
    for &index in rows {
        let row = &ROWS[index];
        unsafe {
            let child = if row.children.is_empty() {
                ptr::null_mut()
            } else {
                let sub = CreatePopupMenu();
                if sub.is_null() {
                    return false;
                }
                if !populate(sub, row.children) {
                    DestroyMenu(sub);
                    return false;
                }
                sub
            };
            let (flags, id) = if child.is_null() {
                (OWNERDRAW, row.command)
            } else {
                (OWNERDRAW | POPUP, child as usize)
            };
            if AppendMenuW(menu, flags, id, (BASE + index) as *const u16) == 0 {
                if !child.is_null() {
                    DestroyMenu(child);
                }
                return false;
            }
        }
    }
    true
}
pub(super) fn create(menu: Handle) -> bool {
    populate(menu, TOP)
}

pub(super) fn mnemonic(root: Handle, menu: Handle, key: u16) -> isize {
    if root.is_null() || menu.is_null() {
        return 0;
    }
    let programs = unsafe { GetSubMenu(root, 2) };
    if programs.is_null() {
        return 0;
    }
    let rows = if menu == programs {
        TOP
    } else {
        let Some(row) = TOP.iter().enumerate().find_map(|(i, &index)| {
            let r = &ROWS[index];
            (!r.children.is_empty() && unsafe { GetSubMenu(programs, i as i32) } == menu)
                .then_some(r)
        }) else {
            return 0;
        };
        row.children
    };
    rows.iter()
        .position(|&i| {
            ROWS[i]
                .label
                .split_once('&')
                .is_some_and(|(_, s)| u16::from(s.as_bytes()[0].to_ascii_uppercase()) == key)
        })
        .map_or(0, |i| i as isize | (2 << 16))
}

fn row(data: usize) -> Option<&'static Row> {
    ROWS.get(data.checked_sub(BASE)?)
}
pub(super) fn measure(m: &mut MeasureItem) -> isize {
    let Some(r) = row(m.data) else {
        return 0;
    };
    m.width = if r.children.is_empty() {
        (34 + 7 * r.label.len() as u32).max(114)
    } else {
        190
    };
    m.height = 18;
    1
}
pub(super) fn draw(d: &DrawItem) -> isize {
    let Some(row) = row(d.data) else {
        return 0;
    };
    let selected = d.state & 1 != 0;
    let dc = d.dc;
    let r = d.rect;
    unsafe {
        let bg = if selected { 13 } else { 4 };
        fill(dc, r, bg);
        let pixels = row.art.pixels(dib_pixel(GetSysColor(bg)));
        crate::desktop::blit(dc, r.left + 1, r.top + 1, 16, 16, &pixels);
        let old = SelectObject(dc, GetStockObject(17));
        let mode = SetBkMode(dc, 1);
        let ink = if selected { 14 } else { 7 };
        let color = SetTextColor(dc, GetSysColor(ink));
        let mut label = Rect {
            left: r.left + 22,
            right: r.right - 12,
            ..r
        };
        DrawTextW(
            dc,
            runtime::wide(row.label).as_ptr(),
            -1,
            &mut label,
            DT_SINGLELINE | DT_VCENTER,
        );
        if !row.children.is_empty() {
            let mid = (r.top + r.bottom) / 2;
            for x in 0..4 {
                fill(
                    dc,
                    Rect {
                        left: r.right - 8 + x,
                        right: r.right - 7 + x,
                        top: mid - 4 + x,
                        bottom: mid + 4 - x,
                    },
                    ink,
                );
            }
        }
        SetTextColor(dc, color);
        SetBkMode(dc, mode);
        SelectObject(dc, old);
    }
    1
}
