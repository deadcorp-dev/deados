//! Camera accessory. The registered shell alone can start this preview.
//! No capture at boot or on window creation. Saving freezes the chosen frame.
use alloc::{vec, vec::Vec};
use core::ptr::{null, null_mut};
use win32::{gui, runtime::wide, *};

pub(crate) static ICON: branding::program::Art = branding::program::Art {
    rows: [
        "................",
        "................",
        ".....dddddd.....",
        "..dddwwwwwwddd..",
        ".dwwwwwwwwwwwwd.",
        ".dwrrwddddwwwwd.",
        ".dbbbdwwwwdbbbd.",
        ".ddbdwdbbdwdbdd.",
        ".ddbdwbwwbwdbdd.",
        ".ddbdwbbbdwdbdd.",
        ".ddbbdwwwwdbbdd.",
        ".dbbbbddddbbbbd.",
        "..dddddddddddd..",
        "................",
        "................",
        "................",
    ],
    palette: &[
        (b'd', 0x233141),
        (b'w', 0xe8f1f7),
        (b'b', 0x5184ab),
        (b'r', 0xe24135),
    ],
};

const CLASS: [u16; 14] = text::wide("DeadOS_Camera\0");
const PIXELS: usize = 320 * 240;
const TOGGLE: u16 = 101;
const SAVE: u16 = 102;
const CLOSE: u16 = 103;
const TIMER: usize = 1;

// Explorer's UI thread owns the single window. Do not retain a reference
// to the frame across a call that can pump messages.
static mut WINDOW: Handle = null_mut();
static mut LIVE: bool = false;
static mut PHOTO: bool = false;
static mut STATUS: &'static str = "";
static mut RAW: [u8; PIXELS * 2] = [0; PIXELS * 2];
static mut RGB: [u32; PIXELS] = [0; PIXELS];

fn camera(action: usize) -> usize {
    let dst = if action == 2 {
        (&raw mut RAW) as isize
    } else {
        0
    };
    unsafe { shell32::SHDesktopService(shell32::HOST_CAMERA, action, dst) }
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
        let mut r = gui::rect(0, 0, 344, 316);
        if AdjustWindowRectEx(&mut r, style, 0, 0) == 0 {
            return;
        }
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let window = CreateWindowExW(
            0,
            CLASS.as_ptr(),
            wide("Camera").as_ptr(),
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
                "Camera",
                "Cannot open the camera window.",
                MB_ICONERROR,
            );
            return;
        }
        WINDOW = window;
        gui::program_icon(window, &ICON);
        ShowWindow(window, 5);
        SetForegroundWindow(window);
        SetFocus(GetDlgItem(window, TOGGLE.into()));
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
            for id in [TOGGLE, SAVE, CLOSE] {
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

fn update(w: Handle, status: &'static str) {
    unsafe {
        STATUS = status;
        gui::set_text(
            GetDlgItem(w, TOGGLE.into()),
            if LIVE { "Stop" } else { "Start" },
        );
        EnableWindow(GetDlgItem(w, SAVE.into()), i32::from(PHOTO));
        InvalidateRect(w, null(), 0);
    }
}

fn stop(w: Handle) {
    unsafe {
        if LIVE {
            LIVE = false;
            KillTimer(w, TIMER);
            let stopped = camera(3) == 1;
            update(w, if stopped { "Stopped" } else { "Preview ended" });
        }
    }
}

fn toggle(w: Handle) {
    unsafe {
        if LIVE {
            stop(w);
            return;
        }
        if GetForegroundWindow() != w || IsIconic(w) != 0 {
            return;
        }
        if camera(0) != 1 {
            update(w, "Camera unavailable");
            return;
        }
        if camera(1) != 1 {
            update(w, "Unable to start camera");
            return;
        }
        PHOTO = false;
        LIVE = true;
        if SetTimer(w, TIMER, 33, None) == 0 {
            stop(w);
            update(w, "Unable to start preview");
            return;
        }
        update(w, "Starting camera...");
    }
}

fn poll(w: Handle) {
    unsafe {
        if !LIVE {
            return;
        }
        match camera(2) {
            1 => {}
            2 => {
                // Limited-range BT.601. The two luma samples share chroma.
                for (pair, out) in (&*(&raw const RAW))
                    .chunks_exact(4)
                    .zip((&mut *(&raw mut RGB)).chunks_exact_mut(2))
                {
                    let u = i32::from(pair[1]) - 128;
                    let v = i32::from(pair[3]) - 128;
                    let clip = |x: i32| ((x + 128) >> 8).clamp(0, 255) as u32;
                    for i in 0..2 {
                        let y = (i32::from(pair[i * 2]) - 16) * 298;
                        out[i] = clip(y + 409 * v) << 16
                            | clip(y - 100 * u - 208 * v) << 8
                            | clip(y + 516 * u);
                    }
                }
                if !PHOTO {
                    PHOTO = true;
                    update(w, "Live");
                } else {
                    InvalidateRect(w, &gui::rect(12, 30, 320, 240), 0);
                }
            }
            _ => stop(w),
        }
    }
}

fn bitmap() -> Vec<u8> {
    let size = 54 + PIXELS * 3;
    let mut bmp = vec![0u8; 54];
    bmp.reserve(PIXELS * 3);
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(size as u32).to_le_bytes());
    bmp[10] = 54;
    bmp[14] = 40;
    bmp[18..22].copy_from_slice(&320u32.to_le_bytes());
    bmp[22..26].copy_from_slice(&240u32.to_le_bytes());
    bmp[26] = 1;
    bmp[28] = 24;
    // Bottom-up 24-bit BI_RGB. A 960-byte row needs no padding.
    for row in unsafe { &*(&raw const RGB) }.chunks_exact(320).rev() {
        for pixel in row {
            bmp.extend_from_slice(&pixel.to_le_bytes()[..3]);
        }
    }
    bmp
}

fn save(w: Handle) {
    if !unsafe { PHOTO } {
        return;
    }
    stop(w);
    let image = bitmap();
    let mut name = crate::computer::documents(false).unwrap_or_else(|_| "C:".into());
    name.push_str(r"\Photo.bmp");
    let name: Vec<_> = name.encode_utf16().collect();
    let Some(path) = comdlg32::pick(
        w,
        "Save photo",
        "Bitmap image (*.bmp)\0*.bmp\0\0",
        &name,
        true,
        "bmp",
    ) else {
        return;
    };
    if files::replace(&path, &image).is_err() {
        gui::alert(
            w,
            "Camera",
            "Could not save this photo. Choose a writable folder.",
            MB_ICONERROR,
        );
    } else if unsafe { WINDOW == w } {
        update(w, "Photo saved");
    }
}

unsafe fn paint(w: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(w, &mut ps);
        if dc.is_null() {
            return;
        }
        crate::paint::fill(dc, gui::rect(0, 0, 344, 28), COLOR_BTNFACE);
        let font = SelectObject(dc, GetStockObject(gui::DEFAULT_GUI_FONT));
        let mode = SetBkMode(dc, 1);
        let ink = SetTextColor(dc, GetSysColor(18));
        DrawTextW(
            dc,
            wide("HP HD Webcam").as_ptr(),
            -1,
            &mut gui::rect(11, 5, 148, 20),
            DT_SINGLELINE | DT_VCENTER,
        );
        if LIVE {
            SetTextColor(dc, 0x0000b0);
        }
        DrawTextW(
            dc,
            wide(STATUS).as_ptr(),
            -1,
            &mut gui::rect(144, 5, 189, 20),
            DT_SINGLELINE | DT_VCENTER | 2,
        );
        let r = crate::paint::edge(dc, gui::rect(10, 28, 324, 244), 16, 20);
        let inner = crate::paint::edge(dc, r, 21, 22);
        if PHOTO {
            let info = BitmapInfoHeader::top_down_32(320, 240);
            SetDIBitsToDevice(
                dc,
                12,
                30,
                320,
                240,
                0,
                0,
                0,
                240,
                (&raw const RGB).cast(),
                (&raw const info).cast(),
                DIB_RGB_COLORS,
            );
        } else {
            FillRect(dc, &inner, GetStockObject(4));
            SetTextColor(dc, 0xffffff);
            let hint = if LIVE {
                "Waiting for video..."
            } else {
                "Press Start to preview"
            };
            DrawTextW(
                dc,
                wide(hint).as_ptr(),
                -1,
                &mut gui::rect(12, 30, 320, 240),
                DT_SINGLELINE | DT_VCENTER | 1,
            );
        }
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
                for (id, text, x, width) in [
                    (TOGGLE, "Start", 10, 84),
                    (SAVE, "Save photo...", 101, 108),
                    (CLOSE, "Close", 254, 80),
                ] {
                    if gui::control(
                        w,
                        "Button",
                        text,
                        id,
                        gui::rect(x, 282, width, 24),
                        WS_TABSTOP,
                        0,
                    )
                    .is_null()
                    {
                        return -1;
                    }
                }
                update(
                    w,
                    if camera(0) == 1 {
                        "Ready"
                    } else {
                        "Camera unavailable"
                    },
                );
            }
            WM_COMMAND if lp != 0 && lp as Handle == GetDlgItem(w, wp as u16 as i32) => {
                match wp as u16 {
                    TOGGLE => toggle(w),
                    SAVE => save(w),
                    CLOSE => {
                        DestroyWindow(w);
                    }
                    _ => {}
                }
            }
            WM_TIMER if wp == TIMER => poll(w),
            WM_SIZE if wp == 1 => stop(w),
            WM_PAINT => paint(w),
            WM_DESTROY => {
                stop(w);
                WINDOW = null_mut();
                PHOTO = false;
                (&mut *(&raw mut RAW)).fill(0);
                (&mut *(&raw mut RGB)).fill(0);
                gui::release_caption_icon(w);
            }
            _ => return DefWindowProcW(w, msg, wp, lp),
        }
        0
    }
}
