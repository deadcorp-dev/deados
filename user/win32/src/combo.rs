//! Standard dropdown ComboBox with real Edit and owned ListBox windows.
//! The public CB_* contract delegates to those controls and reports real
//! selection, edit, dropdown and lifetime notifications to the parent.
use crate::*;
use alloc::vec::Vec;
use core::{
    cmp::{max, min},
    ptr,
};
struct Combo {
    edit: Handle,
    list: Handle,
    height: i32,
    selection_height: Option<i32>,
    drop_height: i32,
    drop_width: i32,
    dropped: bool,
    suppress: bool,
    layout: bool,
    old_selection: isize,
    old_text: Vec<u16>,
}
#[repr(C)]
pub struct ComboBoxInfo {
    pub size: u32,
    pub item: Rect,
    pub button: Rect,
    pub state: u32,
    pub combo: Handle,
    pub edit: Handle,
    pub list: Handle,
}
pub(crate) unsafe fn is_class(name: *const u16) -> bool {
    unsafe { equal(name, wide::<9>("ComboBox\0").as_ptr()) }
}
unsafe fn state(window: Handle) -> *mut Combo {
    if unsafe { window_record(window) }.is_none() {
        return ptr::null_mut();
    }
    unsafe { GetWindowLongPtrW(window, 0) as *mut Combo }
}
unsafe fn notify(window: Handle, code: usize) {
    if let Some(record) = unsafe { window_record(window) } {
        if record.parent != 0 {
            unsafe {
                SendMessageW(
                    record.parent,
                    0x111,
                    (record.control_id & 65535) | (code << 16),
                    window as isize,
                );
            }
        }
    }
}
unsafe fn item_text(list: Handle, index: isize) -> Result<Vec<u16>, ()> {
    let length = unsafe { SendMessageW(list, 0x18a, index as usize, 0) };
    if length < 0 {
        return Err(());
    }
    let mut value = Vec::new();
    value
        .try_reserve_exact(length as usize + 1)
        .map_err(|_| ())?;
    value.resize(length as usize + 1, 0);
    if unsafe { SendMessageW(list, 0x189, index as usize, value.as_mut_ptr() as isize) } != length {
        return Err(());
    }
    Ok(value)
}
unsafe fn set_edit(window: Handle, text: *const u16) -> isize {
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            return 0;
        }
        let edit = (*raw).edit;
        if edit == 0 {
            return 0;
        }
        (*raw).suppress = true;
        let result = SendMessageW(edit, 0xc, 0, text as isize);
        let raw = state(window);
        if !raw.is_null() {
            (*raw).suppress = false;
        }
        result
    }
}
unsafe fn selected(window: Handle) -> isize {
    let raw = unsafe { state(window) };
    if raw.is_null() {
        return -1;
    }
    unsafe { SendMessageW((*raw).list, 0x188, 0, 0) }
}
unsafe fn select(window: Handle, index: isize) -> isize {
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            return -1;
        }
        let list = (*raw).list;
        let result = SendMessageW(list, 0x186, index as usize, 0);
        if result < 0 {
            if index == -1 {
                set_edit(window, wide::<1>("\0").as_ptr());
            }
            paint(window);
            return -1;
        }
        if let Ok(value) = item_text(list, result) {
            set_edit(window, value.as_ptr());
        }
        paint(window);
        result
    }
}
unsafe fn rectangles(window: Handle) -> (Rect, Rect) {
    let mut rect = Rect::default();
    unsafe {
        GetClientRect(window, &mut rect);
    }
    (
        Rect {
            left: 3,
            top: 3,
            right: max(3, rect.right - 20),
            bottom: max(3, rect.bottom - 3),
        },
        Rect {
            left: max(0, rect.right - 16),
            top: 1,
            right: rect.right - 1,
            bottom: rect.bottom - 1,
        },
    )
}
unsafe fn layout(window: Handle) {
    unsafe {
        let raw = state(window);
        if raw.is_null() || (*raw).layout {
            return;
        }
        (*raw).layout = true;
        let record = window_record(window).unwrap();
        let mut size = Size::default();
        if let Some(dc) = controls::FontDc::new(window) {
            GetTextExtentPoint32W(dc.handle, wide::<1>("M").as_ptr(), 1, &mut size);
        }
        (*raw).height = (*raw).selection_height.unwrap_or(max(1, size.height)) + 6;
        let mut outer = Rect::default();
        GetWindowRect(window, &mut outer);
        if outer.bottom - outer.top != (*raw).height {
            let origin = if record.style & 0x40000000 != 0 {
                let mut parent = Rect::default();
                GetWindowRect(record.parent, &mut parent);
                let parent_record = window_record(record.parent).unwrap();
                let (x, y) = window::insets(parent_record);
                (parent.left + x, parent.top + y)
            } else {
                (0, 0)
            };
            if MoveWindow(
                window,
                outer.left - origin.0,
                outer.top - origin.1,
                outer.right - outer.left,
                (*raw).height,
                0,
            ) == 0
            {
                let raw = state(window);
                if !raw.is_null() {
                    (*raw).layout = false;
                }
                return;
            }
        }
        let raw = state(window);
        if raw.is_null() {
            return;
        }
        let (item, _) = rectangles(window);
        let edit = (*raw).edit;
        let list = (*raw).list;
        if edit != 0 {
            MoveWindow(
                edit,
                item.left,
                item.top,
                max(1, item.right - item.left),
                max(1, item.bottom - item.top),
                0,
            );
        }
        let raw = state(window);
        if raw.is_null() {
            return;
        }
        let font = window_record(window).unwrap().font;
        if edit != 0 {
            SendMessageW(edit, 0x30, font, 0);
        }
        if list != 0 {
            SendMessageW(list, 0x30, font, 0);
        }
        let raw = state(window);
        if !raw.is_null() {
            (*raw).layout = false;
        }
    }
}
unsafe fn paint(window: Handle) {
    if unsafe { IsWindowVisible(window) } == 0 {
        return;
    }
    unsafe {
        let Some(record) = window_record(window) else {
            return;
        };
        let raw = state(window);
        if raw.is_null() {
            return;
        }
        let dropped = (*raw).dropped;
        let edit = (*raw).edit;
        let list = (*raw).list;
        let mut ps = PaintStruct::new();
        let dc = crate::update::redraw_control(window, &mut ps);
        if dc == 0 {
            return;
        }
        let mut rect = Rect::default();
        GetClientRect(window, &mut rect);
        FillRect(
            dc,
            &rect,
            GetSysColorBrush(if record.style & 0x08000000 != 0 {
                15
            } else {
                5
            }),
        );
        let inner = controls::edge(dc, rect, 16, 20);
        controls::edge(dc, inner, 21, 22);
        let (item, button) = rectangles(window);
        FillRect(dc, &button, GetSysColorBrush(15));
        let inner = controls::edge(
            dc,
            button,
            if dropped { 16 } else { 20 },
            if dropped { 20 } else { 16 },
        );
        if !dropped {
            controls::edge(dc, inner, 22, 21);
        }
        let x = (button.left + button.right) / 2;
        let y = (button.top + button.bottom) / 2 - 1;
        for row in 0..4 {
            FillRect(
                dc,
                &Rect {
                    left: x - 3 + row,
                    top: y + row,
                    right: x + 4 - row,
                    bottom: y + row + 1,
                },
                GetSysColorBrush(if record.style & 0x08000000 != 0 {
                    17
                } else {
                    18
                }),
            );
        }
        if edit == 0 {
            let index = SendMessageW(list, 0x188, 0, 0);
            if record.style & 0x10 != 0 {
                let focused = GetFocus() == window && !dropped;
                let data = if index < 0 {
                    0
                } else {
                    SendMessageW(list, 0x199, index as usize, 0) as usize
                };
                let info = deados_bindings::DrawItem {
                    control_type: 3,
                    control_id: record.control_id as u32,
                    item_id: index as u32,
                    action: 1,
                    state: 0x1000
                        | if focused { 0x11 } else { 0 }
                        | if record.style & 0x08000000 != 0 { 4 } else { 0 },
                    window: window as _,
                    dc: dc as _,
                    rect: deados_bindings::Rect {
                        left: item.left,
                        top: item.top,
                        right: item.right,
                        bottom: item.bottom,
                    },
                    data,
                };
                SendMessageW(
                    record.parent,
                    0x2b,
                    record.control_id,
                    (&raw const info) as isize,
                );
            } else if let Ok(text) = item_text(list, index) {
                if record.font != 0 {
                    SelectObject(dc, record.font);
                }
                SetBkMode(dc, 1);
                let focused = GetFocus() == window && !dropped;
                if focused {
                    FillRect(dc, &item, GetSysColorBrush(13));
                }
                SetTextColor(dc, GetSysColor(if focused { 14 } else { 8 }));
                let count = min(512, text.len().saturating_sub(1));
                let packet = abi::ClippedText {
                    text: abi::Text {
                        x: item.left,
                        y: item.top,
                        text: text.as_ptr() as u64,
                        units: count as u32,
                        reserved: 0,
                    },
                    clip: item,
                };
                native(abi::TEXT_CLIPPED, dc as u64, &packet as *const _ as u64, 0);
                if focused {
                    native(abi::FOCUS_RECT, dc as u64, &item as *const _ as u64, 0);
                }
            }
        }
        EndPaint(window, &ps);
    }
}
unsafe fn close(window: Handle, accept: bool) {
    unsafe {
        let raw = state(window);
        if raw.is_null() || !(*raw).dropped {
            return;
        }
        (*raw).dropped = false;
        let list = (*raw).list;
        let old = (*raw).old_selection;
        let text = core::mem::take(&mut (*raw).old_text);
        if !accept {
            SendMessageW(list, 0x186, old as usize, 0);
            if !text.is_empty() {
                set_edit(window, text.as_ptr());
            }
        }
        native(abi::TRACK_POPUP, list as u64, 0, 0);
        ShowWindow(list, 0);
        if GetCapture() == list {
            ReleaseCapture();
        }
        paint(window);
        notify(window, if accept { 9 } else { 10 });
        notify(window, 8);
    }
}
unsafe fn open(window: Handle) {
    unsafe {
        let raw = state(window);
        if raw.is_null() || (*raw).dropped {
            return;
        }
        let record = window_record(window).unwrap();
        if record.style & 0x08000000 != 0 {
            return;
        }
        let edit = (*raw).edit;
        let list = (*raw).list;
        let text = if edit != 0 {
            let length = GetWindowTextLengthW(edit).max(0) as usize;
            let mut text = Vec::new();
            if text.try_reserve_exact(length + 1).is_err() {
                notify(window, usize::MAX);
                return;
            }
            text.resize(length + 1, 0);
            GetWindowTextW(edit, text.as_mut_ptr(), text.len() as i32);
            text
        } else {
            Vec::new()
        };
        (*raw).old_text = text;
        (*raw).old_selection = selected(window);
        notify(window, 7);
        let raw = state(window);
        if raw.is_null() {
            return;
        }
        let mut rect = Rect::default();
        GetWindowRect(window, &mut rect);
        let count = SendMessageW(list, 0x18b, 0, 0).max(1) as i32;
        let row = SendMessageW(list, 0x1a1, 0, 0).max(1) as i32;
        let available = max(row, (*raw).drop_height);
        let rows = max(1, (available - 2) / row);
        let height = min(count, rows) * row + 2;
        let width = max(rect.right - rect.left, (*raw).drop_width);
        let y = if rect.bottom + height <= GetSystemMetrics(1) {
            rect.bottom
        } else {
            max(0, rect.top - height)
        };
        if MoveWindow(list, rect.left, y, width, height, 0) == 0 {
            return;
        }
        let raw = state(window);
        if raw.is_null() {
            return;
        }
        (*raw).dropped = true;
        ShowWindow(list, 4);
        native(abi::TRACK_POPUP, list as u64, window as u64, 0);
        paint(window);
        SendMessageW(list, 0xf, 0, 0);
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetComboBoxInfo(window: Handle, output: *mut ComboBoxInfo) -> i32 {
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            SetLastError(1400);
            return 0;
        }
        if output.is_null() || (*output).size as usize != core::mem::size_of::<ComboBoxInfo>() {
            SetLastError(87);
            return 0;
        }
        let (item, button) = rectangles(window);
        output.write(ComboBoxInfo {
            size: core::mem::size_of::<ComboBoxInfo>() as u32,
            item,
            button,
            state: if (*raw).dropped { 8 } else { 0 },
            combo: window,
            edit: (*raw).edit,
            list: (*raw).list,
        });
        1
    }
}
unsafe fn keyboard(window: Handle, message: u32, key: usize, lp: isize) -> bool {
    unsafe {
        let raw = state(window);
        if raw.is_null() {
            return false;
        }
        if message == 0x100 || message == 0x104 {
            if message == 0x100 && key == 115 || message == 0x104 && matches!(key, 38 | 40) {
                if (*raw).dropped {
                    close(window, true);
                } else {
                    open(window);
                }
                return true;
            }
            if (*raw).dropped && matches!(key, 13 | 27) {
                close(window, key == 13);
                return true;
            }
            if matches!(key, 38 | 40 | 33 | 34) {
                let list = (*raw).list;
                SendMessageW(list, 0x100, key, lp);
                return true;
            }
        }
        false
    }
}
unsafe extern "system" fn edit_procedure(
    edit: Handle,
    message: u32,
    wp: usize,
    lp: isize,
) -> isize {
    unsafe {
        let Some(record) = window_record(edit) else {
            return 0;
        };
        let window = record.parent;
        let raw = state(window);
        if raw.is_null() {
            return edit::procedure(edit, message, wp, lp);
        }
        if message == 0x87 && lp != 0 {
            let msg = &*(lp as *const Message);
            if (*raw).dropped && msg.wparam == 9 {
                close(window, true);
            } else if (*raw).dropped && matches!(msg.wparam, 13 | 27) || msg.wparam == 115 {
                return 4;
            }
        }
        if keyboard(window, message, wp, lp) {
            return 0;
        }
        edit::procedure(edit, message, wp, lp)
    }
}
pub(crate) unsafe extern "system" fn procedure(
    window: Handle,
    message: u32,
    wp: usize,
    lp: isize,
) -> isize {
    unsafe {
        if message == 0x81 {
            let creation = &*(lp as *const window::Creation);
            let kind = creation.style & 3;
            if !matches!(kind, 2 | 3)
                || creation.style & (0x20 | 0x2000 | 0x4000) != 0
                || creation.style & 0x10 != 0 && creation.style & 0x200 == 0
            {
                SetLastError(50);
                return 0;
            }
            let raw = HeapAlloc(GetProcessHeap(), 0, core::mem::size_of::<Combo>()).cast::<Combo>();
            if raw.is_null() {
                SetLastError(8);
                return 0;
            }
            raw.write(Combo {
                edit: 0,
                list: 0,
                height: 22,
                selection_height: None,
                drop_height: max(18, creation.height - 22),
                drop_width: 0,
                dropped: false,
                suppress: false,
                layout: false,
                old_selection: -1,
                old_text: Vec::new(),
            });
            SetWindowLongPtrW(window, 0, raw as isize);
            return 1;
        }
        let raw = state(window);
        if raw.is_null() {
            return DefWindowProcW(window, message, wp, lp);
        }
        if message == 0x82 {
            SetWindowLongPtrW(window, 0, 0);
            ptr::drop_in_place(raw);
            HeapFree(GetProcessHeap(), 0, raw.cast());
            return 0;
        }
        if message == WM_CREATE {
            let creation = &*(lp as *const window::Creation);
            if creation.style & 3 == 2 {
                let edit = CreateWindowExW(
                    0,
                    wide::<5>("Edit\0").as_ptr(),
                    creation.title,
                    0x50000000 | 0x80,
                    3,
                    3,
                    max(1, creation.width - 23),
                    16,
                    window,
                    1001,
                    creation.instance,
                    ptr::null(),
                );
                if edit == 0 {
                    return -1;
                }
                (*raw).edit = edit;
                SetWindowLongPtrW(edit, -4, edit_procedure as *const () as isize);
            }
            let list = CreateWindowExW(
                0x08000000,
                wide::<10>("ComboLBox\0").as_ptr(),
                ptr::null(),
                0x80000000
                    | 0x800000
                    | 1
                    | if creation.style & 0x100 != 0 { 2 } else { 0 }
                    | if creation.style & 0x10 != 0 { 0x50 } else { 0 },
                0,
                0,
                max(32, creation.width),
                max(20, (*raw).drop_height),
                window,
                0,
                creation.instance,
                ptr::null(),
            );
            if list == 0 {
                return -1;
            }
            if state(window) != raw {
                DestroyWindow(list);
                return -1;
            }
            (*raw).list = list;
            layout(window);
            return 0;
        }
        if message == 0x30 {
            controls::control_font(window, message, wp, 0);
            layout(window);
            if lp != 0 {
                paint(window);
            }
            return 0;
        }
        if let Some(value) = controls::control_font(window, message, wp, lp) {
            return value;
        }
        if keyboard(window, message, wp, lp) {
            return 0;
        }
        match message {
            0xf => {
                paint(window);
                0
            }
            5 => {
                layout(window);
                0
            }
            0x46 => {
                if lp != 0 && !(*raw).layout {
                    let position = &mut *(lp as *mut window::Position);
                    if position.height > (*raw).height {
                        (*raw).drop_height = position.height - (*raw).height;
                    }
                    position.height = (*raw).height;
                }
                0
            }
            0x87 => {
                if (*raw).dropped && matches!(wp, 13 | 27) {
                    4
                } else {
                    0x81
                }
            }
            7 => {
                let edit = (*raw).edit;
                if edit != 0 && GetFocus() == window {
                    SetFocus(edit);
                    if !state(window).is_null() && GetFocus() == edit {
                        SendMessageW(edit, 0xb1, 0, -1);
                    }
                } else {
                    notify(window, 3);
                }
                paint(window);
                0
            }
            8 => {
                if (*raw).edit == 0 {
                    close(window, false);
                    notify(window, 4);
                }
                paint(window);
                0
            }
            0xa => {
                let edit = (*raw).edit;
                let list = (*raw).list;
                if wp == 0 {
                    close(window, false);
                }
                if edit != 0 {
                    EnableWindow(edit, wp as i32);
                }
                if list != 0 {
                    EnableWindow(list, wp as i32);
                }
                paint(window);
                0
            }
            WM_DESTROY => {
                close(window, false);
                0
            }
            0x28 => {
                if let Some(record) = window_record(window) {
                    if record.parent != 0 {
                        SendMessageW(record.parent, 0x28, window, 1);
                    }
                }
                0
            }
            0x2b | 0x2c if lp != 0 => {
                let Some(record) = window_record(window) else {
                    return 0;
                };
                if message == 0x2b {
                    let mut draw = (lp as *const deados_bindings::DrawItem).read();
                    draw.control_type = 3;
                    draw.control_id = record.control_id as u32;
                    draw.window = window as _;
                    SendMessageW(
                        record.parent,
                        message,
                        record.control_id,
                        (&raw const draw) as isize,
                    )
                } else {
                    let measure = &mut *(lp as *mut deados_bindings::MeasureItem);
                    measure.control_type = 3;
                    measure.control_id = record.control_id as u32;
                    SendMessageW(record.parent, message, record.control_id, lp)
                }
            }
            0x111 => {
                let code = wp >> 16;
                let from = lp as Handle;
                if from == (*raw).edit {
                    match code {
                        0x100 => {
                            notify(window, 3);
                        }
                        0x200 => {
                            let focus = GetFocus();
                            if focus != window && focus != (*raw).list {
                                close(window, false);
                                notify(window, 4);
                            }
                        }
                        0x400 | 0x300 => {
                            if !(*raw).suppress {
                                if code == 0x400 {
                                    SendMessageW((*raw).list, 0x186, usize::MAX, 0);
                                }
                                notify(window, if code == 0x400 { 6 } else { 5 });
                            }
                        }
                        0x500 => notify(window, usize::MAX),
                        _ => {}
                    }
                } else if from == (*raw).list && code == 1 {
                    let list = (*raw).list;
                    let index = SendMessageW(list, 0x188, 0, 0);
                    if let Ok(value) = item_text(list, index) {
                        set_edit(window, value.as_ptr());
                        let raw = state(window);
                        if !raw.is_null() && (*raw).edit != 0 {
                            SendMessageW(
                                (*raw).edit,
                                0xb1,
                                0,
                                if GetFocus() == (*raw).edit { -1 } else { 0 },
                            );
                        }
                    }
                    paint(window);
                    let raw = state(window);
                    if !raw.is_null() && !(*raw).dropped {
                        notify(window, 9);
                    }
                    notify(window, 1);
                } else if from == (*raw).list && code == 65534 {
                    notify(window, usize::MAX);
                }
                0
            }
            listbox::ACCEPT => {
                close(window, true);
                0
            }
            listbox::CANCEL => {
                close(window, false);
                0
            }
            0x201 | 0x203 => {
                if window_record(window).unwrap().style & 0x08000000 != 0 {
                    return 0;
                }
                let (item, button) = rectangles(window);
                let x = i32::from(lp as i16);
                let y = i32::from((lp >> 16) as i16);
                let edit = (*raw).edit;
                if edit != 0 {
                    SetFocus(edit);
                } else {
                    SetFocus(window);
                }
                if edit == 0
                    || x >= button.left && x < button.right && y >= button.top && y < button.bottom
                {
                    if (*raw).dropped {
                        close(window, true);
                    } else {
                        open(window);
                    }
                } else if x >= item.left && y >= item.top {
                    SetFocus(edit);
                }
                0
            }
            0xc | 0xd | 0xe => {
                let edit = (*raw).edit;
                if edit != 0 {
                    if message == 0xc {
                        set_edit(window, lp as *const u16)
                    } else {
                        SendMessageW(edit, message, wp, lp)
                    }
                } else {
                    let list = (*raw).list;
                    let Ok(value) = item_text(list, selected(window)) else {
                        return 0;
                    };
                    if message == 0xe {
                        return value.len().saturating_sub(1) as isize;
                    }
                    if message == 0xc {
                        return 0;
                    }
                    if wp == 0 || lp == 0 {
                        return 0;
                    }
                    let count = min(wp - 1, value.len() - 1);
                    ptr::copy(value.as_ptr(), lp as *mut u16, count);
                    (lp as *mut u16).add(count).write(0);
                    count as isize
                }
            }
            0x140 => {
                let edit = (*raw).edit;
                if edit == 0 {
                    -1
                } else {
                    SendMessageW(edit, 0xb0, wp, lp)
                }
            }
            0x141 => {
                if (*raw).edit != 0 {
                    SendMessageW((*raw).edit, 0xc5, wp, 0);
                }
                1
            }
            0x142 => {
                if (*raw).edit == 0 {
                    -1
                } else {
                    SendMessageW(
                        (*raw).edit,
                        0xb1,
                        (lp as u16 as i16 as isize) as usize,
                        (lp >> 16) as u16 as i16 as isize,
                    );
                    1
                }
            }
            0x143 | 0x14a | 0x144 | 0x14b | 0x148 | 0x149 | 0x146 | 0x14c | 0x14d | 0x158
            | 0x150 | 0x151 | 0x15b | 0x15c => {
                let list = (*raw).list;
                let mapped = match message {
                    0x143 => 0x180,
                    0x14a => 0x181,
                    0x144 => 0x182,
                    0x14b => 0x184,
                    0x148 => 0x189,
                    0x149 => 0x18a,
                    0x146 => 0x18b,
                    0x14c => 0x18f,
                    0x14d => 0x18c,
                    0x158 => 0x1a2,
                    0x150 => 0x199,
                    0x151 => 0x19a,
                    0x15b => 0x18e,
                    _ => 0x197,
                };
                let was_selected = message == 0x144 && selected(window) == wp as isize;
                let result = SendMessageW(list, mapped, wp, lp);
                if message == 0x14b {
                    set_edit(window, wide::<1>("\0").as_ptr());
                }
                if was_selected && result >= 0 {
                    set_edit(window, wide::<1>("\0").as_ptr());
                }
                if message == 0x14d && result >= 0 {
                    select(window, result);
                }
                result
            }
            0x147 => selected(window),
            0x14e => select(window, wp as isize),
            0x14f => {
                if wp != 0 {
                    open(window);
                } else {
                    close(window, true);
                }
                0
            }
            0x157 => isize::from((*raw).dropped),
            0x152 => {
                if lp == 0 {
                    return 0;
                }
                let mut rect = Rect::default();
                GetWindowRect(window, &mut rect);
                rect.bottom += (*raw).drop_height;
                (lp as *mut Rect).write(rect);
                1
            }
            0x153 => {
                if !(1..=8192).contains(&(lp as i32)) {
                    return -1;
                }
                if wp as i32 == -1 {
                    (*raw).selection_height = Some(lp as i32);
                    layout(window);
                    0
                } else {
                    SendMessageW((*raw).list, 0x1a0, wp, lp)
                }
            }
            0x154 => {
                if wp == usize::MAX {
                    ((*raw).height - 6) as isize
                } else {
                    SendMessageW((*raw).list, 0x1a1, wp, lp)
                }
            }
            0x15f => {
                let mut rect = Rect::default();
                GetWindowRect(window, &mut rect);
                max(rect.right - rect.left, (*raw).drop_width) as isize
            }
            0x160 => {
                (*raw).drop_width = wp.min(8192) as i32;
                wp as isize
            }
            0x164 => GetComboBoxInfo(window, lp as *mut ComboBoxInfo) as isize,
            0x300..=0x304 => {
                if (*raw).edit != 0 {
                    SendMessageW((*raw).edit, message, wp, lp)
                } else {
                    0
                }
            }
            _ => DefWindowProcW(window, message, wp, lp),
        }
    }
}
