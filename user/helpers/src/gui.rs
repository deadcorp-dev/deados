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
        const CW_USEDEFAULT: i32 = i32::MIN;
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
                cursor: LoadCursorW(null_mut(), 32512usize as *const u16), // IDC_ARROW
                background: (self.background + 1) as usize as Handle,
                menu_name: null(),
                class_name: class_name.as_ptr(),
                small_icon: null_mut(),
            };
            if RegisterClassExW(&class) == 0 {
                ExitProcess(1);
            }
            AdjustWindowRectEx(&mut size, style, 0, WS_EX_CONTROLPARENT);
            let window = CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class_name.as_ptr(),
                title.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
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
