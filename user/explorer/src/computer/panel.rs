//! Control Panel is a virtual Explorer folder. Its items have actions but no
//! filesystem objects. The path key is local to this view and tracks selection.
use super::*;
use crate::request;

pub(super) const LOCATION: &str = "Control Panel";
const DISPLAY: [u16; 15] = text::wide("DeadOS.Display\0");

pub(super) fn rows() -> Vec<Row> {
    let item = |name: &str, description: &str, icon, open: fn(Handle)| Row {
        applet: Some(open),
        icon,
        name: name.into(),
        path: name.into(),
        detail: description.into(),
        status: String::new(),
        directory: false,
        read_only: true,
        bytes: 0,
        attributes: 0,
        written: [0; 2],
        space: None,
    };
    alloc::vec![
        item(
            "Device Manager",
            "View installed hardware and device status.",
            art::DEVICES,
            |_| {
                crate::launch("devmgmt.exe");
            }
        ),
        item(
            "Display",
            "Change the desktop background and resolution.",
            art::DISPLAY,
            display
        ),
        item(
            "System",
            "View processor, memory, graphics and storage.",
            art::COMPUTER,
            system::show
        ),
    ]
}

pub(crate) fn open() {
    explore();
    unsafe {
        if !WINDOW.is_null() {
            commands::command(WINDOW, CONTROL_PANEL);
        }
    }
}

fn display(owner: Handle) {
    // Only the desktop process has the current wallpaper and display draft.
    if crate::desktop::window().is_null() {
        request::send(&DISPLAY);
    } else {
        crate::display::ask(owner);
    }
}

// The shell thread consumes auto-reset signals on its existing timer.
static mut OPEN_PANEL: Handle = null_mut();
static mut OPEN_DISPLAY: Handle = null_mut();

pub(crate) fn listen() {
    unsafe {
        OPEN_PANEL = CreateEventW(null(), 0, 0, request::PANEL.as_ptr());
        OPEN_DISPLAY = CreateEventW(null(), 0, 0, DISPLAY.as_ptr());
    }
}

pub(crate) fn receive() {
    unsafe {
        if !OPEN_PANEL.is_null() && WaitForSingleObject(OPEN_PANEL, 0) == 0 {
            open();
        }
        if !OPEN_DISPLAY.is_null() && WaitForSingleObject(OPEN_DISPLAY, 0) == 0 {
            crate::display::ask(null_mut());
        }
    }
}

pub(crate) fn shutdown() {
    unsafe {
        for event in [OPEN_PANEL, OPEN_DISPLAY] {
            if !event.is_null() {
                CloseHandle(event);
            }
        }
        OPEN_PANEL = null_mut();
        OPEN_DISPLAY = null_mut();
    }
}
