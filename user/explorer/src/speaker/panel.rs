//! Single output level flyout. As in the network popup, capture belongs
//! to the panel until dismissal, including while dragging past either end.
use crate::paint::{self, contains, edge, fill};
use core::ptr::{null, null_mut};
use win32::*;

const CLASS: [u16; 19] = text::wide("DeadOS_VolumePopup\0");
const WIDTH: i32 = 81;
const HEIGHT: i32 = 136;
const TOP: i32 = 40;
const BOTTOM: i32 = 94;
const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}
const MUTE: Rect = rect(7, 112, 74, 133);
const TRACK: Rect = rect(27, 27, 57, 108);

#[derive(Clone, Copy, PartialEq)]
enum Press {
    None,
    Mute,
    Thumb { offset: i32, last: i32 },
}

// Only the taskbar thread creates or dispatches this single popup.
static mut PANEL: Handle = null_mut();
static mut OWNER: Handle = null_mut();
static mut PREVIOUS: Handle = null_mut();
static mut MUTE_FOCUS: bool = false;
static mut PRESS: Press = Press::None;

pub fn register(mut class: WindowClass) -> bool {
    class.procedure = Some(procedure);
    class.class_name = CLASS.as_ptr();
    unsafe { RegisterClassExW(&class) != 0 }
}

pub fn visible() -> bool {
    unsafe { !PANEL.is_null() }
}

pub(super) fn refresh() {
    if visible() {
        unsafe { InvalidateRect(PANEL, null(), 0) };
    }
}

pub fn close() {
    unsafe {
        if visible() {
            DestroyWindow(PANEL);
        }
    }
}

pub fn open(owner: Handle) {
    if visible() {
        close();
        return;
    }
    if super::state() == 0 {
        super::menu(owner);
        return;
    }
    let at = paint::speaker(owner);
    unsafe {
        let x = ((at.left + at.right - WIDTH) / 2)
            .clamp(0, (GetSystemMetrics(SM_CXSCREEN) - WIDTH).max(0));
        let y = (GetSystemMetrics(SM_CYSCREEN) - crate::bar_height() - HEIGHT).max(0);
        let previous = GetForegroundWindow();
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW | 8,
            CLASS.as_ptr(),
            null(),
            WS_POPUP,
            x,
            y,
            WIDTH,
            HEIGHT,
            owner,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if h.is_null() {
            return;
        }
        PANEL = h;
        PREVIOUS = previous;
        OWNER = owner;
        PRESS = Press::None;
        MUTE_FOCUS = false;
        ShowWindow(h, 5);
        SetForegroundWindow(h);
        SetFocus(h);
        SetCapture(h);
        if GetCapture() != h {
            close();
        }
    }
}

fn level(value: usize) -> i32 {
    (value & 255).saturating_sub(1) as i32
}
fn thumb(value: usize) -> i32 {
    BOTTOM - (level(value) * (BOTTOM - TOP) + 50) / 100
}

fn drag(y: i32) {
    let travel = BOTTOM - TOP;
    change(((BOTTOM - y).clamp(0, travel) * 100 + travel / 2) / travel);
}

fn change(next: i32) {
    let n = next.clamp(0, 100);
    unsafe {
        shell32::SHDesktopService(shell32::HOST_AUDIO, 2, n as isize);
    }
}

unsafe extern "system" fn procedure(h: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(h, &mut ps);
                if !dc.is_null() {
                    render(dc, super::state());
                }
                EndPaint(h, &ps);
                return 0;
            }
            WM_KEYDOWN => {
                let n = level(super::state());
                match wp {
                    27 | 13 => {
                        close();
                        return 0;
                    }
                    9 => MUTE_FOCUS = !MUTE_FOCUS,
                    32 | 77 => super::toggle(),
                    37 | 40 => change(n - 1),
                    38 | 39 => change(n + 1),
                    33 => change(n + 10),
                    34 => change(n - 10),
                    35 => change(0),
                    36 => change(100),
                    _ => return DefWindowProcW(h, msg, wp, lp),
                }
            }
            0x20a => change(level(super::state()) + 5 * ((wp >> 16) as i16 as i32 / 120)),
            0x201 | 0x204 => {
                let (x, y) = gui::coordinates(lp);
                if !contains(rect(0, 0, WIDTH, HEIGHT), x, y) || msg == 0x204 {
                    close();
                    return 0;
                }
                if contains(TRACK, x, y) {
                    MUTE_FOCUS = false;
                    let diff = y - thumb(super::state());
                    let offset = if diff.abs() <= 6 { diff } else { 0 };
                    PRESS = Press::Thumb { offset, last: y };
                    if diff.abs() > 6 {
                        drag(y);
                    }
                } else if contains(MUTE, x, y) {
                    MUTE_FOCUS = true;
                    PRESS = Press::Mute;
                }
            }
            0x200 | WM_LBUTTONUP => {
                let (x, y) = gui::coordinates(lp);
                match PRESS {
                    Press::Thumb { offset, last } => {
                        if y != last {
                            PRESS = Press::Thumb { offset, last: y };
                            drag(y - offset);
                        }
                    }
                    Press::Mute if msg == WM_LBUTTONUP => {
                        if contains(MUTE, x, y) {
                            super::toggle();
                        }
                    }
                    _ => return 0,
                }
                if msg == WM_LBUTTONUP {
                    PRESS = Press::None;
                }
            }
            0x1f | 0x215 | 8 | WM_CLOSE | WM_DISPLAYCHANGE => {
                if PANEL == h {
                    close();
                }
                return 0;
            }
            WM_DESTROY if PANEL == h => {
                let owner = OWNER;
                let previous = PREVIOUS;
                PANEL = null_mut();
                OWNER = null_mut();
                PREVIOUS = null_mut();
                PRESS = Press::None;
                if GetCapture() == h {
                    ReleaseCapture();
                }
                if GetForegroundWindow() == h
                    && !previous.is_null()
                    && IsWindowVisible(previous) != 0
                {
                    SetForegroundWindow(previous);
                }
                InvalidateRect(owner, null(), 0);
                return 0;
            }
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
        InvalidateRect(h, null(), 0);
        InvalidateRect(OWNER, null(), 0);
        0
    }
}

// Classic tray layout. The focus rectangle encloses the tickless track.
fn render(dc: Handle, value: usize) {
    let y = thumb(value);
    unsafe {
        let inner = edge(dc, rect(0, 0, WIDTH, HEIGHT), 20, 21);
        fill(dc, edge(dc, inner, 22, 16), 15);
        let mode = SetBkMode(dc, 1);
        let ink = SetTextColor(dc, GetSysColor(18));
        let font = SelectObject(dc, GetStockObject(17));
        DrawTextW(
            dc,
            runtime::wide("Volume").as_ptr(),
            -1,
            &mut rect(0, 8, WIDTH, 25),
            DT_SINGLELINE | DT_VCENTER | 1,
        );
        if MUTE_FOCUS {
            DrawFocusRect(dc, &rect(23, 114, 55, 132));
        } else {
            DrawFocusRect(dc, &TRACK);
        }
        let slot = edge(dc, rect(37, 34, 41, 100), 16, 20);
        fill(dc, slot, 21);
        let grip = edge(dc, rect(29, y - 5, 50, y + 6), 22, 21);
        fill(dc, edge(dc, grip, 20, 16), 15);

        let box_edge = edge(dc, rect(9, 117, 22, 130), 16, 20);
        fill(
            dc,
            edge(dc, box_edge, 21, 22),
            if PRESS == Press::Mute { 15 } else { 5 },
        );
        if value & 256 != 0 {
            for i in 0..7 {
                let top = 122 + 2 - (i - 2i32).abs();
                fill(dc, rect(12 + i, top, 13 + i, top + 3), 18);
            }
        }
        DrawTextW(
            dc,
            runtime::wide("&Mute").as_ptr(),
            -1,
            &mut rect(25, 114, 74, 132),
            DT_SINGLELINE | DT_VCENTER,
        );
        SelectObject(dc, font);
        SetTextColor(dc, ink);
        SetBkMode(dc, mode);
    }
}
