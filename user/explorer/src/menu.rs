//! Explorer supplies the classic Start menu's content and owner-drawn artwork.
//! USER owns geometry, tracking, capture, nested popup and callback delivery.
mod programs;
use branding::{RED, WORDMARK, blend, classic::Icon, dib_pixel};
use core::ptr;
use win32::*;

static mut RESOURCE: Handle = ptr::null_mut();
static mut ROOT: Handle = ptr::null_mut();
static mut TOP: i32 = 0;
const OWNERDRAW: u32 = 0x100;
const POPUP: u32 = 0x10;
const GRAYED: u32 = 1;
const BAND: i32 = 22;
const WIDTH: u32 = 189;
#[derive(Clone, Copy)]
struct Entry {
    label: &'static str,
    height: u32,
    icon: Option<Icon>,
    command: usize,
    submenu: bool,
    enabled: bool,
    mnemonic: u16,
}
const ENTRIES: [Entry; 11] = [
    Entry {
        label: "(Empty)",
        height: 29,
        icon: None,
        command: 0,
        submenu: false,
        enabled: false,
        mnemonic: 0,
    },
    Entry {
        label: "",
        height: 9,
        icon: None,
        command: 0,
        submenu: false,
        enabled: false,
        mnemonic: 0,
    },
    Entry {
        label: "&Programs",
        height: 32,
        icon: Some(Icon::Programs),
        command: 0,
        submenu: true,
        enabled: true,
        mnemonic: 80,
    },
    Entry {
        label: "&Documents",
        height: 32,
        icon: Some(Icon::Documents),
        command: 0,
        submenu: true,
        enabled: true,
        mnemonic: 68,
    },
    Entry {
        label: "&Settings",
        height: 32,
        icon: Some(Icon::Settings),
        command: 0,
        submenu: true,
        enabled: true,
        mnemonic: 83,
    },
    Entry {
        label: "Sear&ch",
        height: 32,
        icon: Some(Icon::Search),
        command: 0,
        submenu: false,
        enabled: false,
        mnemonic: 67,
    },
    Entry {
        label: "&Help and Support",
        height: 32,
        icon: Some(Icon::Help),
        command: 0,
        submenu: false,
        enabled: false,
        mnemonic: 72,
    },
    Entry {
        label: "&Run...",
        height: 32,
        icon: Some(Icon::Run),
        command: 1,
        submenu: false,
        enabled: true,
        mnemonic: 82,
    },
    Entry {
        label: "",
        height: 9,
        icon: None,
        command: 0,
        submenu: false,
        enabled: false,
        mnemonic: 0,
    },
    Entry {
        label: "&Log Off...",
        height: 32,
        icon: Some(Icon::Logoff),
        command: 0,
        submenu: false,
        enabled: false,
        mnemonic: 76,
    },
    Entry {
        label: "Sh&ut Down...",
        height: 32,
        icon: Some(Icon::Shutdown),
        command: 2,
        submenu: false,
        enabled: true,
        mnemonic: 85,
    },
];
fn data(id: usize) -> Option<Entry> {
    id.checked_sub(1).and_then(|i| ENTRIES.get(i)).copied()
}
unsafe fn append(popup: Handle, id: usize, label: &str, flags: u32) -> bool {
    let text = win32::runtime::wide(label);
    unsafe { AppendMenuW(popup, flags, id, text.as_ptr()) != 0 }
}
unsafe fn submenu(index: usize) -> Handle {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return menu;
        }
        let ok = match index {
            2 => programs::create(menu),
            3 => append(menu, 30, "&My Documents", 0),
            4 => {
                append(menu, 31, "&Control Panel", 0)
                    && append(menu, 7, "&Taskbar and Start Menu...", GRAYED)
                    && append(menu, 8, "&Display Properties...", 0)
            }
            _ => false,
        };
        if !ok {
            DestroyMenu(menu);
            return ptr::null_mut();
        }
        menu
    }
}
pub fn create(instance: Handle, taskbar_top: i32) -> bool {
    unsafe {
        RESOURCE = LoadMenuW(instance, 100usize as *const u16);
        TOP = taskbar_top;
        ROOT = CreatePopupMenu();
        if RESOURCE.is_null() || ROOT.is_null() {
            destroy();
            return false;
        }
        for (i, entry) in ENTRIES.iter().enumerate() {
            let sub = if entry.submenu {
                submenu(i)
            } else {
                ptr::null_mut()
            };
            if entry.submenu && sub.is_null() {
                destroy();
                return false;
            }
            let flags = OWNERDRAW
                | if entry.submenu { POPUP } else { 0 }
                | if entry.enabled { 0 } else { GRAYED };
            let id = if entry.submenu {
                sub as usize
            } else {
                entry.command
            };
            if AppendMenuW(ROOT, flags, id, (i + 1) as *const u16) == 0 {
                if !sub.is_null() {
                    DestroyMenu(sub);
                }
                destroy();
                return false;
            }
        }
        true
    }
}
pub fn show(owner: Handle) -> i32 {
    unsafe {
        if ROOT.is_null() {
            return 0;
        }
        let start = crate::paint::start(owner);
        let (align, x) = if crate::desktop::centered() {
            (4, (start.left + start.right) / 2)
        } else {
            (0, start.left)
        };
        TrackPopupMenu(ROOT, 0x100 | 0x20 | align, x, TOP, 0, owner, ptr::null())
    }
}
pub fn set_top(top: i32) {
    unsafe {
        TOP = top;
    }
}
pub fn desktop_context(owner: Handle, x: i32, y: i32, computer: bool) {
    unsafe {
        let popup = GetSubMenu(RESOURCE, if computer { 4 } else { 3 });
        if popup.is_null() {
            return;
        }
        match TrackPopupMenu(popup, 0x100 | 0x2, x, y, 0, owner, ptr::null()) {
            40 => {
                InvalidateRect(owner, ptr::null(), 0);
            }
            41 => crate::display::ask(ptr::null_mut()),
            46 => crate::computer::open(),
            17 => crate::computer::explore(),
            47 => crate::computer::system::show(ptr::null_mut()),
            _ => {}
        }
    }
}
pub fn invoke(command: i32) {
    match command {
        1 => crate::launch("run.exe"),
        2 => crate::shutdown::ask(),
        3 => crate::launch("taskmgr.exe"),
        4 => crate::launch("winver.exe"),
        5 => crate::launch("devmgmt.exe"),
        6 => crate::launch("cmd.exe"),
        8 => crate::display::ask(ptr::null_mut()),
        30 => crate::computer::open_documents(),
        31 => crate::computer::panel::open(),
        60 => crate::launch("notepad.exe"),
        61 => crate::launch("calc.exe"),
        62 => crate::launch("winmine.exe"),
        63 => crate::launch("glxgears.exe"),
        64 => crate::computer::explore(),
        65 => crate::camera::open(),
        66 => crate::bluetooth::open(),
        _ => {}
    }
}
pub fn destroy() {
    unsafe {
        for handle in [ROOT, RESOURCE] {
            if !handle.is_null() {
                DestroyMenu(handle);
            }
        }
        ROOT = ptr::null_mut();
        RESOURCE = ptr::null_mut();
    }
}
pub fn show_context(owner: Handle, x: i32, y: i32) {
    unsafe {
        let task = crate::paint::task_at(owner, x, y);
        let start = crate::paint::contains(crate::paint::start(owner), x, y);
        let popup = GetSubMenu(
            RESOURCE,
            if start {
                2
            } else if task.is_some() {
                1
            } else {
                0
            },
        );
        if popup.is_null() {
            return;
        }
        if let Some(task) = task {
            let minimized = IsIconic(task) != 0;
            let maximized = IsZoomed(task) != 0;
            for (id, on) in [
                (10, minimized || maximized),
                (13, !minimized),
                (14, !maximized || minimized),
            ] {
                EnableMenuItem(popup, id, if on { 0 } else { 1 });
            }
            let cmd = TrackPopupMenu(popup, 0x100 | 0x20 | 2, x, TOP, 0, owner, ptr::null());
            match cmd {
                10 => {
                    if minimized {
                        SetForegroundWindow(task);
                    } else {
                        ShowWindow(task, 9);
                    }
                }
                13 => {
                    ShowWindow(task, 6);
                }
                14 => {
                    ShowWindow(task, 3);
                }
                15 => {
                    if PostMessageW(task, WM_CLOSE, 0, 0) == 0 {
                        MessageBoxW(
                            owner,
                            win32::runtime::wide("Unable to close the window.").as_ptr(),
                            win32::runtime::wide("DeadOS").as_ptr(),
                            0x10,
                        );
                    }
                }
                _ => {}
            }
        } else {
            CheckMenuItem(popup, 5, if crate::desktop_shown() { 8 } else { 0 });
            match TrackPopupMenu(popup, 0x100 | 0x20 | 2, x, TOP, 0, owner, ptr::null()) {
                3 => crate::launch("taskmgr.exe"),
                5 => crate::toggle_desktop(owner),
                16 => crate::open_start(owner),
                17 => crate::computer::explore(),
                _ => {}
            }
        }
        InvalidateRect(owner, ptr::null(), 0);
    }
}

/// Measure and draw the root using the ordinary ODT_MENU callback ABI.
pub fn measure(pointer: isize) -> isize {
    if pointer == 0 {
        return 0;
    }
    let m = unsafe { &mut *(pointer as *mut MeasureItem) };
    if m.control_type != 1 {
        return 0;
    }
    let Some(entry) = data(m.data) else {
        return programs::measure(m);
    };
    m.width = WIDTH;
    m.height = entry.height;
    1
}
pub fn mnemonic(wp: usize, lp: isize) -> isize {
    let key = (wp as u16 as u8).to_ascii_uppercase() as u16;
    let root = unsafe { ROOT };
    if lp as Handle != root {
        return programs::mnemonic(root, lp as Handle, key);
    }
    ENTRIES
        .iter()
        .position(|e| e.enabled && e.mnemonic == key)
        .map_or(0, |i| i as isize | (2 << 16))
}
unsafe fn fill(dc: Handle, r: Rect, color: i32) {
    unsafe {
        FillRect(dc, &r, GetSysColorBrush(color));
    }
}
fn banner(dc: Handle, r: Rect) {
    let total = ENTRIES.iter().map(|e| e.height as i32).sum::<i32>() + 3;
    let width = BAND as usize;
    let height = (r.bottom - r.top) as usize;
    let mut pixels = [0u32; 22 * 33];
    let start = total - 93;
    for y in 0..height {
        let global = r.top + y as i32;
        let step = ((global - 3) * 255 / (total - 3)).clamp(0, 255) as u8;
        // Keep the existing vertical gradient, tinted from the authored mark.
        let bg = blend(blend(RED, 0xffffff, 92), RED, step);
        for x in 0..width {
            let coverage = if global >= start && global < total - 5 && (2..20).contains(&x) {
                let sx = (total - 6 - global) as usize * WORDMARK.width / 88;
                let sy = (x - 2) * WORDMARK.height / 18;
                WORDMARK.coverage[sy * WORDMARK.width + sx.min(WORDMARK.width - 1)]
            } else {
                0
            };
            pixels[y * width + x] = dib_pixel(blend(bg, 0xffffff, coverage));
        }
    }
    let info = BitmapInfoHeader::top_down_32(BAND, height as i32);
    unsafe {
        SetDIBitsToDevice(
            dc,
            r.left,
            r.top,
            width as u32,
            height as u32,
            0,
            0,
            0,
            height as u32,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            0,
        );
    }
}
pub fn draw(pointer: isize) -> isize {
    if pointer == 0 {
        return 0;
    }
    let d = unsafe { &*(pointer as *const DrawItem) };
    if d.control_type != 1 {
        return 0;
    }
    if d.window != unsafe { ROOT } {
        return programs::draw(d);
    }
    let Some(entry) = data(d.data) else {
        return 0;
    };
    let dc = d.dc;
    let r = d.rect;
    let selected = d.state & 1 != 0 && entry.enabled;
    unsafe {
        fill(dc, r, 4);
        banner(dc, r);
        let content = Rect {
            left: r.left + BAND,
            ..r
        };
        if entry.label.is_empty() {
            let y = r.top + (r.bottom - r.top) / 2;
            fill(
                dc,
                Rect {
                    left: content.left + 4,
                    right: r.right - 3,
                    top: y,
                    bottom: y + 1,
                },
                16,
            );
            fill(
                dc,
                Rect {
                    left: content.left + 4,
                    right: r.right - 3,
                    top: y + 1,
                    bottom: y + 2,
                },
                20,
            );
            return 1;
        }
        if selected {
            fill(dc, content, 13);
        }
        let background = GetSysColor(if selected { 13 } else { 4 });
        if let Some(icon) = entry.icon {
            crate::paint::icon(
                dc,
                icon,
                content.left + 8,
                r.top + (r.bottom - r.top - 20) / 2,
                20,
                background,
                entry.enabled,
            );
        }
        let old = SelectObject(dc, GetStockObject(17));
        let mode = SetBkMode(dc, 1);
        let color = GetSysColor(if selected {
            14
        } else if entry.enabled {
            7
        } else {
            17
        });
        let prior = SetTextColor(dc, color);
        let text = win32::runtime::wide(entry.label);
        let mut label = Rect {
            left: content.left + 40,
            right: r.right - 13,
            ..r
        };
        if entry.icon.is_none() {
            label.left = content.left + 38;
        }
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32 - 1,
            &mut label,
            DT_SINGLELINE | 4,
        );
        if entry.submenu {
            let mid = (r.top + r.bottom) / 2;
            for row in 0..5 {
                fill(
                    dc,
                    Rect {
                        left: r.right - 8 + row,
                        right: r.right - 7 + row,
                        top: mid - 4 + row,
                        bottom: mid + 5 - row,
                    },
                    if selected { 14 } else { 7 },
                );
            }
        }
        SetTextColor(dc, prior);
        SetBkMode(dc, mode);
        SelectObject(dc, old);
    }
    1
}
