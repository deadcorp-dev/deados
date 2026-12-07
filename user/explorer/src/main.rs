//! explorer: the DeadOS taskbar.
//!
//! The session's shell. It shows the taskbar along the bottom of the screen:
//! the DeadOS chevron as the start button, which opens the start menu (Run...
//! and Shut down...), and a clock. As on Windows, the taskbar window has the class
//! Shell_TrayWnd, so programs that look for the taskbar find it. It is an
//! ordinary Win32 GUI program using public Win32 contracts and selected native
//! shutdown declarations.
#![no_std]
#![no_main]

extern crate alloc;
extern crate deados_startup;

mod clock;
mod menu;
mod paint;
mod shutdown;

use win32::text::wide;
use win32::*;

/// Classic single-row taskbar at 96 DPI.
pub const HEIGHT: i32 = 28;
static mut START_PRESSED: bool = false;
static mut TASK_PRESSED: Handle = core::ptr::null_mut();
/// Checks the clock once a second and repaints it when the minute changes.
const CLOCK_TIMER: usize = 1;
const CLASS: [u16; 14] = wide("Shell_TrayWnd\0");
/// The window procedure's absolute address, read from data. Like any ordinary
/// DYNAMICBASE image, explorer thereby carries a base relocation table, which
/// the kernel's image loader requires and applies.
static PROCEDURE: WindowProc = taskbar;

unsafe extern "system" fn taskbar(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize {
    match message {
        WM_CREATE => {
            unsafe { SetTimer(window, CLOCK_TIMER, 1000, None) };
            0
        }
        WM_TIMER if wparam == CLOCK_TIMER => {
            if paint::changed() {
                unsafe { InvalidateRect(window, core::ptr::null(), 0) };
            }
            0
        }
        // WM_PAINT covers the whole client area, so there is nothing to erase.
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut paint = PaintStruct::new();
            unsafe {
                let dc = BeginPaint(window, &mut paint);
                if !dc.is_null() {
                    paint::paint(window, dc, START_PRESSED, TASK_PRESSED);
                }
                EndPaint(window, &paint);
            }
            0
        }
        0x0201 => {
            let (x, y) = (i32::from(lparam as i16), i32::from((lparam >> 16) as i16));
            if paint::contains(paint::START, x, y) {
                unsafe {
                    START_PRESSED = true;
                    SetCapture(window);
                    InvalidateRect(window, &paint::START, 0);
                }
            } else if let Some(task) = paint::task_at(window, x, y) {
                unsafe {
                    TASK_PRESSED = task;
                    SetCapture(window);
                    InvalidateRect(window, core::ptr::null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = (i32::from(lparam as i16), i32::from((lparam >> 16) as i16));
            if unsafe { START_PRESSED } {
                unsafe {
                    ReleaseCapture();
                }
                if paint::contains(paint::START, x, y) {
                    menu::show(window);
                }
                unsafe {
                    START_PRESSED = false;
                    InvalidateRect(window, &paint::START, 0);
                }
            } else {
                let task = unsafe { TASK_PRESSED };
                if !task.is_null() {
                    unsafe {
                        ReleaseCapture();
                        TASK_PRESSED = core::ptr::null_mut();
                    }
                    if paint::task_at(window, x, y) == Some(task) {
                        unsafe {
                            SetForegroundWindow(task);
                        }
                    }
                    unsafe {
                        InvalidateRect(window, core::ptr::null(), 0);
                    }
                }
            }
            0
        }
        0x0215 | 0x001f => {
            unsafe {
                START_PRESSED = false;
                TASK_PRESSED = core::ptr::null_mut();
                InvalidateRect(window, core::ptr::null(), 0);
            }
            0
        }
        WM_RBUTTONUP => {
            menu::show_context(window, i32::from(lparam as i16));
            0
        }
        WM_DESTROY => {
            menu::destroy();
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Start a program by its command line, as the Run box would, and let it go.
fn launch(command: &str) {
    // CreateProcessW may write to its command line, so it gets a copy.
    let mut line = [0u16; 64];
    for (unit, byte) in line[..63].iter_mut().zip(command.bytes()) { *unit = u16::from(byte); }
    let startup = StartupInfo::new();
    let mut information = ProcessInformation::new();
    let (none, unset) = (core::ptr::null(), core::ptr::null());
    unsafe {
        if CreateProcessW(none, line.as_mut_ptr(), unset, unset, 0, 0, unset, none, &startup, &mut information) != 0 {
            CloseHandle(information.thread);
            CloseHandle(information.process);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let null = core::ptr::null_mut();
    unsafe {
        let instance = GetModuleHandleW(core::ptr::null());
        let class = WindowClass {
            size: size_of::<WindowClass>() as u32, style: 0,
            procedure: Some(core::ptr::read_volatile(&PROCEDURE)), class_extra: 0, window_extra: 0,
            instance, icon: null, cursor: null, background: null, menu_name: core::ptr::null(),
            class_name: CLASS.as_ptr(), small_icon: null,
        };
        if RegisterClassExW(&class) == 0 { ExitProcess(1) }
        let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        // A plain popup, shown without taking activation from the program in front.
        // TODO: WS_EX_TOOLWINDOW | WS_EX_TOPMOST, once the kernel admits them.
        let window = CreateWindowExW(0, CLASS.as_ptr(), core::ptr::null(), WS_POPUP,
            0, height - HEIGHT, width, HEIGHT, null, null, instance, core::ptr::null());
        if window.is_null() { ExitProcess(2) }
        if !menu::create(instance, height - HEIGHT) { ExitProcess(3) }
        ShowWindow(window, SW_SHOWNOACTIVATE);
        let mut message = Message::new();
        loop {
            match GetMessageW(&mut message, null, 0, 0) {
                0 => ExitProcess(message.wparam as u32),
                -1 => ExitProcess(4),
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}
