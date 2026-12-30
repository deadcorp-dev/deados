//! Classic display properties: real wallpaper preview, tested video modes,
//! transactional Apply/Cancel and a timed mode-change confirmation.
use deados_abi::Appearance;
use crate::{
    desktop,
    preferences::{NAMES, Preferences},
};
use alloc::{format, vec, vec::Vec};
use branding::wallpaper::{COLOR_NAMES, PLACEMENTS};
use core::ptr::null;
use win32::{
    comctl32::*,
    display::*,
    runtime::{string, wide},
    *,
};

const TABS: i32 = 100;
const LIST: i32 = 102;
const PLACEMENT: i32 = 105;
const COLOR: i32 = 107;
const MODE: i32 = 123;
const ADVANCED: i32 = 127;
const BRIGHTNESS: i32 = 128;
const DIMMER: i32 = 131;
const BRIGHTER: i32 = 132;
const PROJECT: i32 = 133;
const APPLY: i32 = 130;
const BACKGROUND: [i32; 7] = [101, 102, 103, 104, 105, 106, 107];
const SCREENSAVER: [i32; 1] = [110];
const STYLE: i32 = 112;
const STYLES: [&str; 3] = ["Classic", "Windows 11 Light", "Windows 11 Dark"];
const ALIGNMENT: i32 = 115;
const ALIGNMENTS: [&str; 2] = ["Center", "Left"];
const APPEARANCE: [i32; 5] = [111, STYLE, 113, 114, ALIGNMENT];
const SETTINGS: [i32; 8] = [120, 121, 122, 123, 124, 125, 126, ADVANCED];
const LB_ADDSTRING: u32 = 0x180;
const LB_RESETCONTENT: u32 = 0x184;
const LB_SETCURSEL: u32 = 0x186;
const LB_GETCURSEL: u32 = 0x188;
static mut OPEN: bool = false;
static PROTECT: DialogProc = confirm;
static PROCEDURE: DialogProc = dialog;
struct State {
    draft: Preferences,
    modes: Vec<DevModeW>,
    selected: usize,
    page: usize,
    dirty: bool,
    busy: bool,
    brightness: Option<u8>,
}

fn projection(command: usize) -> usize {
    unsafe { shell32::SHDesktopService(shell32::HOST_PROJECT, command, 0) }
}

pub fn project(w: Handle) {
    use deados_abi::ProjectionStatus::*;
    let status = match projection(0) {
        n if n == Off as usize => projection(2),
        n if [Mirroring, DisplayPort, Hdmi, Dvi, StopFailed]
            .iter()
            .any(|s| n == *s as usize) =>
        {
            projection(1)
        }
        n => n,
    };
    let description = match status {
        n if n == Mirroring as usize => "VGA mirroring is on at 1024 x 768. Press Win+P to stop.",
        n if n == DisplayPort as usize => {
            "DisplayPort mirroring is on at 1024 x 768. Press Win+P to stop."
        }
        n if n == Hdmi as usize => "HDMI mirroring is on at 1024 x 768. Press Win+P to stop.",
        n if n == Dvi as usize => "DVI-compatible video is on at 1024 x 768. Press Win+P to stop.",
        n if n == UnsupportedLink as usize => {
            "This monitor does not support the required DisplayPort link."
        }
        n if n == Off as usize => "External mirroring is off.",
        n if n == NoMonitor as usize => {
            "No external monitor responded. Connect a powered monitor and try again."
        }
        n if n == UnsupportedTiming as usize => {
            "The monitor does not advertise a compatible 1024 x 768 mode at 60 Hz."
        }
        n if n == WrongMode as usize => {
            "Apply 1024 x 768 in Display Properties before turning on mirroring."
        }
        n if n == ReadFailed as usize => {
            "Could not read the monitor information. Check the cable and try again."
        }
        n if n == Busy as usize => "The second display path is in use or unavailable.",
        n if n == LinkFailed as usize => {
            "Could not start the external display. The laptop display is still selected."
        }
        n if n == StopFailed as usize => {
            "Could not confirm external display shutdown. Press Win+P to retry."
        }
        _ => "Mirroring is unavailable with this display adapter or boot mode.",
    };
    unsafe {
        MessageBoxW(w, wide(description).as_ptr(), wide("Project").as_ptr(), 0);
    }
}

pub fn brightness(step: Option<bool>) -> Option<u8> {
    let command = match step {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    match unsafe { shell32::SHDesktopService(shell32::HOST_BRIGHTNESS, command, 0) } {
        n @ 1..=101 => Some((n - 1) as u8),
        _ => None,
    }
}

unsafe fn show_brightness(w: Handle, value: Option<u8>) {
    unsafe {
        for id in [BRIGHTNESS, DIMMER, BRIGHTER] {
            ShowWindow(GetDlgItem(w, id), if value.is_some() { 5 } else { 0 });
        }
        if let Some(percent) = value {
            text(w, BRIGHTNESS, &format!("Brightness: {percent}%"));
            EnableWindow(GetDlgItem(w, DIMMER), i32::from(percent > 5));
            EnableWindow(GetDlgItem(w, BRIGHTER), i32::from(percent < 100));
        }
    }
}

fn current_mode() -> Option<DevModeW> {
    let mut mode = DevModeW::new();
    (unsafe { EnumDisplaySettingsW(null(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0).then_some(mode)
}
fn dimensions(mode: &DevModeW) -> (u32, u32) {
    (mode.pels_width, mode.pels_height)
}
pub fn restore_mode(wanted: (u32, u32)) {
    if wanted.0 == 0 || wanted.1 == 0 {
        return;
    }
    let Some(mut mode) = current_mode() else {
        return;
    };
    if dimensions(&mode) == wanted {
        return;
    }
    mode.pels_width = wanted.0;
    mode.pels_height = wanted.1;
    unsafe {
        if ChangeDisplaySettingsW(&mode, CDS_TEST) == 0 {
            ChangeDisplaySettingsW(&mode, 0);
        }
    }
}
fn modes() -> Vec<DevModeW> {
    let mut modes = Vec::new();
    for i in 0..64 {
        let mut mode = DevModeW::new();
        if unsafe { EnumDisplaySettingsW(null(), i, &mut mode) } == 0 {
            break;
        }
        modes.push(mode);
    }
    modes
}
unsafe fn text(w: Handle, id: i32, value: &str) {
    unsafe {
        SetWindowTextW(GetDlgItem(w, id), wide(value).as_ptr());
    }
}
unsafe fn add(w: Handle, id: i32, message: u32, value: &str) -> bool {
    unsafe { SendMessageW(GetDlgItem(w, id), message, 0, wide(value).as_ptr() as isize) >= 0 }
}
unsafe fn list(w: Handle, p: &Preferences) -> bool {
    unsafe {
        let window = GetDlgItem(w, LIST);
        SendMessageW(window, LB_RESETCONTENT, 0, 0);
        for name in NAMES {
            if !add(w, LIST, LB_ADDSTRING, name) {
                return false;
            }
        }
        if let Some(c) = &p.custom {
            let name = string(&c.path);
            let label = name.rsplit(['\\', '/']).next().unwrap_or(&name);
            if !add(w, LIST, LB_ADDSTRING, label) {
                return false;
            }
        }
        SendMessageW(window, LB_SETCURSEL, p.background, 0) >= 0
    }
}
unsafe fn show_page(w: Handle, page: usize) {
    unsafe {
        for (i, ids) in [
            BACKGROUND.as_slice(),
            SCREENSAVER.as_slice(),
            APPEARANCE.as_slice(),
            SETTINGS.as_slice(),
        ]
        .into_iter()
        .enumerate()
        {
            for &id in ids {
                ShowWindow(GetDlgItem(w, id), if i == page { 5 } else { 0 });
            }
        }
        let available =
            page == 3 && projection(0) != deados_abi::ProjectionStatus::Unavailable as usize;
        ShowWindow(GetDlgItem(w, PROJECT), if available { 5 } else { 0 });
        InvalidateRect(w, null(), 1);
    }
}
// Classic always uses the left edge. Keep the user's Windows 11
// preference intact while Classic is selected or previewed.
unsafe fn show_alignment(w: Handle, draft: &Preferences) {
    unsafe {
        let control = GetDlgItem(w, ALIGNMENT);
        SendMessageW(control, CB_SETCURSEL, usize::from(!draft.centered()), 0);
        EnableWindow(control, i32::from(draft.appearance.modern()));
    }
}

unsafe fn update(w: Handle, s: &State) {
    unsafe {
        if let Some(mode) = s.modes.get(s.selected) {
            text(
                w,
                124,
                &format!("{} by {} pixels", mode.pels_width, mode.pels_height),
            );
        }
        text(
            w,
            113,
            match s.draft.appearance {
                Appearance::Classic => "Labeled taskbar buttons and square windows with gradient title bars.",
                Appearance::Light => "Light taskbar, rounded windows and light panels.",
                Appearance::Dark => "Dark taskbar, rounded windows and dark panels.",
            },
        );
        EnableWindow(GetDlgItem(w, APPLY), i32::from(s.dirty));
        InvalidateRect(w, null(), 1);
    }
}
fn fill(dc: Handle, rect: Rect, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(branding::dib_pixel(color));
        if !brush.is_null() {
            FillRect(dc, &rect, brush);
            DeleteObject(brush);
        }
    }
}
fn frame(dc: Handle, rect: Rect) {
    unsafe {
        FillRect(
            dc,
            &Rect {
                bottom: rect.top + 1,
                ..rect
            },
            GetSysColorBrush(20),
        );
        FillRect(
            dc,
            &Rect {
                right: rect.left + 1,
                ..rect
            },
            GetSysColorBrush(20),
        );
        FillRect(
            dc,
            &Rect {
                top: rect.bottom - 1,
                ..rect
            },
            GetSysColorBrush(16),
        );
        FillRect(
            dc,
            &Rect {
                left: rect.right - 1,
                ..rect
            },
            GetSysColorBrush(16),
        );
    }
}
unsafe fn paint(w: Handle, s: &State) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(w, &mut ps);
        if dc.is_null() {
            return;
        }
        let mut r = Rect::default();
        GetClientRect(w, &mut r);
        frame(
            dc,
            Rect {
                left: 9,
                top: 29,
                right: r.right - 9,
                bottom: r.bottom - 37,
            },
        );
        if s.page == 2 {
            crate::paint::modern::preview(dc, r.right, &s.draft);
        }
        if matches!(s.page, 0 | 3) {
            // A monitor preview shows the *same sample and placement* as the
            // desktop, scaled down from the proposed physical resolution.
            let x = (r.right - 138) / 2;
            let y = 44;
            let case = Rect {
                left: x,
                top: y,
                right: x + 138,
                bottom: y + 103,
            };
            fill(dc, case, 0xdadad5);
            frame(dc, case);
            fill(
                dc,
                Rect {
                    left: x + 6,
                    top: y + 6,
                    right: x + 132,
                    bottom: y + 92,
                },
                0x202020,
            );
            let (mw, mh) = s
                .modes
                .get(s.selected)
                .map(dimensions)
                .unwrap_or((1024, 768));
            let (sw, sh) = (124usize, 84usize);
            let mut pixels = vec![0u32; sw * sh];
            let sampler = s.draft.sampler(mw, mh);
            for py in 0..sh {
                for px in 0..sw {
                    pixels[py * sw + px] =
                        sampler.pixel(px as u32 * mw / sw as u32, py as u32 * mh / sh as u32);
                }
            }
            let info = BitmapInfoHeader::top_down_32(sw as i32, sh as i32);
            SetDIBitsToDevice(
                dc,
                x + 7,
                y + 7,
                sw as u32,
                sh as u32,
                0,
                0,
                0,
                sh as u32,
                pixels.as_ptr().cast(),
                (&raw const info).cast(),
                0,
            );
            fill(
                dc,
                Rect {
                    left: x + 127,
                    top: y + 96,
                    right: x + 131,
                    bottom: y + 100,
                },
                0x47b7c6,
            );
            fill(
                dc,
                Rect {
                    left: x + 57,
                    top: y + 103,
                    right: x + 81,
                    bottom: y + 119,
                },
                0x959595,
            );
            frame(
                dc,
                Rect {
                    left: x + 57,
                    top: y + 103,
                    right: x + 81,
                    bottom: y + 119,
                },
            );
            fill(
                dc,
                Rect {
                    left: x + 33,
                    top: y + 119,
                    right: x + 105,
                    bottom: y + 122,
                },
                0x8a8a8a,
            );
        }
        EndPaint(w, &ps);
    }
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadosQueryDisplayDiagnostics(out: *mut deados_abi::DisplayDiagnostics, bytes: u32) -> u32;
}

fn advanced(w: Handle) {
    use core::{fmt::Write, mem::MaybeUninit};
    use deados_abi::DisplayDiagnostics;

    let mut buffer = MaybeUninit::<DisplayDiagnostics>::uninit();
    let result = unsafe {
        DeadosQueryDisplayDiagnostics(buffer.as_mut_ptr(), size_of::<DisplayDiagnostics>() as u32)
    };
    if result != 0 {
        message(w, "Unable to read display information.");
        return;
    }
    // The provider returns success only after writing the complete snapshot.
    let info = unsafe { buffer.assume_init() };
    let [fw, fh, fp] = info.firmware;
    let [ow, oh, op] = info.output;
    let [dw, dh] = info.desktop;
    let [vw, vh] = info.viewport;
    let mut text = format!("Firmware    {fw} x {fh}    ({fp} bytes per row)\n");
    if ow == 0 {
        text.push_str("Display output unavailable.\n");
    } else {
        let _ = writeln!(text, "Output    {ow} x {oh}    ({op} bytes per row)");
        let _ = writeln!(text, "Desktop    {dw} x {dh}");
        if (dw, dh) == (ow, oh) {
            text.push_str("One desktop pixel per output pixel\n");
        } else {
            let _ = writeln!(text, "Scaled to {vw} x {vh} inside the output");
        }
    }
    if info.last_change_failed != 0 {
        text.push_str("The last mode change failed.\n");
    }
    if info.required_pages != 0 {
        text.push_str("\nIntel graphics at startup\n");
        if info.pipe != 0 {
            let pipe = if info.pipe == 1 { 'A' } else { 'B' };
            let [pw, ph] = info.panel;
            let _ = writeln!(text, "LVDS pipe {pipe}    {pw} x {ph}");
        }
        let _ = writeln!(
            text,
            "Linear graphics pages    {} of {}",
            info.linear_pages, info.required_pages
        );
    }
    let status = info.probe.split(|&v| v == 0).next().unwrap_or_default();
    if let Ok(reason) = core::str::from_utf8(status)
        && !reason.is_empty()
    {
        text.push('\n');
        text.push_str(reason);
    }
    unsafe {
        MessageBoxW(
            w,
            wide(&text).as_ptr(),
            wide("Display Information").as_ptr(),
            0,
        );
    }
}

fn message(w: Handle, description: &str) {
    unsafe {
        MessageBoxW(
            w,
            wide(description).as_ptr(),
            wide("Display Properties").as_ptr(),
            MB_ICONWARNING,
        );
    }
}
unsafe extern "system" fn confirm(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(w, 16, lp);
                text(w, 102, "Reverting in 15 seconds unless you confirm.");
                if SetTimer(w, 1, 1000, None) == 0 {
                    EndDialog(w, 0);
                }
                1
            }
            WM_TIMER if wp == 1 => {
                let deadline = *(GetWindowLongPtrW(w, 16) as *const u64);
                let left = deadline.saturating_sub(GetTickCount64());
                if left == 0 {
                    EndDialog(w, 0);
                } else {
                    text(
                        w,
                        102,
                        &format!(
                            "Reverting in {} seconds unless you confirm.",
                            left.div_ceil(1000)
                        ),
                    );
                }
                1
            }
            WM_COMMAND if matches!(wp as u16, IDOK | IDCANCEL) => {
                EndDialog(w, isize::from(wp as u16 == IDOK));
                1
            }
            WM_CLOSE => {
                EndDialog(w, 0);
                1
            }
            WM_DESTROY => {
                KillTimer(w, 1);
                0
            }
            _ => 0,
        }
    }
}
fn apply(w: Handle, raw: *mut State) -> bool {
    unsafe {
        if (*raw).busy {
            return false;
        }
        if !(*raw).dirty {
            return true;
        }
        (*raw).busy = true;
        let Some(old) = current_mode() else {
            (*raw).busy = false;
            message(w, "Cannot query the current display mode.");
            return false;
        };
        let desired = (&(*raw).modes).get((*raw).selected).copied().unwrap_or(old);
        if dimensions(&desired) != dimensions(&old) {
            if ChangeDisplaySettingsW(&desired, CDS_TEST) != 0
                || ChangeDisplaySettingsW(&desired, 0) != 0
            {
                (*raw).busy = false;
                message(w, "The display driver could not set the requested mode.");
                return false;
            }
            let deadline = GetTickCount64().saturating_add(15000);
            let answer = DialogBoxParamW(
                GetModuleHandleW(null()),
                201usize as *const u16,
                w,
                Some(core::ptr::read_volatile(&PROTECT)),
                (&raw const deadline) as isize,
            );
            if answer != 1 {
                if ChangeDisplaySettingsW(&old, 0) != 0 {
                    message(w, "Unable to restore the previous mode.");
                }
                if let Some(actual) = current_mode() {
                    if let Some(index) = (&(*raw).modes)
                        .iter()
                        .position(|mode| dimensions(mode) == dimensions(&actual))
                    {
                        (*raw).selected = index;
                        SendMessageW(GetDlgItem(w, MODE), CB_SETCURSEL, index, 0);
                    }
                }
                (*raw).busy = false;
                update(w, &*raw);
                return false;
            }
        }
        let actual = current_mode().unwrap_or(desired);
        (*raw).draft.mode = dimensions(&actual);
        let applied = (*raw).draft.clone();
        if applied.appearance != desktop::appearance() && !crate::apply_appearance(applied.appearance) {
            (*raw).busy = false;
            message(
                w,
                "Unable to resize the taskbar and windows. Close a window and try again.",
            );
            return false;
        }
        desktop::install(applied.clone());
        if applied.appearance.modern() {
            // Alignment and the wallpaper tint can change independently of style.
            let bar = FindWindowW(crate::CLASS.as_ptr(), null());
            if !bar.is_null() {
                InvalidateRect(bar, null(), 0);
            }
        }
        (*raw).dirty = false;
        (*raw).busy = false;
        update(w, &*raw);
        if applied.save().is_err() {
            message(
                w,
                "Settings were applied for this session, but could not be saved.",
            );
        }
        true
    }
}
unsafe extern "system" fn dialog(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(w, 16, lp);
            gui::program_icon(w, &program::DISPLAY);
            let raw = lp as *mut State;
            let tabs = GetDlgItem(w, TABS);
            for (i, title) in ["Background", "Screensaver", "Appearance", "Settings"]
                .into_iter()
                .enumerate()
            {
                let mut label = wide(title);
                let item = TabItem {
                    mask: TCIF_TEXT,
                    state: 0,
                    state_mask: 0,
                    text: label.as_mut_ptr(),
                    text_max: 0,
                    image: -1,
                    parameter: 0,
                };
                if SendMessageW(tabs, TCM_INSERTITEMW, i, (&raw const item) as isize) < 0 {
                    EndDialog(w, -1);
                    return 1;
                }
            }
            let s = &*raw;
            if !list(w, &s.draft) {
                EndDialog(w, -1);
                return 1;
            }
            for value in STYLES {
                if !add(w, STYLE, CB_ADDSTRING, value) {
                    EndDialog(w, -1);
                    return 1;
                }
            }
            for value in ALIGNMENTS {
                if !add(w, ALIGNMENT, CB_ADDSTRING, value) {
                    EndDialog(w, -1);
                    return 1;
                }
            }
            show_alignment(w, &s.draft);
            for value in PLACEMENTS {
                if !add(w, PLACEMENT, CB_ADDSTRING, value) {
                    EndDialog(w, -1);
                    return 1;
                }
            }
            for value in COLOR_NAMES {
                if !add(w, COLOR, CB_ADDSTRING, value) {
                    EndDialog(w, -1);
                    return 1;
                }
            }
            for mode in &s.modes {
                if !add(
                    w,
                    MODE,
                    CB_ADDSTRING,
                    &format!("{} x {}", mode.pels_width, mode.pels_height),
                ) {
                    EndDialog(w, -1);
                    return 1;
                }
            }
            for (id, index) in [
                (STYLE, s.draft.appearance as usize),
                (PLACEMENT, s.draft.placement),
                (COLOR, s.draft.color),
                (MODE, s.selected),
            ] {
                SendMessageW(GetDlgItem(w, id), CB_SETCURSEL, index, 0);
            }
            let mut device: DisplayDeviceW = core::mem::zeroed();
            device.size = size_of::<DisplayDeviceW>() as u32;
            if EnumDisplayDevicesW(null(), 0, &mut device, 0) != 0 {
                SetWindowTextW(GetDlgItem(w, 121), device.description.as_ptr());
            } else {
                text(w, 121, "Primary display");
            }
            EnableWindow(GetDlgItem(w, MODE), i32::from(s.modes.len() > 1));
            EnableWindow(GetDlgItem(w, ADVANCED), 1);
            show_brightness(w, None);
            show_page(w, 0);
            update(w, s);
            return 1;
        }
        let raw = GetWindowLongPtrW(w, 16) as *mut State;
        if raw.is_null() {
            return 0;
        }
        match msg {
            WM_PAINT => {
                paint(w, &*raw);
                1
            }
            0x4e if lp != 0 && wp == TABS as usize && !(*raw).busy => {
                let note = &*(lp as *const NotifyHeader);
                if note.code == TCN_SELCHANGE {
                    let page = SendMessageW(GetDlgItem(w, TABS), TCM_GETCURSEL, 0, 0);
                    if (0..4).contains(&page) {
                        (*raw).page = page as usize;
                        show_page(w, page as usize);
                        (*raw).brightness = if page == 3 { brightness(None) } else { None };
                        show_brightness(w, (*raw).brightness);
                        if (*raw).brightness.is_some() {
                            SetTimer(w, 1, 350, None);
                        } else {
                            KillTimer(w, 1);
                        }
                    }
                }
                0
            }
            WM_TIMER if wp == 1 && (*raw).page == 3 => {
                let value = brightness(None);
                if (*raw).brightness != value {
                    (*raw).brightness = value;
                    show_brightness(w, value);
                }
                1
            }
            WM_COMMAND if !(*raw).busy => {
                let id = wp as u16 as i32;
                let code = (wp >> 16) as u16;
                match id {
                    PROJECT if code == 0 && (*raw).page == 3 => {
                        (*raw).busy = true;
                        project(w);
                        (*raw).busy = false;
                        return 1;
                    }
                    DIMMER | BRIGHTER if code == 0 && (*raw).page == 3 => {
                        // Like the hardware keys, these take effect immediately.
                        // They are independent of pending resolution changes.
                        if let Some(level) = brightness(Some(id == BRIGHTER)) {
                            (*raw).brightness = Some(level);
                            show_brightness(w, Some(level));
                        } else {
                            message(w, "The panel did not confirm the brightness change.");
                        }
                        return 1;
                    }
                    ADVANCED if code == 0 && (*raw).page == 3 => {
                        (*raw).busy = true;
                        advanced(w);
                        (*raw).busy = false;
                        return 1;
                    }
                    1 => {
                        if apply(w, raw) {
                            EndDialog(w, 1);
                        }
                        return 1;
                    }
                    2 => {
                        EndDialog(w, 0);
                        return 1;
                    }
                    APPLY => {
                        apply(w, raw);
                        return 1;
                    }
                    103 => {
                        (*raw).busy = true;
                        let initial = (*raw)
                            .draft
                            .custom
                            .as_ref()
                            .map_or_else(Vec::new, |c| c.path.clone());
                        let result = win32::comdlg32::pick(
                            w,
                            "Choose Desktop Wallpaper",
                            "Bitmap files\0*.bmp\0All files\0*.*\0",
                            &initial,
                            false,
                            "bmp",
                        );
                        (*raw).busy = false;
                        if let Some(path) = result {
                            match Preferences::custom(path) {
                                Ok(custom) => {
                                    (*raw).draft.custom = Some(custom);
                                    (*raw).draft.background = 4;
                                    list(w, &(*raw).draft);
                                }
                                Err(_) => {
                                    message(
                                        w,
                                        "Choose an uncompressed 24- or 32-bit Windows bitmap (up to 2.5 MB).",
                                    );
                                    return 1;
                                }
                            }
                        } else {
                            return 1;
                        }
                    }
                    LIST if code == 1 => {
                        let index = SendMessageW(GetDlgItem(w, LIST), LB_GETCURSEL, 0, 0);
                        if index < 0 || index > 4 || index == 4 && (*raw).draft.custom.is_none() {
                            return 1;
                        }
                        (*raw).draft.background = index as usize;
                    }
                    PLACEMENT | COLOR | STYLE | ALIGNMENT | MODE
                        if matches!(code, CBN_SELCHANGE | CBN_CLOSEUP) =>
                    {
                        let index = SendMessageW(GetDlgItem(w, id), CB_GETCURSEL, 0, 0);
                        if index < 0 {
                            return 1;
                        }
                        let index = index as usize;
                        match id {
                            STYLE if index < STYLES.len() => {
                                let Some(appearance) = Appearance::from_id(index as u64) else {
                                    return 1;
                                };
                                if (*raw).draft.appearance == appearance {
                                    return 1;
                                }
                                (*raw).draft.appearance = appearance;
                                show_alignment(w, &(*raw).draft);
                            }
                            ALIGNMENT if index < ALIGNMENTS.len() && (*raw).draft.appearance.modern() => {
                                if (*raw).draft.align_left == (index == 1) {
                                    return 1;
                                }
                                (*raw).draft.align_left = index == 1;
                            }
                            PLACEMENT if index < PLACEMENTS.len() => {
                                (*raw).draft.placement = index;
                            }
                            COLOR if index < COLOR_NAMES.len() => {
                                (*raw).draft.color = index;
                            }
                            MODE if index < (*raw).modes.len() => {
                                (*raw).selected = index;
                            }
                            _ => return 1,
                        }
                    }
                    _ => return 0,
                }
                (*raw).dirty = true;
                update(w, &*raw);
                1
            }
            WM_DESTROY => {
                KillTimer(w, 1);
                gui::release_caption_icon(w);
                0
            }
            WM_CLOSE if !(*raw).busy => {
                EndDialog(w, 0);
                1
            }
            _ => 0,
        }
    }
}
pub fn ask(owner: Handle) {
    unsafe {
        if OPEN {
            return;
        }
        OPEN = true;
        let modes = modes();
        let current = current_mode().map(|m| dimensions(&m));
        let selected = modes
            .iter()
            .position(|m| Some(dimensions(m)) == current)
            .unwrap_or(0);
        let mut state = State {
            draft: desktop::current(),
            modes,
            selected,
            page: 0,
            dirty: false,
            busy: false,
            brightness: None,
        };
        if state.modes.is_empty()
            || InitCommonControlsEx(&InitCommonControls {
                size: 8,
                classes: ICC_TAB_CLASSES,
            }) == 0
            || DialogBoxParamW(
                GetModuleHandleW(null()),
                200usize as *const u16,
                owner,
                Some(core::ptr::read_volatile(&PROCEDURE)),
                (&raw mut state) as isize,
            ) < 0
        {
            message(owner, "Unable to open Display Properties.");
        }
        OPEN = false;
    }
}
