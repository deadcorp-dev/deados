//! Native/guest probe for the public menu, window hotkey and status bar ABI.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{comctl32::*, runtime::wide, *};

static mut MENU: Handle = null_mut();
static mut MEASURED: u32 = 0;
static mut DRAWN: u32 = 0;
static mut TIMER: u32 = 0;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe {
            ExitProcess(code);
        }
    }
}
unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            0x2c => {
                require(wp == 0 && lp != 0, 20);
                let m = &mut *(lp as *mut MeasureItem);
                require(
                    m.control_type == 1
                        && m.control_id == 0
                        && m.item_id == 77
                        && m.data == 0x12345678,
                    21,
                );
                m.width = 92;
                m.height = 31;
                MEASURED += 1;
                1
            }
            0x2b => {
                require(wp == 0 && lp != 0, 22);
                let d = &*(lp as *const DrawItem);
                require(
                    d.control_type == 1
                        && d.control_id == 0
                        && d.item_id == 77
                        && d.data == 0x12345678
                        && d.window == MENU
                        && !d.dc.is_null()
                        && d.rect.bottom - d.rect.top == 31
                        && d.rect.right - d.rect.left >= 92,
                    23,
                );
                require(FillRect(d.dc, &d.rect, GetSysColorBrush(15)) != 0, 24);
                DRAWN += 1;
                1
            }
            WM_TIMER => {
                TIMER += 1;
                if DRAWN != 0 || TIMER >= 10 {
                    KillTimer(window, 1);
                    require(EndMenu() != 0, 25);
                }
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}
unsafe fn statusbar(root: Handle, instance: Handle) {
    unsafe {
        require(
            InitCommonControlsEx(&InitCommonControls {
                size: 8,
                classes: ICC_BAR_CLASSES,
            }) != 0,
            31,
        );
        let bar = CreateWindowExW(
            0,
            wide("msctls_statusbar32").as_ptr(),
            wide("").as_ptr(),
            0x50000000 | SBARS_SIZEGRIP,
            0,
            0,
            100,
            20,
            root,
            41usize as Handle,
            instance,
            null(),
        );
        require(!bar.is_null(), 32);
        let edges = [85i32, 157, -1];
        require(
            SendMessageW(bar, SB_SETPARTS, edges.len(), edges.as_ptr() as isize) != 0,
            33,
        );
        let mut actual = [0i32; 3];
        require(
            SendMessageW(bar, SB_GETPARTS, actual.len(), actual.as_mut_ptr() as isize) == 3
                && actual == edges,
            34,
        );
        require(SendMessageW(bar, SB_GETPARTS, 0, 0) == 3, 35);
        let mut borders = [0i32; 3];
        require(
            SendMessageW(bar, SB_GETBORDERS, 0, borders.as_mut_ptr() as isize) != 0,
            36,
        );
        let text = wide("CPU:  7%");
        require(
            SendMessageW(bar, SB_SETTEXTW, 1, text.as_ptr() as isize) != 0,
            37,
        );
        let mut output = [0u16; 32];
        let length = text.len() - 1;
        require(
            SendMessageW(bar, SB_GETTEXTLENGTHW, 1, 0) == length as isize,
            38,
        );
        require(
            SendMessageW(bar, SB_GETTEXTW, 1, output.as_mut_ptr() as isize) == length as isize
                && output[..text.len()] == text[..],
            39,
        );
        let mut pane = Rect::default();
        require(
            SendMessageW(bar, SB_GETRECT, 1, (&raw mut pane) as isize) != 0
                && pane.left == edges[0] + borders[2]
                && pane.right == edges[1]
                && pane.top == borders[1]
                && pane.bottom > pane.top,
            40,
        );
        require(
            SendMessageW(bar, SB_GETRECT, 3, (&raw mut pane) as isize) == 0,
            41,
        );
        require(MoveWindow(root, 10, 10, 330, 160, 1) != 0, 42);
        SendMessageW(bar, WM_SIZE, 0, 0);
        let mut client = Rect::default();
        GetClientRect(bar, &mut client);
        require(
            SendMessageW(bar, SB_GETRECT, 2, (&raw mut pane) as isize) != 0
                && pane.right == client.right - 18
                && pane.left == edges[1] + borders[2]
                && pane.bottom == client.bottom,
            43,
        );
        require(
            SendMessageW(bar, SB_GETTEXTLENGTHW, 1, 0) == length as isize,
            44,
        );
        require(DestroyWindow(bar) != 0, 45);
    }
}
unsafe fn sizing_hits(root: Handle) {
    unsafe {
        let mut r = Rect::default();
        require(GetWindowRect(root, &mut r) != 0, 46);
        let mx = (r.left + r.right) / 2;
        let my = (r.top + r.bottom) / 2;
        for (code, (x, y, hit)) in [
            (r.left + 1, my, 10),
            (r.right - 2, my, 11),
            (mx, r.top + 1, 12),
            (r.left + 1, r.top + 1, 13),
            (r.right - 2, r.top + 1, 14),
            (mx, r.bottom - 2, 15),
            (r.left + 1, r.bottom - 2, 16),
            (r.right - 2, r.bottom - 2, 17),
            (mx, my, 1),
        ]
        .into_iter()
        .enumerate()
        {
            let packed = (x as u16 as u32 | ((y as u16 as u32) << 16)) as isize;
            require(SendMessageW(root, 0x84, 0, packed) == hit, 47 + code as u32);
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let name = wide("DeadOS.UiParityProbe");
        let instance = GetModuleHandleW(null());
        let class = WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: null_mut(),
            cursor: null_mut(),
            background: GetSysColorBrush(15),
            menu_name: null(),
            class_name: name.as_ptr(),
            small_icon: null_mut(),
        };
        require(RegisterClassExW(&class) != 0, 10);
        let create = || {
            CreateWindowExW(
                0,
                name.as_ptr(),
                wide("UI parity probe").as_ptr(),
                0x00cf0000,
                10,
                10,
                200,
                100,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        let root = create();
        require(!root.is_null(), 11);
        require(RegisterHotKey(root, 31, 0x4007, 0x7a) != 0, 12);
        require(RegisterHotKey(root, 32, 0x4007, 0x7a) == 0, 13);
        require(UnregisterHotKey(root, 31) != 0, 14);
        require(RegisterHotKey(root, 32, 0x4007, 0x7a) != 0, 15);
        require(DestroyWindow(root) != 0, 16);
        let root = create();
        require(!root.is_null(), 17);
        require(
            RegisterHotKey(root, 33, 0x4007, 0x7a) != 0 && UnregisterHotKey(root, 33) != 0,
            18,
        );
        statusbar(root, instance);
        MENU = CreatePopupMenu();
        require(
            !MENU.is_null() && AppendMenuW(MENU, 0x100, 77, 0x12345678usize as *const u16) != 0,
            19,
        );
        require(IsZoomed(root) == 0, 26);
        ShowWindow(root, 4);
        sizing_hits(root);
        require(SetTimer(root, 1, 100, None) != 0, 27);
        require(
            TrackPopupMenu(MENU, 0x100, 25, 45, 0, root, null()) == 0,
            28,
        );
        require(MEASURED > 0 && DRAWN > 0 && TIMER > 0, 29);
        require(DestroyMenu(MENU) != 0 && DestroyWindow(root) != 0, 30);
        ExitProcess(0);
    }
}
