//! Native window and control helpers for standalone desktop programs.
use alloc::{vec, vec::Vec};
use core::ptr::{null, null_mut, read_volatile};

use crate::{
    runtime::{string, wide},
    *,
};
use alloc::string::String;

pub const BUTTON_CLASS: &str = "Button";
pub const EDIT_CLASS: &str = "Edit";
pub const LABEL_CLASS: &str = "Static";
pub const LIST_CLASS: &str = "ListBox";
pub const DEFAULT_GUI_FONT: i32 = 17;
pub const FIXED_FONT: i32 = 16; // SYSTEM_FIXED_FONT
pub const COLOR_WINDOW: i32 = 5;

pub const fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

/// The primary work area follows the shell's selected taskbar height.
pub fn work_height() -> i32 {
    let mut work = Rect::default();
    unsafe {
        if SystemParametersInfoW(0x30, 0, (&raw mut work).cast(), 0) != 0 {
            work.bottom - work.top
        } else {
            GetSystemMetrics(1)
        }
    }
}

pub fn client(window: Handle) -> Rect {
    let mut area = Rect::default();
    unsafe { GetClientRect(window, &mut area) };
    area
}

pub fn resize(window: Handle, area: Rect) {
    unsafe {
        MoveWindow(
            window,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            1,
        )
    };
}

pub fn control(
    parent: Handle,
    class: &str,
    text: &str,
    id: u16,
    area: Rect,
    style: u32,
    ex: u32,
) -> Handle {
    let (class, text) = (wide(class), wide(text));
    unsafe {
        let handle = CreateWindowExW(
            ex,
            class.as_ptr(),
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            parent,
            id as usize as Handle,
            GetModuleHandleW(null()),
            null(),
        );
        SendMessageW(
            handle,
            WM_SETFONT,
            GetStockObject(DEFAULT_GUI_FONT) as usize,
            0,
        );
        handle
    }
}

pub fn set_text(window: Handle, text: &str) {
    unsafe { SetWindowTextW(window, wide(text).as_ptr()) };
}

pub fn text_units(window: Handle) -> Vec<u16> {
    let length = unsafe { GetWindowTextLengthW(window) }.max(0);
    let mut buffer = vec![0; length as usize + 1];
    let read = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), length + 1) };
    buffer.truncate(read.max(0) as usize);
    buffer
}

pub fn text(window: Handle) -> String {
    string(&text_units(window))
}

pub fn alert(window: Handle, caption: &str, message: &str, flags: u32) -> i32 {
    unsafe {
        MessageBoxW(
            window,
            wide(message).as_ptr(),
            wide(caption).as_ptr(),
            flags,
        )
    }
}

pub struct Window<'a> {
    pub class: &'a str,
    pub title: &'a str,
    pub procedure: &'static WindowProc,
    pub width: i32,
    pub height: i32,
    pub style: u32,
    pub background: i32,
}

impl Window<'_> {
    pub fn create(&self) -> Handle {
        let class_name = wide(self.class);
        let title = wide(self.title);
        let mut size = rect(0, 0, self.width, self.height);
        let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN | self.style;
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WindowClass {
                size: size_of::<WindowClass>() as u32,
                style: 8, // CS_DBLCLKS
                procedure: Some(read_volatile(self.procedure)),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: null_mut(),
                cursor: null_mut(), // The system supplies the default arrow.
                background: GetSysColorBrush(self.background),
                menu_name: null(),
                class_name: class_name.as_ptr(),
                small_icon: null_mut(),
            };
            if RegisterClassExW(&class) == 0 {
                ExitProcess(1);
            }
            if AdjustWindowRectEx(&mut size, style, 0, WS_EX_CONTROLPARENT) == 0 {
                ExitProcess(2);
            }
            let window = CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class_name.as_ptr(),
                title.as_ptr(),
                style,
                (GetSystemMetrics(0) - (size.right - size.left)).max(0) / 2,
                (work_height() - (size.bottom - size.top)).max(0) / 2,
                size.right - size.left,
                size.bottom - size.top,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if window.is_null() {
                ExitProcess(2);
            }
            ShowWindow(window, 5); // SW_SHOW
            window
        }
    }
}

pub fn run_loop(window: Handle, keys: impl Fn(&Message) -> bool, tab_navigation: bool) -> ! {
    let mut message = Message::new();
    loop {
        unsafe {
            match GetMessageW(&mut message, null_mut(), 0, 0) {
                0 => ExitProcess(message.wparam as u32),
                -1 => ExitProcess(1),
                _ if keys(&message) => {}
                _ if tab_navigation && IsDialogMessageW(window, &mut message) != 0 => {}
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

pub fn coordinates(lparam: isize) -> (i32, i32) {
    (i32::from(lparam as i16), i32::from((lparam >> 16) as i16))
}

/// Snapshot the visible, titled top-level windows using the public USER API.
/// Callers own filtering, order and actions; no foreign window is messaged.
pub fn titled_windows() -> Result<Vec<(Handle, String)>, u32> {
    unsafe extern "system" fn collect(window: Handle, parameter: isize) -> i32 {
        unsafe {
            if IsWindowVisible(window) != 0 && GetWindow(window, 4).is_null() {
                let mut title = [0u16; 65];
                let count = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
                if count > 0 {
                    (&mut *(parameter as *mut Vec<(Handle, String)>))
                        .push((window, string(&title)));
                }
            }
            1
        }
    }
    let mut windows = Vec::new();
    if unsafe { EnumWindows(Some(collect), (&raw mut windows) as isize) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    windows.sort_by_key(|(window, _)| *window as usize);
    Ok(windows)
}

/// Construct an owned native menu bar from application command definitions.
/// USER owns the menu after successful attachment to the window.
pub fn menu_bar(window: Handle, groups: &[(&str, &[(usize, &str)])]) -> bool {
    unsafe {
        let bar = CreateMenu();
        if bar.is_null() {
            return false;
        }
        for &(name, entries) in groups {
            let popup = CreatePopupMenu();
            if popup.is_null() {
                DestroyMenu(bar);
                return false;
            }
            for &(id, label) in entries {
                let title = wide(label);
                if AppendMenuW(popup, if id == 0 { 0x800 } else { 0 }, id, title.as_ptr()) == 0 {
                    DestroyMenu(popup);
                    DestroyMenu(bar);
                    return false;
                }
            }
            if AppendMenuW(bar, 0x10, popup as usize, wide(name).as_ptr()) == 0 {
                DestroyMenu(popup);
                DestroyMenu(bar);
                return false;
            }
        }
        if SetMenu(window, bar) == 0 {
            DestroyMenu(bar);
            return false;
        }
        true
    }
}

/// Paint the standard raised/sunken classic edge for an owner-drawn button,
/// returning the inner content rectangle. The application owns its content.
pub fn button_face(item: &DrawItem) -> Rect {
    unsafe {
        let dc = item.dc;
        let mut r = item.rect;
        FillRect(dc, &r, GetSysColorBrush(15));
        let pressed = item.state & 1 != 0;
        for (light, dark) in if pressed {
            [(16, 20), (21, 22)]
        } else {
            [(20, 21), (22, 16)]
        } {
            if r.right - r.left < 2 || r.bottom - r.top < 2 {
                break;
            }
            for (edge, color) in [
                (rect(r.left, r.top, r.right - r.left, 1), light),
                (rect(r.left, r.top, 1, r.bottom - r.top), light),
                (rect(r.left, r.bottom - 1, r.right - r.left, 1), dark),
                (rect(r.right - 1, r.top, 1, r.bottom - r.top), dark),
            ] {
                FillRect(dc, &edge, GetSysColorBrush(color));
            }
            r.left += 1;
            r.top += 1;
            r.right -= 1;
            r.bottom -= 1;
        }
        if item.state & 0x10 != 0 && item.state & 4 == 0 {
            let focus = rect(
                r.left + 1,
                r.top + 1,
                (r.right - r.left - 2).max(0),
                (r.bottom - r.top - 2).max(0),
            );
            for x in (focus.left..focus.right).step_by(2) {
                for y in [focus.top, focus.bottom - 1] {
                    FillRect(dc, &rect(x, y, 1, 1), GetSysColorBrush(18));
                }
            }
            for y in (focus.top..focus.bottom).step_by(2) {
                for x in [focus.left, focus.right - 1] {
                    FillRect(dc, &rect(x, y, 1, 1), GetSysColorBrush(18));
                }
            }
        }
        if pressed {
            r.left += 1;
            r.top += 1;
            r.right += 1;
            r.bottom += 1;
        }
        r
    }
}

pub fn owner_button_text(item: &DrawItem, text: &str, color: u32) {
    let mut r = button_face(item);
    unsafe {
        SelectObject(item.dc, GetStockObject(DEFAULT_GUI_FONT));
        SetTextColor(
            item.dc,
            if item.state & 4 != 0 {
                GetSysColor(17)
            } else {
                color
            },
        );
        SetBkMode(item.dc, 1);
        let units = wide(text);
        DrawTextW(
            item.dc,
            units.as_ptr(),
            -1,
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | 1,
        );
    }
}

pub fn program_icon(window: Handle, art: &deados_branding::program::Art) -> bool {
    caption_icon(window, &art.rows, art.palette)
}

/// Build a small icon from caller-owned original pixel artwork. The bitmap
/// is a standard bottom-up RT_ICON image; USER copies it on creation.
pub fn caption_icon(window: Handle, art: &[&str; 16], palette: &[(u8, u32)]) -> bool {
    let mut data = [0u8; 1128];
    for (offset, value) in [(0, 40u32), (4, 16), (8, 32), (12, 0x00200001), (20, 1024)] {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (y, row) in art.iter().enumerate() {
        if row.len() != 16 {
            return false;
        }
        for (x, c) in row.bytes().enumerate() {
            let flip = 15 - y;
            let start = 40 + (flip * 16 + x) * 4;
            if let Some((_, rgb)) = palette.iter().find(|(key, _)| *key == c) {
                data[start..start + 4]
                    .copy_from_slice(&(0xff000000 | rgb & 0xffffff).to_le_bytes());
            } else {
                data[1064 + flip * 4 + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    unsafe {
        let icon =
            CreateIconFromResourceEx(data.as_mut_ptr(), data.len() as u32, 1, 0x30000, 16, 16, 0);
        if icon.is_null() {
            return false;
        }
        let previous = SendMessageW(window, 0x80, 0, icon as isize) as Handle;
        if SendMessageW(window, 0x7f, 0, 0) != icon as isize {
            DestroyIcon(icon);
            return false;
        }
        if !previous.is_null() {
            DestroyIcon(previous);
        }
        true
    }
}
pub fn release_caption_icon(window: Handle) {
    unsafe {
        let icon = SendMessageW(window, 0x80, 0, 0) as Handle;
        if !icon.is_null() {
            DestroyIcon(icon);
        }
    }
}
