//! Shell-owned initial desktop icon column. The background underneath the
//! column is the same COLOR_BACKGROUND as the session's solid desktop.
//! These untitled, nonactivating shell surfaces are not application tasks.
use branding::desktop::{self, Icon};
use core::ptr::{null, null_mut};
use win32::{runtime::wide, *};

const WIDTH: i32 = 96;
const ROW: i32 = 76;
const ITEMS: [(Icon, &str); 4] = [
    (Icon::Computer, "My Computer"),
    (Icon::Network, "Network"),
    (Icon::RecycleBin, "Recycle Bin"),
    (Icon::CommandPrompt, "Command Prompt"),
];
static mut SELECTED: Option<usize> = None;

fn item_at(x: i32, y: i32) -> Option<usize> {
    if !(0..WIDTH).contains(&x) || y < 0 {
        return None;
    }
    let item = (y / ROW) as usize;
    (item < ITEMS.len() && (6..62).contains(&(y % ROW)) && (7..WIDTH - 7).contains(&x))
        .then_some(item)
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
        FillRect(dc, &client, GetSysColorBrush(1));
        let old = SelectObject(dc, GetStockObject(17));
        let mode = SetBkMode(dc, 1);
        let background = GetSysColor(1);
        let info = BitmapInfoHeader::top_down_32(32, 32);
        for (index, (icon, label)) in ITEMS.into_iter().enumerate() {
            let y = index as i32 * ROW;
            let mut pixels = [0u32; 32 * 32];
            desktop::render(icon, background, &mut pixels);
            SetDIBitsToDevice(
                dc,
                (WIDTH - 32) / 2,
                y + 8,
                32,
                32,
                0,
                0,
                0,
                32,
                pixels.as_ptr().cast(),
                (&raw const info).cast(),
                DIB_RGB_COLORS,
            );
            let units = wide(label);
            let count = units.len() as i32 - 1;
            let mut size = Size::default();
            GetTextExtentPoint32W(dc, units.as_ptr(), count, &mut size);
            let width = (size.width + 4).clamp(4, WIDTH);
            let mut rect = Rect {
                left: (WIDTH - width) / 2,
                top: y + 43,
                right: (WIDTH + width) / 2,
                bottom: y + 59,
            };
            if SELECTED == Some(index) {
                FillRect(dc, &rect, GetSysColorBrush(13));
            }
            SetTextColor(dc, GetSysColor(14));
            DrawTextW(
                dc,
                units.as_ptr(),
                count,
                &mut rect,
                DT_SINGLELINE | DT_VCENTER | 1 | DT_NOPREFIX,
            );
        }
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
                if GetFileAttributesW(wide("C:\\").as_ptr()) != u32::MAX {
                    "Local Disk (C:) is available. File browsing is not implemented yet."
                } else {
                    "Local Disk (C:) is unavailable."
                }
            }
            Icon::Network => "Network browsing is not implemented yet.",
            Icon::RecycleBin => "Recycle Bin storage and recovery are not implemented yet.",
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

pub unsafe fn create(instance: Handle, height: i32) -> bool {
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
            WIDTH,
            (ROW * ITEMS.len() as i32).min(height),
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return false;
        }
        ShowWindow(window, SW_SHOWNOACTIVATE);
        true
    }
}
