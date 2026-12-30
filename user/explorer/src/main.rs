//! Explorer hosts the DeadOS desktop, taskbar and file browser.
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

mod battery;
mod bluetooth;
mod camera;
mod clock;
mod computer;
mod desktop;
mod display;
mod install;
mod menu;
mod network;
mod paint;
mod preferences;
mod request;
mod shutdown;
mod speaker;

use win32::text::wide;
use win32::*;

fn bar_height() -> i32 {
    deados_abi::taskbar_height(desktop::modern())
}

fn apply_appearance(appearance: deados_abi::Appearance) -> bool {
    unsafe {
        if shell32::SHDesktopService(shell32::HOST_APPEARANCE, appearance as usize, 0) != 1 {
            return false;
        }
        network::close();
        speaker::panel::close();
        HOT = Press::None;
        menu::set_top(GetSystemMetrics(SM_CYSCREEN) - deados_abi::taskbar_height(appearance.modern()));
    }
    true
}

// Both shell surfaces redraw in full. Retaining their old overlap during
// a resize can leave a second build label or clock at the former edge.
unsafe fn resize_shell(window: Handle, y: i32, width: i32, height: i32) {
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_NOCOPYBITS: u32 = 0x0100;
    unsafe {
        SetWindowPos(
            window,
            core::ptr::null_mut(),
            0,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    None,
    Start,
    Explorer,
    Task(Handle),
    Desktop,
    UsbStorage,
    Battery,
    Network,
    Speaker,
}
static mut HOT: Press = Press::None;
static mut PRESSED: Press = Press::None;
static mut INSIDE: bool = false;
static mut START_TRACKING: bool = false;
// Shell GUI thread only. Refresh on device broadcasts, never during layout.
static mut USB_DRIVES: u32 = 0;
static mut DESKTOP: Option<alloc::vec::Vec<(Handle, bool)>> = None;
static mut DESKTOP_FOREGROUND: Handle = core::ptr::null_mut();
/// Checks the clock once a second and repaints it when the minute changes.
const CLOCK_TIMER: usize = 1;
const LEVEL_TIMER: usize = 2;
// Transient feedback beside the tray. Only accessed by the shell GUI thread.
static mut LEVEL: Option<(&'static str, Option<u8>)> = None;
fn show_level(window: Handle, name: &'static str, value: Option<u8>) {
    unsafe {
        if SetTimer(window, LEVEL_TIMER, 1700, None) != 0 {
            LEVEL = Some((name, value));
        }
        InvalidateRect(window, core::ptr::null(), 0);
    }
}
const TRAY_CHANGED: u32 = 0x8100;
const SELECT_FILE: u32 = TRAY_CHANGED + 1;
const REFRESH_FOLDER: u32 = TRAY_CHANGED + 2;
const CLASS: [u16; 14] = wide("Shell_TrayWnd\0");
/// The window procedure's absolute address, read from data. Like any ordinary
/// DYNAMICBASE image, explorer thereby carries a base relocation table, which
/// the kernel's image loader requires and applies.
static PROCEDURE: WindowProc = taskbar;

pub fn desktop_shown() -> bool {
    unsafe {
        (&*(&raw const DESKTOP))
            .as_ref()
            .is_some_and(|items| !items.is_empty())
    }
}
pub fn toggle_desktop(owner: Handle) {
    unsafe {
        let saved = (&mut *(&raw mut DESKTOP)).take();
        if let Some(windows) = saved {
            for (window, maximized) in windows {
                if IsWindowVisible(window) != 0 && IsIconic(window) != 0 {
                    ShowWindow(window, if maximized { 3 } else { 9 });
                }
            }
            if !DESKTOP_FOREGROUND.is_null() {
                SetForegroundWindow(DESKTOP_FOREGROUND);
            }
            DESKTOP_FOREGROUND = core::ptr::null_mut();
        } else if let Ok(tasks) = win32::gui::titled_windows() {
            DESKTOP_FOREGROUND = GetForegroundWindow();
            let mut saved = alloc::vec::Vec::new();
            for (window, _) in tasks {
                if IsIconic(window) == 0 {
                    let maximized = IsZoomed(window) != 0;
                    ShowWindow(window, 6);
                    if IsIconic(window) != 0 {
                        saved.push((window, maximized));
                    }
                }
            }
            if !saved.is_empty() {
                DESKTOP = Some(saved);
            }
        }
        InvalidateRect(owner, core::ptr::null(), 0);
    }
}
pub fn open_start(owner: Handle) {
    unsafe {
        if START_TRACKING {
            EndMenu();
            return;
        }
        START_TRACKING = true;
        InvalidateRect(owner, core::ptr::null(), 0);
    }
    let command = menu::show(owner);
    unsafe {
        START_TRACKING = false;
        InvalidateRect(owner, core::ptr::null(), 0);
    }
    menu::invoke(command);
}
fn refresh_usb(window: Handle) {
    unsafe {
        let drives = shell32::SHDesktopService(shell32::HOST_USB_DRIVES, 0, 0) as u32;
        if USB_DRIVES != drives {
            USB_DRIVES = drives;
            InvalidateRect(window, core::ptr::null(), 0);
        }
    }
}

fn hit(window: Handle, x: i32, y: i32) -> Press {
    if desktop::modern() {
        paint::modern::hit(window, x, y)
    } else if paint::contains(paint::START, x, y) {
        Press::Start
    } else if let Some(button) = paint::tray_hit(window, x, y) {
        button
    } else if let Some(task) = paint::task_at(window, x, y) {
        Press::Task(task)
    } else {
        Press::None
    }
}
unsafe extern "system" fn taskbar(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    unsafe {
        match message {
            TRAY_CHANGED if wparam == 0x100 => {
                network::close();
                speaker::panel::close();
                shutdown::ask();
                0
            }
            TRAY_CHANGED => {
                if (1..=101).contains(&wparam) {
                    show_level(window, "Brightness", Some((wparam - 1) as u8));
                }
                InvalidateRect(window, core::ptr::null(), 0);
                0
            }
            // WM_DEVICECHANGE / DBT_DEVNODES_CHANGED
            0x219 if wparam == 7 => {
                refresh_usb(window);
                0
            }
            SELECT_FILE => {
                let mut path = [0u16; 260];
                if shell32::SHDesktopService(shell32::HOST_SELECTION, path.as_mut_ptr() as usize, 0)
                    != 0
                {
                    computer::select_path(&runtime::string(&path));
                }
                0
            }
            REFRESH_FOLDER => {
                computer::refresh_open();
                0
            }
            0x201 | 0x202 | 0x204 | 0x205
                if PRESSED == Press::None && paint::notify(window, message, lparam) =>
            {
                0
            }
            WM_DISPLAYCHANGE => {
                network::close();
                speaker::panel::close();
                let width = GetSystemMetrics(SM_CXSCREEN);
                let height = GetSystemMetrics(SM_CYSCREEN);
                menu::set_top(height - bar_height());
                resize_shell(window, height - bar_height(), width, bar_height());
                0
            }
            WM_CREATE => {
                network::refresh();
                battery::refresh();
                computer::panel::listen();
                SetTimer(window, CLOCK_TIMER, 1000, None);
                0
            }
            WM_TIMER if wparam == CLOCK_TIMER => {
                computer::panel::receive();
                network::auto_connect();
                let changed = network::refresh() | battery::refresh();
                if paint::changed() || changed {
                    InvalidateRect(window, core::ptr::null(), 0);
                }
                0
            }
            WM_TIMER if wparam == LEVEL_TIMER => {
                KillTimer(window, LEVEL_TIMER);
                LEVEL = None;
                InvalidateRect(window, core::ptr::null(), 0);
                0
            }
            0x312 if wparam == 11 => {
                display::project(window);
                0
            }
            0x312 if (6..=8).contains(&wparam) => {
                speaker::hotkey(window, wparam);
                0
            }
            0x312 if wparam == 9 || wparam == 10 => {
                if let Some(level) = display::brightness(Some(wparam == 10)) {
                    show_level(window, "Brightness", Some(level));
                }
                0
            }
            0x312 => {
                speaker::panel::close();
                if matches!(wparam, 1..=3 | 5) {
                    network::close();
                }
                match wparam as i32 {
                    1 => open_start(window),
                    2 => launch("run.exe"),
                    3 => toggle_desktop(window),
                    4 => network::toggle(window, true),
                    5 => computer::explore(),
                    _ => {}
                }
                0
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(window, &mut ps);
                if !dc.is_null() {
                    let pressed = if INSIDE { PRESSED } else { Press::None };
                    paint::paint(window, dc, pressed, HOT, START_TRACKING);
                }
                EndPaint(window, &ps);
                0
            }
            0x201 => {
                let (x, y) = win32::gui::coordinates(lparam);
                let press = hit(window, x, y);
                if press != Press::None {
                    PRESSED = press;
                    INSIDE = true;
                    SetCapture(window);
                    InvalidateRect(window, core::ptr::null(), 0);
                }
                0
            }
            0x2a3 => {
                HOT = Press::None;
                InvalidateRect(window, core::ptr::null(), 0);
                0
            }
            0x200 => {
                if desktop::modern() && PRESSED == Press::None {
                    let (x, y) = win32::gui::coordinates(lparam);
                    let hot = hit(window, x, y);
                    if HOT != hot {
                        HOT = hot;
                        TrackMouseEvent(&mut MouseTracking {
                            size: size_of::<MouseTracking>() as u32,
                            flags: 2, // TME_LEAVE
                            window,
                            hover_time: 0,
                        });
                        InvalidateRect(window, core::ptr::null(), 0);
                    }
                }
                if PRESSED != Press::None {
                    let (x, y) = win32::gui::coordinates(lparam);
                    let inside = hit(window, x, y) == PRESSED;
                    if INSIDE != inside {
                        INSIDE = inside;
                        InvalidateRect(window, core::ptr::null(), 0);
                    }
                }
                0
            }
            WM_LBUTTONUP => {
                let (x, y) = win32::gui::coordinates(lparam);
                let press = PRESSED;
                let inside = hit(window, x, y) == press;
                PRESSED = Press::None;
                INSIDE = false;
                if GetCapture() == window {
                    ReleaseCapture();
                }
                if inside {
                    match press {
                        Press::Start => open_start(window),
                        Press::Explorer => computer::explore(),
                        Press::Task(task) => {
                            if GetForegroundWindow() == task && IsIconic(task) == 0 {
                                ShowWindow(task, 6);
                            } else {
                                SetForegroundWindow(task);
                            }
                        }
                        Press::Desktop => toggle_desktop(window),
                        Press::UsbStorage => computer::show_usb(USB_DRIVES),
                        Press::Battery => battery::show(window),
                        Press::Network => network::toggle(window, false),
                        Press::Speaker => speaker::panel::open(window),
                        Press::None => {}
                    }
                }
                InvalidateRect(window, core::ptr::null(), 0);
                0
            }
            0x215 | 0x1f => {
                PRESSED = Press::None;
                INSIDE = false;
                InvalidateRect(window, core::ptr::null(), 0);
                0
            }
            WM_RBUTTONUP => {
                let (x, y) = win32::gui::coordinates(lparam);
                if paint::contains(paint::speaker(window), x, y) {
                    speaker::menu(window);
                    InvalidateRect(window, core::ptr::null(), 0);
                } else {
                    menu::show_context(window, x, y);
                }
                0
            }
            0x2c => menu::measure(lparam),
            0x2b => menu::draw(lparam),
            0x120 => menu::mnemonic(wparam, lparam),
            WM_DESTROY => {
                KillTimer(window, CLOCK_TIMER);
                KillTimer(window, LEVEL_TIMER);
                computer::panel::shutdown();
                network::close();
                speaker::panel::close();
                for id in 1..=10 {
                    UnregisterHotKey(window, id);
                }
                menu::destroy();
                paint::destroy();
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}
/// Start a program by its command line, as the Run box would, and let it go.
fn launch(command: &str) {
    // CreateProcessW may write to its command line, so it gets a copy.
    let mut line = win32::runtime::wide(command);
    let startup = StartupInfo::new();
    let mut information = ProcessInformation::new();
    let (none, unset) = (core::ptr::null(), core::ptr::null());
    unsafe {
        if CreateProcessW(
            none,
            line.as_mut_ptr(),
            unset,
            unset,
            0,
            0,
            unset,
            none,
            &startup,
            &mut information,
        ) != 0
        {
            CloseHandle(information.thread);
            CloseHandle(information.process);
        } else {
            let error = GetLastError();
            let text = win32::runtime::wide(&alloc::format!(
                "Unable to start {command} (error {error})."
            ));
            MessageBoxW(
                core::ptr::null_mut(),
                text.as_ptr(),
                win32::runtime::wide("DeadOS").as_ptr(),
                0x10,
            );
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let null = core::ptr::null_mut();
    unsafe {
        // A second Explorer is an independent browser, with no desktop,
        // shell registration or taskbar of its own.
        if !GetShellWindow().is_null() {
            if !paint::init() || !computer::standalone() {
                ExitProcess(1);
            }
            message_loop();
        }
        let instance = GetModuleHandleW(core::ptr::null());
        let class = WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(core::ptr::read_volatile(&PROCEDURE)),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: null,
            cursor: null,
            background: null,
            menu_name: core::ptr::null(),
            class_name: CLASS.as_ptr(),
            small_icon: null,
        };
        if RegisterClassExW(&class) == 0
            || !bluetooth::register(WindowClass { ..class })
            || !camera::register(WindowClass { ..class })
            || !speaker::panel::register(WindowClass { ..class })
            || !network::register(class)
        {
            ExitProcess(1)
        }
        let mut preferences = preferences::Preferences::load();
        display::restore_mode(preferences.mode);
        desktop::install(preferences.clone());
        let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        // Create shell icons before other normal windows, without activation
        // or a taskbar entry. The desktop work area stays below applications.
        if !paint::init() || !desktop::create(instance, width, height) {
            ExitProcess(3);
        }
        // The taskbar occupies the topmost band without stealing foreground
        // activation, so clicking an active task can actually minimize it.
        let window = CreateWindowExW(
            0x08000008,
            CLASS.as_ptr(),
            core::ptr::null(),
            WS_POPUP,
            0,
            height - bar_height(),
            width,
            bar_height(),
            null,
            null,
            instance,
            core::ptr::null(),
        );
        if window.is_null() {
            ExitProcess(2)
        }
        if !menu::create(instance, height - bar_height()) {
            ExitProcess(3)
        }
        if shell32::SHDesktopService(
            shell32::HOST_REGISTER,
            window as usize,
            TRAY_CHANGED as isize,
        ) == 0
        {
            ExitProcess(3)
        }
        if shell32::SHDesktopService(shell32::HOST_DESKTOP, desktop::window() as usize, 0) == 0 {
            ExitProcess(3)
        }
        if !apply_appearance(preferences.appearance) {
            // A saved style can outgrow the current session's surface arena.
            if !preferences.appearance.modern() || !apply_appearance(deados_abi::Appearance::Classic) {
                ExitProcess(3);
            }
            preferences.appearance = deados_abi::Appearance::Classic;
            desktop::install(preferences);
        }
        refresh_usb(window);
        desktop::show_installer();
        // Hardware shortcuts use ordinary window-bound WM_HOTKEY dispatch.
        // No executable-name or taskbar-specific condition lives in USER.
        RegisterHotKey(window, 1, 0x4002, 27); // Ctrl+Esc
        RegisterHotKey(window, 2, 0x4008, 82); // Win+R
        RegisterHotKey(window, 3, 0x4008, 68); // Win+D
        RegisterHotKey(window, 4, 0x4008, 66); // Win+B
        RegisterHotKey(window, 5, 0x4008, 69); // Win+E
        RegisterHotKey(window, 11, 0x4008, 80); // Win+P
        if speaker::state() != 0 {
            RegisterHotKey(window, 6, 0x4000, 0xad); // Mute, no repeat
            RegisterHotKey(window, 7, 0, 0xae); // Volume down
            RegisterHotKey(window, 8, 0, 0xaf); // Volume up
        }
        if display::brightness(None).is_some() {
            RegisterHotKey(window, 9, 8, 0x78); // Win+F9
            RegisterHotKey(window, 10, 8, 0x79); // Win+F10
        }
        ShowWindow(window, SW_SHOWNOACTIVATE);
        message_loop()
    }
}

fn message_loop() -> ! {
    unsafe {
        let mut message = Message::new();
        loop {
            match GetMessageW(&mut message, core::ptr::null_mut(), 0, 0) {
                0 => {
                    paint::destroy();
                    ExitProcess(message.wparam as u32);
                }
                -1 => ExitProcess(4),
                _ => {
                    if bluetooth::pretranslate(&mut message) || camera::pretranslate(&mut message) || computer::pretranslate(&message) {
                        continue;
                    }
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}
