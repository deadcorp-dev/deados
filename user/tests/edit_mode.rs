//! Ordinary imported Edit contracts; real input is checked in interactive().
use super::{require, wide};
use alloc::vec::Vec;
use win32::*;
static mut NOTIFICATIONS: [usize; 32] = [0; 32];
static mut COUNT: usize = 0;
static mut DESTROY_ON_UPDATE: bool = false;
const CLIP: &str = "Clipboard survives its source window";
static INTERACTIVE: win32::dialog::Buffer = win32::dialog::Buffer::new();
static mut EDIT_PROCEDURE: isize = 0;
static mut DOUBLE_SEEN: bool = false;
static mut AUTOSCROLL_SEEN: bool = false;
static mut DRAG_BASE: Option<u32> = None;
unsafe extern "system" fn input_edit(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let previous = core::mem::transmute::<isize, WindowProc>(EDIT_PROCEDURE);
        let result = CallWindowProcW(Some(previous), window, message, wp, lp);
        if message == 0x203 {
            let mut start = 0u32;
            let mut end = 0u32;
            SendMessageW(
                window,
                0xb0,
                &mut start as *mut _ as usize,
                &mut end as *mut _ as isize,
            );
            require((start, end) == (6, 10), 523);
            DOUBLE_SEEN = true;
        }
        if message == 0x200 && wp & 1 != 0 {
            let mut rect = Rect::default();
            GetClientRect(window, &mut rect);
            if i32::from(lp as i16) >= rect.right {
                let mut end = 0u32;
                SendMessageW(window, 0xb0, 0, &mut end as *mut _ as isize);
                DRAG_BASE = Some(end);
            }
        }
        if message == 0x202 {
            if let Some(base) = DRAG_BASE {
                let mut end = 0u32;
                SendMessageW(window, 0xb0, 0, &mut end as *mut _ as isize);
                AUTOSCROLL_SEEN |= end > base;
            }
            DRAG_BASE = None;
        }
        result
    }
}
unsafe extern "system" fn input_dialog(window: Handle, message: u32, wp: usize, _: isize) -> isize {
    unsafe {
        if message == WM_INITDIALOG {
            let edit = GetDlgItem(window, 100);
            EDIT_PROCEDURE = SetWindowLongPtrW(edit, -4, input_edit as *const () as isize);
            SendMessageW(edit, 0xc5, 32000, 0);
            SetWindowTextW(edit, w!("mouse selection").as_ptr());
            SendMessageW(edit, 0xb1, 0, -1);
            return 1;
        }
        if message == WM_COMMAND && wp as u16 == 1 {
            require(
                DOUBLE_SEEN
                    && AUTOSCROLL_SEEN
                    && text(
                        GetDlgItem(window, 100),
                        &win32::text::wide::<13>("alpha windows"),
                    ),
                521,
            );
            EndDialog(window, 42);
            return 1;
        }
        if message == WM_CLOSE || message == WM_COMMAND && wp as u16 == 2 {
            EndDialog(window, 0);
            return 1;
        }
    }
    0
}
pub unsafe fn interactive() {
    unsafe {
        let mut writer = INTERACTIVE.writer();
        writer.dialog(
            WS_POPUP | WS_CAPTION | WS_SYSMENU | 0x40,
            3,
            [20, 20, 240, 64],
            &win32::text::wide::<14>("Edit contracts"),
            &win32::dialog::Font {
                points: 9,
                weight: 400,
                italic: 0,
                charset: 1,
                face: &win32::text::wide::<7>("Selawik"),
            },
        );
        for (class, id, x, y, cx, cy, style, label) in [
            (
                0x81,
                100,
                8,
                8,
                224,
                15,
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
                "",
            ),
            (0x80, 1, 120, 40, 52, 15, WS_TABSTOP | 1, "Accept"),
            (0x80, 2, 180, 40, 52, 15, WS_TABSTOP, "Cancel"),
        ] {
            let label = win32::runtime::wide(label);
            writer.item(&win32::dialog::Item {
                class,
                id,
                x,
                y,
                cx,
                cy,
                style: WS_CHILD | WS_VISIBLE | style,
                text: &label[..label.len() - 1],
            });
        }
        require(
            DialogBoxIndirectParamW(
                GetModuleHandleW(core::ptr::null()),
                writer.finish(),
                core::ptr::null_mut(),
                Some(input_dialog),
                0,
            ) == 42,
            522,
        );
    }
}
unsafe extern "system" fn parent(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == WM_COMMAND {
            if COUNT < 32 {
                NOTIFICATIONS[COUNT] = wp >> 16;
                COUNT += 1;
            }
            if DESTROY_ON_UPDATE && wp >> 16 == 0x400 {
                DestroyWindow(lp as Handle);
            }
            return 0;
        }
        DefWindowProcW(window, message, wp, lp)
    }
}
unsafe fn text(window: Handle, expected: &[u16]) -> bool {
    let mut buffer = Vec::new();
    buffer.resize(expected.len() + 1, 0);
    unsafe {
        GetWindowTextLengthW(window) as usize == expected.len()
            && GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) as usize
                == expected.len()
            && &buffer[..expected.len()] == expected
    }
}
unsafe fn selection(window: Handle) -> (u32, u32) {
    let mut start = 0u32;
    let mut end = 0u32;
    unsafe {
        SendMessageW(
            window,
            0xb0,
            &mut start as *mut _ as usize,
            &mut end as *mut _ as isize,
        );
    }
    (start, end)
}
unsafe fn events(expected: &[usize]) -> bool {
    unsafe {
        COUNT == expected.len()
            && core::slice::from_raw_parts((&raw const NOTIFICATIONS).cast::<usize>(), COUNT)
                == expected
    }
}
unsafe fn create(parent: Handle, initial: *const u16, style: u32) -> Handle {
    unsafe {
        CreateWindowExW(
            0,
            w!("Edit").as_ptr(),
            initial,
            style,
            4,
            4,
            280,
            26,
            parent,
            if style & WS_CHILD != 0 {
                100usize as Handle
            } else {
                core::ptr::null_mut()
            },
            GetModuleHandleW(core::ptr::null()),
            core::ptr::null(),
        )
    }
}
pub unsafe fn child() {
    unsafe {
        let window = create(
            core::ptr::null_mut(),
            w!("").as_ptr(),
            WS_POPUP | ES_AUTOHSCROLL,
        );
        require(!window.is_null(), 501);
        SendMessageW(window, 0x302, 0, 0);
        let expected = win32::text::wide::<{ CLIP.len() }>(CLIP);
        require(text(window, &expected) && DestroyWindow(window) != 0, 502);
    }
}
pub unsafe fn check() {
    unsafe {
        let null = core::ptr::null_mut();
        let instance = GetModuleHandleW(core::ptr::null());
        require(
            RegisterClassExW(&WindowClass {
                size: core::mem::size_of::<WindowClass>() as u32,
                style: 0,
                procedure: Some(parent),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: null,
                cursor: null,
                background: null,
                menu_name: core::ptr::null(),
                class_name: w!("EditContract").as_ptr(),
                small_icon: null,
            }) != 0,
            503,
        );
        let owner = CreateWindowExW(
            0,
            w!("EditContract").as_ptr(),
            w!("").as_ptr(),
            0,
            0,
            0,
            300,
            100,
            null,
            null,
            instance,
            core::ptr::null(),
        );
        require(!owner.is_null(), 504);
        let mut long = Vec::new();
        long.resize(32001, b'x' as u16);
        long[32000] = 0;
        let edit = create(owner, long.as_ptr(), WS_CHILD | WS_BORDER | ES_AUTOHSCROLL);
        require(
            !edit.is_null()
                && GetWindowTextLengthW(edit) == 32000
                && SendMessageW(edit, 0xd5, 0, 0) == 30000,
            505,
        );
        SendMessageW(edit, 0xc5, 3, 0);
        SetWindowTextW(edit, w!("abcdef").as_ptr());
        require(
            text(edit, &[97, 98, 99, 100, 101, 102]) && selection(edit) == (0, 0),
            506,
        );
        SendMessageW(edit, 0xb1, 0, -1);
        COUNT = 0;
        SendMessageW(edit, 0xc2, 1, w!("123456").as_ptr() as isize);
        require(
            text(edit, &[49, 50, 51])
                && selection(edit) == (3, 3)
                && events(&[0x501, 0x400, 0x300]),
            507,
        );
        SendMessageW(edit, 0xc5, 5, 0);
        SetWindowTextW(edit, w!("abcde").as_ptr());
        SendMessageW(edit, 0xb1, 5, 5);
        COUNT = 0;
        SendMessageW(edit, WM_CHAR, 120, 0);
        require(
            events(&[0x501])
                && SendMessageW(edit, 0xc6, 0, 0) == 0
                && SendMessageW(edit, 0xb8, 0, 0) == 0,
            508,
        );
        SetWindowTextW(edit, w!("abc").as_ptr());
        SendMessageW(edit, 0xb1, 0, 2);
        SendMessageW(edit, 0xb1, usize::MAX, 0);
        require(selection(edit) == (2, 2), 509);
        SendMessageW(edit, 0xb1, 0, 0);
        COUNT = 0;
        SendMessageW(edit, WM_CHAR, 8, 0);
        require(events(&[]) && SendMessageW(edit, 0xc6, 0, 0) == 0, 510);
        SetWindowTextW(edit, w!("").as_ptr());
        for ch in [97, 98, 99] {
            SendMessageW(edit, WM_CHAR, ch, 0);
        }
        require(
            text(edit, &[97, 98, 99])
                && SendMessageW(edit, 0xc7, 0, 0) != 0
                && text(edit, &[])
                && SendMessageW(edit, 0xc7, 0, 0) != 0
                && text(edit, &[97, 98, 99]),
            511,
        );
        SendMessageW(edit, 0xcf, 1, 0);
        SendMessageW(edit, WM_CHAR, 120, 0);
        require(text(edit, &[97, 98, 99]), 512);
        SendMessageW(edit, 0xb1, 0, -1);
        SendMessageW(edit, 0xc2, 1, w!("xyz").as_ptr() as isize);
        require(text(edit, &[120, 121, 122]), 513);
        SendMessageW(edit, 0xcf, 0, 0);
        SendMessageW(edit, 0xc5, 32000, 0);
        SetWindowTextW(edit, long.as_ptr());
        SendMessageW(edit, 0xb1, 31999, 32000);
        SendMessageW(edit, 0xc2, 1, w!("Z").as_ptr() as isize);
        let mut tail = Vec::new();
        tail.resize(32001, 0u16);
        require(
            GetWindowTextW(edit, tail.as_mut_ptr(), 32001) == 32000 && tail[31999] == 90,
            514,
        );
        let other = create(
            owner,
            w!("").as_ptr(),
            WS_CHILD | WS_BORDER | ES_AUTOHSCROLL,
        );
        require(!other.is_null(), 515);
        SetWindowTextW(edit, w!("Clipboard survives its source window").as_ptr());
        SendMessageW(edit, 0xb1, 0, -1);
        SendMessageW(edit, 0x301, 0, 0);
        SendMessageW(other, 0x302, 0, 0);
        let expected = win32::text::wide::<{ CLIP.len() }>(CLIP);
        require(text(other, &expected), 516);
        require(
            create(owner, w!("").as_ptr(), WS_CHILD | ES_MULTILINE).is_null(),
            517,
        );
        let doomed = create(owner, w!("").as_ptr(), WS_CHILD | ES_AUTOHSCROLL);
        require(!doomed.is_null(), 518);
        DESTROY_ON_UPDATE = true;
        COUNT = 0;
        SetWindowTextW(doomed, w!("destroy during update").as_ptr());
        DESTROY_ON_UPDATE = false;
        require(
            GetWindowLongPtrW(doomed, 0) == 0 && GetLastError() == 1400 && events(&[0x400]),
            519,
        );
        require(DestroyWindow(owner) != 0, 520);
    }
}
