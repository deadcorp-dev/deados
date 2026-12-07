//! Classic one-row shell taskbar, retaining DeadOS's own Start mark.
use alloc::{string::String, vec::Vec};
use branding::{RED, START as CHEVRON, blend, dib_pixel};
use win32::*;

use crate::HEIGHT;

pub const START: Rect = Rect {
    left: 2,
    top: 3,
    right: 61,
    bottom: HEIGHT - 2,
};
const CLOCK_WIDTH: i32 = 72;

pub fn clock(window: Handle) -> Rect {
    let mut client = Rect::default();
    unsafe { GetClientRect(window, &mut client) };
    Rect {
        left: (client.right - CLOCK_WIDTH - 3).max(START.right),
        top: 4,
        right: client.right - 3,
        bottom: HEIGHT - 3,
    }
}

unsafe fn fill(dc: Handle, r: Rect, color: i32) {
    unsafe {
        FillRect(dc, &r, GetSysColorBrush(color));
    }
}
unsafe fn edge(dc: Handle, r: Rect, light: i32, dark: i32) -> Rect {
    unsafe {
        fill(
            dc,
            Rect {
                right: r.left + 1,
                ..r
            },
            light,
        );
        fill(
            dc,
            Rect {
                bottom: r.top + 1,
                ..r
            },
            light,
        );
        fill(
            dc,
            Rect {
                left: r.right - 1,
                ..r
            },
            dark,
        );
        fill(
            dc,
            Rect {
                top: r.bottom - 1,
                ..r
            },
            dark,
        );
    }
    Rect {
        left: r.left + 1,
        top: r.top + 1,
        right: r.right - 1,
        bottom: r.bottom - 1,
    }
}

pub fn contains(r: Rect, x: i32, y: i32) -> bool {
    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

// Sole GUI thread. Compare actual shell content, not just the clock, to
// avoid repainting every timer tick when the shell is unchanged.
static mut LAST: Option<(Vec<(Handle, String)>, Handle, [u16; 16])> = None;
pub fn changed() -> bool {
    let tasks = win32::gui::titled_windows().unwrap_or_default();
    let foreground = unsafe { GetForegroundWindow() };
    let time = crate::clock::time();
    let mut units = [0u16; 16];
    units[..time.as_units().len()].copy_from_slice(time.as_units());
    let next = (tasks, foreground, units);
    unsafe {
        let last = &mut *(&raw mut LAST);
        if last.as_ref() == Some(&next) {
            false
        } else {
            *last = Some(next);
            true
        }
    }
}
fn task_buttons(window: Handle) -> Vec<(Handle, String, Rect)> {
    let Ok(tasks) = win32::gui::titled_windows() else {
        return Vec::new();
    };
    let available = (clock(window).left - START.right - 10).max(0);
    let width = (available / tasks.len().max(1) as i32).min(166);
    if width < 30 {
        return Vec::new();
    }
    tasks
        .into_iter()
        .enumerate()
        .map(|(i, (hwnd, title))| {
            let left = START.right + 4 + width * i as i32;
            (
                hwnd,
                title,
                Rect {
                    left,
                    top: 3,
                    right: left + width - 3,
                    bottom: HEIGHT - 2,
                },
            )
        })
        .collect()
}
pub fn task_at(window: Handle, x: i32, y: i32) -> Option<Handle> {
    task_buttons(window)
        .into_iter()
        .find(|(_, _, rect)| contains(*rect, x, y))
        .map(|(hwnd, _, _)| hwnd)
}
pub fn paint(window: Handle, dc: Handle, pressed: bool, task_pressed: Handle) {
    unsafe {
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        fill(dc, client, 15);
        fill(
            dc,
            Rect {
                bottom: 1,
                ..client
            },
            20,
        );
        let inside = edge(
            dc,
            START,
            if pressed { 21 } else { 20 },
            if pressed { 20 } else { 21 },
        );
        edge(
            dc,
            inside,
            if pressed { 16 } else { 22 },
            if pressed { 22 } else { 16 },
        );
        let shift = i32::from(pressed);
        let mut pixels = [0u32; 16 * 16];
        let background = GetSysColor(15);
        for row in 0..16 {
            for col in 0..16 {
                let coverage = if (2..14).contains(&col) {
                    CHEVRON.coverage[(row * CHEVRON.height / 16) * CHEVRON.width
                        + (col - 2) * CHEVRON.width / 12]
                } else {
                    0
                };
                pixels[row * 16 + col] = dib_pixel(blend(background, RED, coverage));
            }
        }
        let info = BitmapInfoHeader::top_down_32(16, 16);
        SetDIBitsToDevice(
            dc,
            6 + shift,
            6 + shift,
            16,
            16,
            0,
            0,
            0,
            16,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            DIB_RGB_COLORS,
        );
        let normal = CreateFontIndirectW(&LogFont::new(-11, 400, "Tahoma"));
        let bold = CreateFontIndirectW(&LogFont::new(-11, 700, "Tahoma"));
        if normal.is_null() || bold.is_null() {
            if !normal.is_null() {
                DeleteObject(normal);
            }
            if !bold.is_null() {
                DeleteObject(bold);
            }
            return;
        }
        let old = SelectObject(dc, bold);
        SetTextColor(dc, GetSysColor(18));
        SetBkColor(dc, background);
        let mut start = Rect {
            left: 24 + shift,
            top: START.top + shift,
            right: START.right - 2,
            bottom: START.bottom + shift,
        };
        let label = win32::text::wide::<5>("Start");
        DrawTextW(
            dc,
            label.as_ptr(),
            5,
            &mut start,
            DT_SINGLELINE | 4 | DT_NOPREFIX,
        );
        SelectObject(dc, normal);
        let foreground = GetForegroundWindow();
        for (task, title, area) in task_buttons(window) {
            let active = foreground == task || task_pressed == task;
            let inside = edge(
                dc,
                area,
                if active { 16 } else { 20 },
                if active { 20 } else { 21 },
            );
            let mut label = edge(
                dc,
                inside,
                if active { 21 } else { 22 },
                if active { 22 } else { 16 },
            );
            label.left += 4;
            label.right -= 2;
            let text: Vec<u16> = title.encode_utf16().collect();
            SelectObject(dc, if active { bold } else { normal });
            DrawTextW(
                dc,
                text.as_ptr(),
                text.len() as i32,
                &mut label,
                DT_SINGLELINE | 4 | DT_NOPREFIX,
            );
        }
        SelectObject(dc, normal);
        let area = clock(window);
        let mut text = edge(dc, area, 16, 20);
        let time = crate::clock::time();
        DrawTextW(
            dc,
            time.as_units().as_ptr(),
            time.as_units().len() as i32,
            &mut text,
            DT_SINGLELINE | 4 | 1 | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        DeleteObject(normal);
        DeleteObject(bold);
    }
}
