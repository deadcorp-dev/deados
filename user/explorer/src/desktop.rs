//! Shell-owned, nonactivating desktop surface and real interactive icons.
//! The background and original icons share a single wallpaper sampler.
use crate::preferences::Preferences;
use alloc::vec;
use branding::desktop::{self, Icon};
use core::ptr::{null, null_mut};
use win32::{runtime::wide, *};

const WIDTH: i32 = 96;
const ROW: i32 = 76;
const ITEMS: [(Icon, &str); 6] = [
    (Icon::Computer, "My Computer"),
    (Icon::Documents, "My Documents"),
    (Icon::Network, "My Network Places"),
    (Icon::RecycleBin, "Recycle Bin"),
    (Icon::CommandPrompt, "Command Prompt"),
    (Icon::Install, "Install DeadOS"),
];
static mut COUNT: usize = ITEMS.len() - 1;

pub unsafe fn show_installer() {
    unsafe {
        if shell32::SHDesktopService(shell32::HOST_INSTALL, 0, 0) == 1 {
            COUNT = ITEMS.len();
            InvalidateRect(WINDOW, null(), 0);
        }
    }
}

static mut SELECTED: Option<usize> = None;
static mut WINDOW: Handle = null_mut();
static mut CURRENT: Option<Preferences> = None;

pub fn window() -> Handle {
    unsafe { WINDOW }
}

pub fn appearance() -> deados_abi::Appearance {
    unsafe { (&*(&raw const CURRENT)).as_ref().map_or_else(Default::default, |p| p.appearance) }
}

pub fn modern() -> bool {
    appearance().modern()
}

pub fn centered() -> bool {
    unsafe { (&*(&raw const CURRENT)).as_ref().is_some_and(Preferences::centered) }
}

pub fn current() -> Preferences {
    unsafe {
        (&*(&raw const CURRENT))
            .as_ref()
            .cloned()
            .unwrap_or_default()
    }
}
pub fn install(preferences: Preferences) {
    unsafe {
        CURRENT = Some(preferences);
        if !WINDOW.is_null() {
            InvalidateRect(WINDOW, null(), 0);
        }
    }
}

pub(super) fn blit(dc: Handle, x: i32, y: i32, width: u32, height: u32, pixels: &[u32]) {
    if width as u64 * height as u64 > pixels.len() as u64 {
        return;
    }
    let info = BitmapInfoHeader::top_down_32(width as i32, height as i32);
    unsafe {
        SetDIBitsToDevice(
            dc,
            x,
            y,
            width,
            height,
            0,
            0,
            0,
            height,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            DIB_RGB_COLORS,
        );
    }
}

fn item_at(x: i32, y: i32) -> Option<usize> {
    if !(0..WIDTH).contains(&x) || y < 0 {
        return None;
    }
    let item = (y / ROW) as usize;
    (item < unsafe { COUNT } && (6..62).contains(&(y % ROW)) && (7..WIDTH - 7).contains(&x))
        .then_some(item)
}

fn desktop_ink(prefs: &Preferences) -> u32 {
    let rgb = branding::wallpaper::COLORS[prefs.color];
    let light = (rgb >> 16 & 255) + (rgb >> 8 & 255) + (rgb & 255) > 3 * 128;
    if prefs.background == 0 && light { 0 } else { 0xffffff }
}

// Classic caption and menu fonts, aligned to the work area. See
// licenses/reactos/NOTICE.md for the desktop version layout reference.
unsafe fn paint_version(dc: Handle, client: &Rect, prefs: &Preferences) {
    const INSET: i32 = 5;
    let mut product = win32::text::Text::<{ "DeadOS ".len() + branding::RELEASE.len() }>::new();
    product.push("DeadOS ").push(branding::RELEASE);
    let mut build = win32::text::Text::<128>::new();
    build
        .push("Build ")
        .push(option_env!("DEADOS_RELEASE_ID").unwrap_or("unversioned-development-build"));
    let old_color = unsafe { SetTextColor(dc, desktop_ink(prefs)) };
    let mut bottom = client.bottom - deados_abi::taskbar_height(prefs.appearance.modern()) - INSET;
    // Lay out from the bottom so neither line relies on a fixed font height.
    for (text, font) in [
        (build.as_units(), unsafe { GetStockObject(17) }),
        (product.as_units(), crate::paint::caption_font()),
    ] {
        let old_font = unsafe { SelectObject(dc, font) };
        let mut size = Size::default();
        let count = text.len() as i32;
        unsafe {
            if GetTextExtentPoint32W(dc, text.as_ptr(), count, &mut size) != 0 {
                let mut rect = Rect {
                    left: client.left + INSET,
                    top: bottom - size.height,
                    right: client.right - INSET,
                    bottom,
                };
                DrawTextW(
                    dc,
                    text.as_ptr(),
                    count,
                    &mut rect,
                    DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
                );
                bottom = rect.top;
            }
            if !old_font.is_null() {
                SelectObject(dc, old_font);
            }
        }
    }
    unsafe { SetTextColor(dc, old_color) };
}

unsafe fn paint(window: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc.is_null() {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        let p = current();
        let width = client.right.max(1) as u32;
        let height = client.bottom.max(1) as u32;
        let sampler = p.sampler(width, height);
        if p.background == 0 {
            let brush = CreateSolidBrush(branding::dib_pixel(branding::wallpaper::COLORS[p.color]));
            if !brush.is_null() {
                FillRect(dc, &client, brush);
                DeleteObject(brush);
            }
        } else {
            // Render bounded bands rather than duplicating the entire desktop
            // in the shell's private address space.
            let mut pixels = vec![0u32; width as usize * 32];
            for y in (0..height).step_by(32) {
                let count = (height - y).min(32);
                for row in 0..count {
                    for x in 0..width {
                        pixels[(row * width + x) as usize] = sampler.pixel(x, y + row);
                    }
                }
                blit(
                    dc,
                    0,
                    y as i32,
                    width,
                    count,
                    &pixels[..(width * count) as usize],
                );
            }
        }
        let old = SelectObject(dc, GetStockObject(17));
        let mode = SetBkMode(dc, 1);
        for (index, (icon, label)) in ITEMS.into_iter().take(COUNT).enumerate() {
            let y = index as i32 * ROW;
            let mut pixels = [0u32; 32 * 32];
            desktop::render(icon, 0xff00ff, &mut pixels);
            let x = (WIDTH - 32) / 2;
            for (i, pixel) in pixels.iter_mut().enumerate() {
                if *pixel == 0xff00ff {
                    *pixel =
                        sampler.pixel((x + i as i32 % 32) as u32, (y + 8 + i as i32 / 32) as u32);
                }
            }
            blit(dc, x, y + 8, 32, 32, &pixels);
            let lines: &[&str] = match icon {
                Icon::Network => &["My Network", "Places"],
                _ => &[label],
            };
            for (row, line) in lines.iter().enumerate() {
                let (top, height) = if lines.len() == 2 {
                    (41 + 14 * row as i32, 14)
                } else {
                    (43, 16)
                };
                let units = wide(line);
                let count = units.len() as i32 - 1;
                let mut size = Size::default();
                GetTextExtentPoint32W(dc, units.as_ptr(), count, &mut size);
                let width = (size.width + 4).clamp(4, WIDTH);
                let mut rect = Rect {
                    left: (WIDTH - width) / 2,
                    top: y + top,
                    right: (WIDTH + width) / 2,
                    bottom: y + top + height,
                };
                if SELECTED == Some(index) {
                    FillRect(dc, &rect, GetSysColorBrush(13));
                } else if p.background != 0 {
                    let mut shadow = Rect {
                        left: rect.left + 1,
                        right: rect.right + 1,
                        top: rect.top + 1,
                        bottom: rect.bottom + 1,
                    };
                    SetTextColor(dc, 0);
                    DrawTextW(
                        dc,
                        units.as_ptr(),
                        count,
                        &mut shadow,
                        DT_SINGLELINE | DT_VCENTER | 1 | DT_NOPREFIX,
                    );
                }
                let ink = if SELECTED == Some(index) {
                    GetSysColor(14)
                } else {
                    desktop_ink(&p)
                };
                SetTextColor(dc, ink);
                DrawTextW(
                    dc,
                    units.as_ptr(),
                    count,
                    &mut rect,
                    DT_SINGLELINE | DT_VCENTER | 1 | DT_NOPREFIX,
                );
            }
        }
        paint_version(dc, &client, &p);
        SetBkMode(dc, mode);
        if !old.is_null() {
            SelectObject(dc, old);
        }
        EndPaint(window, &ps);
    }
}

unsafe fn open(window: Handle, item: usize) {
    unsafe {
        let text = match ITEMS[item].0 {
            Icon::Computer => {
                crate::computer::open();
                return;
            }
            Icon::Documents => {
                crate::computer::open_documents();
                return;
            }
            Icon::Network => "Network browsing is not implemented yet.",
            Icon::RecycleBin => {
                crate::computer::open_bin();
                return;
            }
            Icon::Install => {
                crate::install::open();
                return;
            }
            Icon::CommandPrompt => {
                crate::launch("cmd.exe");
                return;
            }
        };
        MessageBoxW(
            window,
            wide(text).as_ptr(),
            wide(ITEMS[item].1).as_ptr(),
            0x40,
        );
    }
}

unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                paint(window);
                0
            }
            WM_DISPLAYCHANGE => {
                let width = GetSystemMetrics(SM_CXSCREEN);
                let height = GetSystemMetrics(SM_CYSCREEN);
                crate::resize_shell(window, 0, width, height);
                0
            }
            WM_RBUTTONUP => {
                let (x, y) = win32::gui::coordinates(lp);
                let item = item_at(x, y);
                SELECTED = item;
                InvalidateRect(window, null(), 0);
                let computer = item.is_some_and(|i| matches!(ITEMS[i].0, Icon::Computer));
                crate::menu::desktop_context(window, x, y, computer);
                0
            }
            0x201 | 0x203 => {
                let (x, y) = win32::gui::coordinates(lp);
                let item = item_at(x, y);
                SELECTED = item;
                InvalidateRect(window, null(), 0);
                if msg == 0x203 {
                    if let Some(item) = item {
                        open(window, item);
                    }
                }
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}

pub unsafe fn create(instance: Handle, width: i32, height: i32) -> bool {
    unsafe {
        let class = wide("DeadOS_DesktopIcons");
        if RegisterClassExW(&WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 8, // CS_DBLCLKS
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: null_mut(),
            cursor: null_mut(),
            background: GetSysColorBrush(1),
            menu_name: null(),
            class_name: class.as_ptr(),
            small_icon: null_mut(),
        }) == 0
        {
            return false;
        }
        let window = CreateWindowExW(
            0x08000000,
            class.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return false;
        }
        WINDOW = window;
        ShowWindow(window, SW_SHOWNOACTIVATE);
        true
    }
}
