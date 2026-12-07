//! Ordinary CB/LB/placement contracts through actual imported USER providers.
use super::{require, wide};
use alloc::vec::Vec;
use win32::*;
static mut CODES: [usize; 64] = [0; 64];
static mut COUNT: usize = 0;
static mut DESTROY_DROPDOWN: bool = false;
static mut POSITION_CODES: u64 = 0;
static INTERACTIVE: win32::dialog::Buffer = win32::dialog::Buffer::new();
static mut OUTSIDE_CLICK: bool = false;
static mut FOCUS_WINDOWS: [Handle; 3] = [core::ptr::null_mut(); 3];
static mut FOCUS_EVENTS: [u32; 8] = [0; 8];
static mut FOCUS_COUNT: usize = 0;
static mut FOCUS_REDIRECT: Handle = core::ptr::null_mut();
static mut CAPTURE_EVENTS: u64 = 0;
static mut LONG_LIST_FONT: Handle = core::ptr::null_mut();
unsafe fn long_list_paint(owner: Handle) {
    unsafe {
        // A small real outline face makes a complete 512-unit chunk fit on
        // screen. Compare its following text with a separately placed label.
        let font = CreateFontW(
            -2,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            w!("Selawik").as_ptr(),
        );
        require(!font.is_null(), 651);
        LONG_LIST_FONT = font;
        let mut label = Vec::new();
        label.resize(512, 32u16);
        label.extend_from_slice(&[77; 6]);
        label.push(0);
        let long = CreateWindowExW(
            0x08000000,
            w!("ListBox").as_ptr(),
            w!("").as_ptr(),
            WS_POPUP,
            20,
            300,
            900,
            40,
            owner,
            core::ptr::null_mut(),
            GetModuleHandleW(core::ptr::null()),
            core::ptr::null(),
        );
        require(!long.is_null(), 652);
        SendMessageW(long, 0x30, font as usize, 0);
        require(
            SendMessageW(long, 0x180, 0, label.as_ptr() as isize) == 0,
            653,
        );
        let dc = GetDC(long);
        require(!dc.is_null(), 654);
        let previous = SelectObject(dc, font);
        let mut extent = Size::default();
        require(
            GetTextExtentPoint32W(dc, label.as_ptr(), 512, &mut extent) != 0
                && extent.width > 0
                && extent.width < 850,
            655,
        );
        SelectObject(dc, previous);
        ReleaseDC(long, dc);
        let reference = CreateWindowExW(
            0x08000000,
            w!("ListBox").as_ptr(),
            w!("").as_ptr(),
            WS_POPUP,
            20 + extent.width,
            360,
            60,
            40,
            owner,
            core::ptr::null_mut(),
            GetModuleHandleW(core::ptr::null()),
            core::ptr::null(),
        );
        require(!reference.is_null(), 656);
        SendMessageW(reference, 0x30, font as usize, 0);
        require(
            SendMessageW(reference, 0x180, 0, w!("MMMMMM").as_ptr() as isize) == 0,
            657,
        );
        ShowWindow(long, 4);
        ShowWindow(reference, 4);
    }
}
unsafe fn focus_index(window: Handle) -> u32 {
    unsafe {
        (0..3)
            .find(|index| !window.is_null() && FOCUS_WINDOWS[*index] == window)
            .map_or(0, |index| index as u32 + 1)
    }
}
unsafe extern "system" fn input_dialog(window: Handle, message: u32, wp: usize, _: isize) -> isize {
    unsafe {
        let combo = GetDlgItem(window, 100);
        if message == WM_INITDIALOG {
            for index in 0..20 {
                let value = win32::runtime::wide(&alloc::format!("history {index:02}"));
                require(
                    SendMessageW(combo, 0x143, 0, value.as_ptr() as isize) == index,
                    636,
                );
            }
            SendMessageW(combo, 0x141, 32000, 0);
            SetWindowTextW(combo, w!("typed command").as_ptr());
            SendMessageW(combo, 0x142, 0, -65536);
            long_list_paint(window);
            return 1;
        }
        if message == WM_COMMAND && wp as u16 == 101 {
            require(
                SendMessageW(combo, 0x157, 0, 0) == 0
                    && text(combo, &win32::text::wide::<6>("manual")),
                637,
            );
            OUTSIDE_CLICK = true;
            SetWindowTextW(combo, w!("after outside click").as_ptr());
            SetFocus(combo);
            return 1;
        }
        if message == WM_COMMAND && wp as u16 == 1 {
            require(
                OUTSIDE_CLICK && text(combo, &win32::text::wide::<10>("history 19")),
                638,
            );
            EndDialog(window, 1);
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
            5,
            [0, 0, 252, 86],
            &win32::text::wide::<15>("Combo contracts"),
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
                0x82,
                0,
                12,
                12,
                226,
                11,
                0,
                "&Command, folder, document, or URL",
            ),
            (
                0x85,
                100,
                12,
                27,
                228,
                90,
                WS_TABSTOP | WS_VSCROLL | 2 | 0x40,
                "",
            ),
            (0x80, 101, 12, 61, 58, 15, WS_TABSTOP, "&Browse..."),
            (0x80, 1, 129, 61, 52, 15, WS_TABSTOP | 1, "&Open"),
            (0x80, 2, 188, 61, 52, 15, WS_TABSTOP, "Cancel"),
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
            ) == 1,
            639,
        );
        require(DeleteObject(LONG_LIST_FONT) != 0, 658);
        LONG_LIST_FONT = core::ptr::null_mut();
    }
}
#[repr(C)]
struct Position {
    window: Handle,
    after: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
}
unsafe extern "system" fn parent(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let index = focus_index(window);
        if index != 0 && matches!(message, 7 | 8) {
            require(FOCUS_COUNT < 8, 640);
            FOCUS_EVENTS[FOCUS_COUNT] = (index << 24)
                | (message << 16)
                | (focus_index(wp as Handle) << 8)
                | focus_index(GetFocus());
            FOCUS_COUNT += 1;
            if message == 8 && !FOCUS_REDIRECT.is_null() {
                let redirect = FOCUS_REDIRECT;
                FOCUS_REDIRECT = core::ptr::null_mut();
                SetFocus(redirect);
            }
        }
        if index != 0 && message == 0x215 {
            require(GetCapture() == lp as Handle, 641);
            CAPTURE_EVENTS =
                (CAPTURE_EVENTS << 16) | u64::from((index << 8) | focus_index(lp as Handle));
        }
        if message == WM_COMMAND {
            if COUNT < 64 {
                CODES[COUNT] = wp >> 16;
                COUNT += 1;
            }
            if DESTROY_DROPDOWN && wp >> 16 == 7 {
                DestroyWindow(lp as Handle);
            }
            return 0;
        }
        if matches!(message, 0x46 | 0x83 | 0x47 | 3 | 5) {
            POSITION_CODES = POSITION_CODES * 256 + message as u64;
        }
        if message == 0x46 && wp == 0 && lp != 0 {
            let position = &mut *(lp as *mut Position);
            if position.x == 1234 {
                position.x = 23;
                position.y = 29;
                position.width = 320;
                position.height = 210;
            }
        }
        DefWindowProcW(window, message, wp, lp)
    }
}
unsafe fn events(codes: &[usize]) -> bool {
    unsafe {
        COUNT == codes.len()
            && core::slice::from_raw_parts((&raw const CODES).cast::<usize>(), COUNT) == codes
    }
}
unsafe fn text(window: Handle, value: &[u16]) -> bool {
    let mut buffer = Vec::new();
    buffer.resize(value.len() + 1, 0);
    unsafe {
        GetWindowTextLengthW(window) as usize == value.len()
            && GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) as usize
                == value.len()
            && &buffer[..value.len()] == value
    }
}
unsafe fn info(window: Handle) -> ComboBoxInfo {
    let null = core::ptr::null_mut();
    let mut result = ComboBoxInfo {
        size: core::mem::size_of::<ComboBoxInfo>() as u32,
        item: Rect::default(),
        button: Rect::default(),
        state: 0,
        combo: null,
        edit: null,
        list: null,
    };
    require(unsafe { GetComboBoxInfo(window, &mut result) } != 0, 601);
    result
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
                class_name: w!("ComboContract").as_ptr(),
                small_icon: null,
            }) != 0,
            602,
        );
        let owner = CreateWindowExW(
            0,
            w!("ComboContract").as_ptr(),
            w!("").as_ptr(),
            0,
            0,
            0,
            400,
            260,
            null,
            null,
            instance,
            core::ptr::null(),
        );
        require(!owner.is_null(), 603);
        POSITION_CODES = 0;
        require(MoveWindow(owner, 1234, 10, 200, 100, 0) != 0, 604);
        let mut rectangle = Rect::default();
        GetWindowRect(owner, &mut rectangle);
        require(
            (
                rectangle.left,
                rectangle.top,
                rectangle.right,
                rectangle.bottom,
            ) == (23, 29, 343, 239),
            605,
        );
        require(POSITION_CODES == 0x4683470503, 606);
        for index in 0..3 {
            FOCUS_WINDOWS[index] = CreateWindowExW(
                0,
                w!("ComboContract").as_ptr(),
                w!("").as_ptr(),
                WS_CHILD,
                0,
                0,
                40,
                30,
                owner,
                null,
                instance,
                core::ptr::null(),
            );
            require(!FOCUS_WINDOWS[index].is_null(), 642);
        }
        let [first, second, third] = FOCUS_WINDOWS;
        SetFocus(first);
        FOCUS_COUNT = 0;
        require(
            SetFocus(second) == first
                && GetFocus() == second
                && FOCUS_COUNT == 2
                && FOCUS_EVENTS[0] == 0x01080202
                && FOCUS_EVENTS[1] == 0x02070102,
            643,
        );
        SetFocus(first);
        FOCUS_COUNT = 0;
        FOCUS_REDIRECT = third;
        require(
            SetFocus(second) == first
                && GetFocus() == third
                && FOCUS_COUNT == 3
                && FOCUS_EVENTS[0] == 0x01080202
                && FOCUS_EVENTS[1] == 0x02080303
                && FOCUS_EVENTS[2] == 0x03070203,
            644,
        );
        SetLastError(0);
        require(
            SetFocus(0x76543210usize as Handle).is_null()
                && GetLastError() == 1400
                && GetFocus() == third,
            648,
        );
        CAPTURE_EVENTS = 0;
        SetCapture(first);
        SetLastError(0);
        require(
            SetCapture(0x76543210usize as Handle).is_null()
                && GetLastError() == 1400
                && GetCapture() == first,
            649,
        );
        require(SetCapture(second) == first && CAPTURE_EVENTS == 0x0102, 645);
        require(ReleaseCapture() != 0 && CAPTURE_EVENTS == 0x01020200, 646);
        SetFocus(null);
        for child in [first, second, third] {
            require(DestroyWindow(child) != 0, 647);
        }
        FOCUS_WINDOWS = [null; 3];
        let create = |kind| {
            CreateWindowExW(
                0,
                w!("ComboBox").as_ptr(),
                w!("").as_ptr(),
                WS_CHILD | WS_TABSTOP | 0x40 | kind,
                8,
                8,
                280,
                160,
                owner,
                100usize as Handle,
                instance,
                core::ptr::null(),
            )
        };
        let combo = create(2);
        require(!combo.is_null(), 607);
        // Selection geometry must use the control's font, not a HWND passed
        // to GDI as though it were a DC. Compare with a separately acquired DC.
        let font = CreateFontW(
            -20,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            w!("Selawik").as_ptr(),
        );
        require(!font.is_null(), 660);
        for selected in [null, font] {
            SendMessageW(combo, 0x30, selected as usize, 0);
            let dc = GetDC(combo);
            require(!dc.is_null(), 661);
            if !selected.is_null() {
                require(!SelectObject(dc, selected).is_null(), 662);
            }
            let mut size = Size::default();
            require(
                GetTextExtentPoint32W(dc, w!("M").as_ptr(), 1, &mut size) != 0 && size.height > 0,
                663,
            );
            require(ReleaseDC(combo, dc) != 0, 664);
            require(
                SendMessageW(combo, 0x154, usize::MAX, 0) == size.height as isize,
                665,
            );
        }
        SendMessageW(combo, 0x30, 0, 0);
        require(DeleteObject(font) != 0, 666);
        let controls = info(combo);
        require(
            controls.combo == combo
                && !controls.edit.is_null()
                && !controls.list.is_null()
                && controls.edit != controls.list,
            608,
        );
        GetWindowRect(combo, &mut rectangle);
        require(rectangle.bottom - rectangle.top < 40, 609);
        for (index, value) in [
            w!("alpha").as_slice(),
            w!("beta").as_slice(),
            w!("gamma").as_slice(),
        ]
        .into_iter()
        .enumerate()
        {
            require(
                SendMessageW(combo, 0x143, 0, value.as_ptr() as isize) == index as isize,
                610,
            );
        }
        require(SendMessageW(combo, 0x146, 0, 0) == 3, 611);
        COUNT = 0;
        require(
            SendMessageW(combo, 0x14e, 1, 0) == 1
                && text(combo, &[98, 101, 116, 97])
                && events(&[]),
            612,
        );
        require(
            SendMessageW(combo, 0x14e, 999, 0) == -1 && SendMessageW(combo, 0x147, 0, 0) == 1,
            613,
        );
        SendMessageW(controls.edit, WM_KEYDOWN, 40, 0);
        require(
            SendMessageW(combo, 0x147, 0, 0) == 2 && events(&[9, 1]),
            614,
        );
        COUNT = 0;
        SendMessageW(controls.edit, WM_CHAR, 120, 0);
        require(
            text(combo, &[120, 103, 97, 109, 109, 97])
                && SendMessageW(combo, 0x147, 0, 0) == -1
                && events(&[6, 5]),
            615,
        );
        require(SendMessageW(combo, 0x141, 32000, 0) == 1, 616);
        SetWindowTextW(combo, w!("command").as_ptr());
        SendMessageW(combo, 0x142, 0, -65536);
        require(SendMessageW(combo, 0x140, 0, 0) == 7 << 16, 617);
        SendMessageW(combo, 0x14e, 1, 0);
        require(
            SendMessageW(combo, 0x151, 1, 0x1234567887654321) == 0
                && SendMessageW(combo, 0x150, 1, 0) == 0x1234567887654321,
            618,
        );
        require(
            SendMessageW(combo, 0x158, usize::MAX, w!("BETA").as_ptr() as isize) == 1,
            619,
        );
        SendMessageW(combo, 0x144, 1, 0);
        require(
            SendMessageW(combo, 0x146, 0, 0) == 2
                && SendMessageW(combo, 0x147, 0, 0) == -1
                && text(combo, &[]),
            620,
        );
        SetWindowTextW(combo, w!("before dropdown").as_ptr());
        COUNT = 0;
        SendMessageW(combo, 0x14f, 1, 0);
        require(
            SendMessageW(combo, 0x157, 0, 0) == 1
                && IsWindowVisible(controls.list) != 0
                && events(&[7]),
            621,
        );
        SendMessageW(controls.edit, WM_KEYDOWN, 40, 0);
        require(text(combo, &[97, 108, 112, 104, 97]), 622);
        SendMessageW(controls.edit, WM_KEYDOWN, 27, 0);
        require(
            SendMessageW(combo, 0x157, 0, 0) == 0
                && text(
                    combo,
                    &[
                        98, 101, 102, 111, 114, 101, 32, 100, 114, 111, 112, 100, 111, 119, 110,
                    ],
                )
                && events(&[7, 1, 10, 8]),
            623,
        );
        SendMessageW(combo, 0x14b, 0, 0);
        require(
            SendMessageW(combo, 0x146, 0, 0) == 0 && text(combo, &[]),
            624,
        );
        let mut long = Vec::new();
        long.resize(32001, 120u16);
        long[32000] = 0;
        require(
            SendMessageW(combo, 0x143, 0, long.as_ptr() as isize) == 0
                && SendMessageW(combo, 0x149, 0, 0) == 32000,
            625,
        );
        let mut read = Vec::new();
        read.resize(32001, 0u16);
        require(
            SendMessageW(combo, 0x148, 0, read.as_mut_ptr() as isize) == 32000 && read == long,
            626,
        );
        let list = CreateWindowExW(
            0,
            w!("ListBox").as_ptr(),
            w!("").as_ptr(),
            WS_CHILD | WS_BORDER | 1,
            8,
            50,
            180,
            90,
            owner,
            101usize as Handle,
            instance,
            core::ptr::null(),
        );
        require(!list.is_null(), 627);
        for index in 0..20 {
            require(
                SendMessageW(list, 0x180, 0, w!("item").as_ptr() as isize) == index,
                628,
            );
        }
        SendMessageW(list, 0x186, 19, 0);
        require(
            SendMessageW(list, 0x188, 0, 0) == 19 && SendMessageW(list, 0x18e, 0, 0) > 0,
            629,
        );
        let dropdown = create(3);
        require(!dropdown.is_null(), 630);
        SendMessageW(dropdown, 0x143, 0, w!("first").as_ptr() as isize);
        SendMessageW(dropdown, 0x14e, 0, 0);
        require(
            info(dropdown).edit.is_null() && text(dropdown, &[102, 105, 114, 115, 116]),
            631,
        );
        require(create(1).is_null(), 632);
        let doomed = create(2);
        require(!doomed.is_null(), 633);
        DESTROY_DROPDOWN = true;
        SendMessageW(doomed, 0x14f, 1, 0);
        DESTROY_DROPDOWN = false;
        require(
            GetWindowLongPtrW(doomed, 0) == 0 && GetLastError() == 1400,
            634,
        );
        SendMessageW(combo, 0x14e, 0, 0);
        SetFocus(combo);
        require(
            GetFocus() == controls.edit && SendMessageW(combo, 0x140, 0, 0) == (32000isize << 16),
            650,
        );
        require(DestroyWindow(owner) != 0, 635);
    }
}
