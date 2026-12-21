//! Session-only Classic Bluetooth accessory panel.
use alloc::format;
use core::ptr::{null, null_mut};
use win32::{gui, runtime::wide, *};

pub(crate) static ICON: branding::program::Art = branding::program::Art {
    rows: [
        ".....bbbbbb.....",
        "....bbbwbbbb....",
        "...bbbbwwbbbb...",
        "..bbbbbwbwbbbb..",
        "..bbwbbwbbwbbb..",
        "..bbbwwwbwbbbb..",
        "..bbbbwwwbbbbb..",
        "..bbbbbwwbbbbb..",
        "..bbbbwwwbbbbb..",
        "..bbbwbwbwbbbb..",
        "..bbwbbwbbwbbb..",
        "..bbbbbwbwbbbb..",
        "..bbbbbwwbbbbb..",
        "...bbbbwbbbbb...",
        "....bbbbbbbb....",
        ".....bbbbbb.....",
    ],
    palette: &[(b'b', 0x1166c2), (b'w', 0xffffff)],
};
const CLASS: [u16; 17] = text::wide("DeadOS_Bluetooth\0");
const FIND: u16 = 101;
const TEST: u16 = 102;
const CLOSE: u16 = 103;
const YES: u16 = 104;
const NO: u16 = 105;
const ROW: u16 = 110;
const TIMER: usize = 1;
const ACTIVE: usize = 1 << 56;

// Owned by Explorer's UI thread. Only submit identities and numbers
// that have actually been displayed in this window.
static mut WINDOW: Handle = null_mut();
static mut STATE: usize = 0;
static mut ROWS: [usize; 6] = [0; 6];
static mut REFUSED: bool = false;
fn service(op: usize, data: usize) -> usize {
    unsafe { shell32::SHDesktopService(shell32::HOST_BLUETOOTH, op, data as isize) }
}

pub fn register(mut class: WindowClass) -> bool {
    class.class_name = CLASS.as_ptr();
    class.procedure = Some(procedure);
    unsafe {
        class.background = GetSysColorBrush(COLOR_BTNFACE);
        RegisterClassExW(&class) != 0
    }
}

pub fn open() {
    unsafe {
        if !WINDOW.is_null() {
            ShowWindow(WINDOW, 9);
            SetForegroundWindow(WINDOW);
            return;
        }
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut r = gui::rect(0, 0, 474, 340);
        if AdjustWindowRectEx(&mut r, style, 0, 0) == 0 {
            return;
        }
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let window = CreateWindowExW(
            0,
            CLASS.as_ptr(),
            wide("Bluetooth").as_ptr(),
            style,
            (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
            w,
            h,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if window.is_null() {
            gui::alert(
                null_mut(),
                "Bluetooth",
                "Cannot open the Bluetooth window.",
                MB_ICONERROR,
            );
            return;
        }
        WINDOW = window;
        gui::program_icon(window, &ICON);
        ShowWindow(window, 5);
        SetForegroundWindow(window);
        SetFocus(GetDlgItem(
            window,
            if service(0, 0) == 0 {
                CLOSE.into()
            } else {
                FIND.into()
            },
        ));
    }
}

pub fn pretranslate(m: &mut Message) -> bool {
    unsafe {
        if WINDOW.is_null() || (m.window != WINDOW && IsChild(WINDOW, m.window) == 0) {
            return false;
        }
        if m.message == WM_KEYDOWN && m.wparam == 27 {
            DestroyWindow(WINDOW);
            return true;
        }
        if m.message == WM_KEYDOWN && m.wparam == 13 {
            for id in [FIND, TEST, YES, NO, CLOSE, 110, 111, 112, 113, 114, 115] {
                if m.window == GetDlgItem(WINDOW, id.into()) {
                    SendMessageW(WINDOW, WM_COMMAND, id.into(), m.window as isize);
                    return true;
                }
            }
        }
        if m.message == WM_KEYDOWN && m.wparam == 9 {
            let from = if m.window == WINDOW {
                null_mut()
            } else {
                m.window
            };
            let next = GetNextDlgTabItem(WINDOW, from, i32::from(GetKeyState(16) < 0));
            if !next.is_null() {
                SetFocus(next);
            }
            return true;
        }
        false
    }
}

fn refresh(w: Handle, force: bool) {
    let state = service(0, 0);
    let rows = core::array::from_fn(|i| service(1, i));
    unsafe {
        if !force && state == STATE && rows == ROWS {
            return;
        }
        if state != STATE || rows != ROWS {
            REFUSED = false
        }
        STATE = state;
        ROWS = rows;
        let idle = matches!(state & 255, 1 | 6);
        for (i, row) in rows.iter().enumerate() {
            let button = GetDlgItem(w, i as i32 + i32::from(ROW));
            gui::set_text(
                button,
                if row & ACTIVE != 0 {
                    "Disconnect"
                } else {
                    "Connect"
                },
            );
            ShowWindow(button, if *row == 0 { 0 } else { 8 });
            EnableWindow(button, i32::from(idle && *row != 0));
        }
        for id in [YES, NO] {
            ShowWindow(
                GetDlgItem(w, id.into()),
                if state & 255 == 4 { 8 } else { 0 },
            );
        }
        EnableWindow(
            GetDlgItem(w, FIND.into()),
            i32::from(idle || state & 255 == 7),
        );
        EnableWindow(GetDlgItem(w, TEST.into()), i32::from(state >> 40 == 1));
        InvalidateRect(w, null(), 0);
    }
}

fn paint(w: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(w, &mut ps);
        if dc.is_null() {
            return;
        }
        crate::paint::fill(dc, gui::rect(0, 0, 474, 340), COLOR_BTNFACE);
        crate::paint::fill(dc, gui::rect(12, 40, 450, 210), 5);
        let font = SelectObject(dc, GetStockObject(gui::DEFAULT_GUI_FONT));
        let mode = SetBkMode(dc, 1);
        let ink = SetTextColor(dc, GetSysColor(18));
        let line = |x, y, width, s: &str| {
            DrawTextW(
                dc,
                wide(s).as_ptr(),
                -1,
                &mut gui::rect(x, y, width, 22),
                DT_SINGLELINE | DT_VCENTER,
            );
        };
        let state = STATE & 255;
        let code = (STATE >> 8) & 0xffffffff;
        line(
            12,
            10,
            450,
            "Put the device in pairing mode, then choose Find (Classic Bluetooth).",
        );
        SetTextColor(dc, GetSysColor(8));
        let rows = ROWS;
        if rows == [0; 6] {
            line(
                31,
                130,
                414,
                match state {
                    0 => "No supported USB Bluetooth adapter detected.",
                    2 => "Looking for nearby keyboards, mice and audio devices...",
                    _ => "No devices listed. Choose Find to search again.",
                },
            );
        }
        for (i, id) in rows.into_iter().enumerate() {
            if id == 0 {
                continue;
            }
            let y = 46 + i as i32 * 35;
            let name = match id >> 48 & 255 {
                1 => "Keyboard",
                2 => "Mouse",
                _ => "Audio",
            };
            let b = id.to_le_bytes();
            line(24, y, 82, name);
            line(
                110,
                y,
                150,
                &format!(
                    "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                    b[5], b[4], b[3], b[2], b[1], b[0]
                ),
            );
            if id & ACTIVE != 0 {
                line(268, y, 88, "Connected")
            }
        }
        SetTextColor(dc, GetSysColor(18));
        let status = if REFUSED {
            "Action unavailable. Check other connections or active playback."
        } else {
            match state {
                0 => "Connect a USB Bluetooth adapter to get started.",
                1 => "You can close this window. Pair again after sleep or restart.",
                2 => "Searching...",
                3 => "Connecting securely...",
                4 => &format!("Pair with selected device? Code {code:06}"),
                5 => &format!("Type {code:06} on the Bluetooth keyboard and press Enter."),
                7 => "Radio stopped. Choose Find to retry.",
                8 => "Disconnecting...",
                _ => "Connection failed. Check pairing mode and try again.",
            }
        };
        line(12, 264, if state == 4 { 296 } else { 450 }, status);
        SetTextColor(dc, ink);
        SetBkMode(dc, mode);
        SelectObject(dc, font);
        EndPaint(w, &ps);
    }
}

unsafe extern "system" fn procedure(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_CREATE => {
                for (id, text, x, y, width) in [
                    (FIND, "Find", 12, 302, 86),
                    (TEST, "Test sound", 107, 302, 100),
                    (YES, "Yes", 312, 263, 70),
                    (NO, "No", 392, 263, 70),
                    (CLOSE, "Close", 376, 302, 86),
                ]
                .into_iter()
                .chain((0..6).map(|i| (ROW + i, "Connect", 357, 45 + i32::from(i) * 35, 96)))
                {
                    if gui::control(
                        w,
                        "Button",
                        text,
                        id,
                        gui::rect(x, y, width, 24),
                        WS_TABSTOP,
                        0,
                    )
                    .is_null()
                    {
                        return -1;
                    }
                }
                REFUSED = false;
                refresh(w, true);
                if SetTimer(w, TIMER, 200, None) == 0 {
                    return -1;
                }
            }
            WM_COMMAND if lp != 0 && lp as Handle == GetDlgItem(w, wp as u16 as i32) => {
                let (op, arg) = match wp as u16 {
                    FIND => (2, 0),
                    TEST => (7, 0),
                    YES | NO if STATE & 255 == 4 => (
                        if wp as u16 == YES { 4 } else { 5 },
                        (STATE >> 8) & 0xffffffff,
                    ),
                    id @ 110..=115 => {
                        let row = ROWS[usize::from(id - ROW)];
                        (if row & ACTIVE != 0 { 6 } else { 3 }, row & !ACTIVE)
                    }
                    CLOSE => {
                        DestroyWindow(w);
                        return 0;
                    }
                    _ => return 0,
                };
                REFUSED = service(op, arg) == 0;
                refresh(w, true);
            }
            WM_TIMER if wp == TIMER => refresh(w, false),
            WM_PAINT => paint(w),
            WM_DESTROY => {
                KillTimer(w, TIMER);
                if STATE & 255 == 4 {
                    service(5, (STATE >> 8) & 0xffffffff);
                }
                WINDOW = null_mut();
                gui::release_caption_icon(w);
            }
            _ => return DefWindowProcW(w, msg, wp, lp),
        }
        0
    }
}
