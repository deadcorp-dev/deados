//! Taskbar layout, tray interaction and Classic rendering.
pub(super) mod modern;
use alloc::{string::String, vec::Vec};
use branding::{
    RED, START as CHEVRON, blend,
    classic::{self, Icon},
    dib_pixel,
};
use win32::*;

use crate::Press;
use deados_abi::TASKBAR_HEIGHT as HEIGHT;

pub const START: Rect = Rect {
    left: 2,
    top: 3,
    right: 61,
    bottom: HEIGHT - 2,
};
// Classic notification area: one static edge, five pixels of clock text
// padding, the four-pixel clock-to-button gap and a 16px small icon with
// a one-pixel border on either side. See licenses/reactos/NOTICE.md.
const CLOCK_PADDING: i32 = 5;
const CLOCK_GAP: i32 = 4;
const DESKTOP_WIDTH: i32 = 18;
const TRAY_INSET: i32 = 2;
// Measured on the selected taskbar font during paint. Hit testing and task
// layout use the same most recently painted width on the sole GUI thread.
static mut CLOCK_WIDTH: i32 = 54;
static mut BOLD: Handle = core::ptr::null_mut();
static mut CLOCK_FONT: Handle = core::ptr::null_mut();

fn clock_font() -> Handle {
    unsafe {
        if CLOCK_FONT.is_null() {
            CLOCK_FONT = CreateFontIndirectW(&LogFont::new(-12, 400, "Selawik"));
        }
        if CLOCK_FONT.is_null() {
            GetStockObject(17)
        } else {
            CLOCK_FONT
        }
    }
}
pub fn caption_font() -> Handle {
    // Shared by the taskbar and desktop on the shell GUI thread.
    unsafe { BOLD }
}
pub fn init() -> bool {
    unsafe {
        BOLD = CreateFontIndirectW(&LogFont::new(-11, 700, "Tahoma"));
        !BOLD.is_null()
    }
}
pub fn destroy() {
    unsafe {
        if !CLOCK_FONT.is_null() {
            DeleteObject(CLOCK_FONT);
            CLOCK_FONT = core::ptr::null_mut();
        }
        if !BOLD.is_null() {
            DeleteObject(BOLD);
            BOLD = core::ptr::null_mut();
        }
    }
}
struct Tray {
    icons: i32,
    outer: Rect,
    usb: Rect,
    battery: Rect,
    network: Rect,
    speaker: Rect,
    clock: Rect,
    desktop: Rect,
}
fn tray(window: Handle) -> Tray {
    let mut client = Rect::default();
    unsafe {
        GetClientRect(window, &mut client);
    }
    let modern = crate::desktop::modern();
    let right = client.right - if modern { 0 } else { TRAY_INSET };
    let clock_width = if modern { 78 } else { unsafe { CLOCK_WIDTH } };
    let desktop_width = if modern { 10 } else { DESKTOP_WIDTH };
    let icons = unsafe { shell32::SHDesktopService(shell32::HOST_COUNT, 0, 0) } as i32;
    let usb_width = if unsafe { crate::USB_DRIVES } != 0 {
        20
    } else {
        0
    };
    let battery_width = if crate::battery::visible() { 20 } else { 0 };
    let width =
        desktop_width + CLOCK_GAP + clock_width + 2 + (icons + 2) * 20 + usb_width + battery_width;
    let left = (right - width).max(START.right).min(right);
    let outer = Rect {
        left,
        top: 4,
        right,
        bottom: crate::bar_height() - 3,
    };
    let desktop = Rect {
        left: right - 1 - desktop_width,
        top: if modern { 0 } else { outer.top + 1 },
        right: if modern { right } else { right - 1 },
        bottom: if modern {
            crate::bar_height()
        } else {
            outer.bottom - 1
        },
    };
    let usb = Rect {
        left: outer.left + 1 + icons * 20,
        right: outer.left + 1 + icons * 20 + usb_width,
        ..desktop
    };
    let battery = Rect {
        left: usb.right,
        right: usb.right + battery_width,
        ..desktop
    };
    Tray {
        icons,
        outer,
        usb,
        battery,
        network: Rect {
            left: battery.right,
            right: battery.right + 20,
            ..desktop
        },
        speaker: Rect {
            left: battery.right + 20,
            right: battery.right + 40,
            ..desktop
        },
        clock: Rect {
            left: battery.right + 40,
            right: desktop.left - CLOCK_GAP,
            ..desktop
        },
        desktop,
    }
}
pub fn notify(window: Handle, message: u32, lparam: isize) -> bool {
    let (x, y) = win32::gui::coordinates(lparam);
    let tray = tray(window);
    if !contains(tray.outer, x, y) || x >= tray.usb.left || x <= tray.outer.left {
        return false;
    }
    let index = (x - tray.outer.left - 1) / 20;
    unsafe {
        shell32::SHDesktopService(shell32::HOST_CLICK, index as usize, message as isize);
    }
    true
}

pub(super) fn tray_hit(window: Handle, x: i32, y: i32) -> Option<crate::Press> {
    use crate::Press;
    let tray = tray(window);
    [
        (tray.usb, Press::UsbStorage),
        (tray.battery, Press::Battery),
        (tray.network, Press::Network),
        (tray.speaker, Press::Speaker),
        (tray.desktop, Press::Desktop),
    ]
    .into_iter()
    .find_map(|(rect, button)| contains(rect, x, y).then_some(button))
}

pub fn speaker(window: Handle) -> Rect {
    tray(window).speaker
}

pub unsafe fn icon(
    dc: Handle,
    icon: Icon,
    x: i32,
    y: i32,
    size: usize,
    background: u32,
    enabled: bool,
) {
    let mut pixels = [0u32; 32 * 32];
    let Some(out) = pixels.get_mut(..size * size) else {
        return;
    };
    if !classic::render(icon, size, background, enabled, out) {
        return;
    }
    let info = BitmapInfoHeader::top_down_32(size as i32, size as i32);
    unsafe {
        SetDIBitsToDevice(
            dc,
            x,
            y,
            size as u32,
            size as u32,
            0,
            0,
            0,
            size as u32,
            out.as_ptr().cast(),
            (&raw const info).cast(),
            0,
        );
    }
}

pub(super) unsafe fn fill(dc: Handle, r: Rect, color: i32) {
    unsafe {
        FillRect(dc, &r, GetSysColorBrush(color));
    }
}
pub(super) unsafe fn edge(dc: Handle, r: Rect, light: i32, dark: i32) -> Rect {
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
const LEVEL_WIDTH: i32 = 114;
fn task_buttons(window: Handle) -> Vec<(Handle, String, Rect)> {
    let Ok(tasks) = win32::gui::titled_windows() else {
        return Vec::new();
    };
    let status = if unsafe { crate::LEVEL }.is_some() {
        LEVEL_WIDTH
    } else {
        0
    };
    let available = (tray(window).outer.left - START.right - 10 - status).max(0);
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
pub fn start(window: Handle) -> Rect {
    if crate::desktop::modern() {
        modern::start(window)
    } else {
        START
    }
}
pub fn task_at(window: Handle, x: i32, y: i32) -> Option<Handle> {
    if crate::desktop::modern() {
        return match modern::hit(window, x, y) {
            Press::Task(w) => Some(w),
            _ => None,
        };
    }
    task_buttons(window)
        .into_iter()
        .find(|(_, _, rect)| contains(*rect, x, y))
        .map(|(hwnd, _, _)| hwnd)
}
pub(super) fn paint(window: Handle, dc: Handle, button: Press, hot: Press, tracking: bool) {
    if crate::desktop::modern() {
        modern::paint(window, dc, button, hot, tracking);
        return;
    }
    let pressed = tracking || button == Press::Start;
    let task_pressed = if let Press::Task(w) = button {
        w
    } else {
        core::ptr::null_mut()
    };
    let desktop_pressed = button == Press::Desktop;
    let usb_pressed = button == Press::UsbStorage;
    let battery_pressed = button == Press::Battery;
    let network_pressed = button == Press::Network || crate::network::visible();
    let speaker_pressed = button == Press::Speaker || crate::speaker::panel::visible();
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
        let normal = GetStockObject(17);
        let bold = BOLD;
        if normal.is_null() || bold.is_null() {
            return;
        }
        let old = SelectObject(dc, bold);
        SetTextColor(dc, GetSysColor(18));
        SetBkColor(dc, background);
        let mode = SetBkMode(dc, 1);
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
        let time = crate::clock::time();
        let mut extent = Size::default();
        if GetTextExtentPoint32W(
            dc,
            time.as_units().as_ptr(),
            time.as_units().len() as i32,
            &mut extent,
        ) != 0
        {
            CLOCK_WIDTH = extent.width + 2 * CLOCK_PADDING;
        }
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
            if foreground == task {
                let w = (label.right - label.left).max(0) as usize;
                let h = (label.bottom - label.top).max(0) as usize;
                let mut pixels = alloc::vec![0u32;w*h];
                let face = GetSysColor(15);
                let light = GetSysColor(20);
                for yy in 0..h {
                    for xx in 0..w {
                        pixels[yy * w + xx] =
                            dib_pixel(if (xx + yy) % 2 == 0 { face } else { light });
                    }
                }
                if w > 0 && h > 0 {
                    let info = BitmapInfoHeader::top_down_32(w as i32, h as i32);
                    SetDIBitsToDevice(
                        dc,
                        label.left,
                        label.top,
                        w as u32,
                        h as u32,
                        0,
                        0,
                        0,
                        h as u32,
                        pixels.as_ptr().cast(),
                        (&raw const info).cast(),
                        0,
                    );
                }
            }
            let x = label.left + 2;
            let y = label.top + (label.bottom - label.top - 16) / 2;
            let request = [task as usize as i32, x, y];
            if shell32::SHDesktopService(
                shell32::HOST_TASK_ICON,
                dc as usize,
                request.as_ptr() as isize,
            ) == 0
            {
                icon(dc, Icon::Window, x, y, 16, background, true);
            }
            label.left += 21;
            label.right -= 2;
            let text: Vec<u16> = title.encode_utf16().collect();
            SelectObject(dc, if active { bold } else { normal });
            DrawTextW(
                dc,
                text.as_ptr(),
                text.len() as i32,
                &mut label,
                DT_SINGLELINE | 4 | DT_NOPREFIX | 0x8000,
            );
        }
        SelectObject(dc, normal);
        let tray = tray(window);
        if let Some((name, value)) = crate::LEVEL {
            let mut r = Rect {
                left: tray.outer.left - LEVEL_WIDTH,
                right: tray.outer.left - 4,
                ..tray.outer
            };
            let text = match value {
                Some(n) => alloc::format!("{name} {n}%"),
                None => String::from(name),
            };
            let label = win32::runtime::wide(&text);
            DrawTextW(
                dc,
                label.as_ptr(),
                -1,
                &mut r,
                DT_SINGLELINE | 4 | 1 | DT_NOPREFIX,
            );
        }
        edge(dc, tray.outer, 16, 20);
        for index in 0..tray.icons {
            let item = [index, tray.outer.left + 3 + index * 20, (HEIGHT - 16) / 2];
            shell32::SHDesktopService(shell32::HOST_DRAW, dc as usize, item.as_ptr() as isize);
        }
        if tray.usb.right > tray.usb.left {
            if usb_pressed {
                edge(dc, tray.usb, 16, 20);
            }
            icon(
                dc,
                Icon::UsbStorage,
                tray.usb.left + 2,
                (HEIGHT - 16) / 2,
                16,
                background,
                true,
            );
        }
        if tray.battery.right > tray.battery.left {
            if battery_pressed {
                edge(dc, tray.battery, 16, 20);
            }
            crate::battery::draw(dc, tray.battery.left + 2, (HEIGHT - 16) / 2, background);
        }
        if network_pressed {
            edge(dc, tray.network, 16, 20);
        }
        icon(
            dc,
            crate::network::icon(),
            tray.network.left + 2,
            (HEIGHT - 16) / 2,
            16,
            background,
            true,
        );
        if speaker_pressed {
            edge(dc, tray.speaker, 16, 20);
        }
        crate::speaker::draw(dc, tray.speaker.left + 2, (HEIGHT - 16) / 2, background);
        let mut text = tray.clock;
        DrawTextW(
            dc,
            time.as_units().as_ptr(),
            time.as_units().len() as i32,
            &mut text,
            DT_SINGLELINE | 4 | 1 | DT_NOPREFIX,
        );
        let r = tray.desktop;
        // The tray button is flat at rest, not a separate push button.
        // Showing the desktop changes window visibility, not the button's
        // physical pressed state.
        if desktop_pressed {
            edge(dc, r, 16, 20);
        }
        icon(
            dc,
            Icon::Desktop,
            r.left + (r.right - r.left - 16) / 2,
            r.top + (r.bottom - r.top - 16) / 2,
            16,
            background,
            true,
        );
        SetBkMode(dc, mode);
        SelectObject(dc, old);
    }
}
