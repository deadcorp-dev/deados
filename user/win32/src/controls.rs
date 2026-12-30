//! Standard USER controls shared by imported applications. Each control has
//! its own HWND, text/font/state, focus, capture and parent notifications.
use crate::*;

/// A temporary client DC for control layout outside WM_PAINT. Font selection
/// belongs to the acquired DC and is released on every return path.
pub(crate) struct FontDc {
    window: Handle,
    pub handle: Handle,
}
impl FontDc {
    pub unsafe fn new(window: Handle) -> Option<Self> {
        let record = unsafe { window_record(window) }?;
        let handle = unsafe { GetDC(window) };
        if handle == 0 {
            return None;
        }
        let context = Self { window, handle };
        if record.font != 0 && unsafe { SelectObject(handle, record.font) } == 0 {
            return None;
        }
        Some(context)
    }
}
impl Drop for FontDc {
    fn drop(&mut self) {
        unsafe { ReleaseDC(self.window, self.handle) };
    }
}

static BUTTON: [u16; 7] = wide("Button\0");
static STATIC: [u16; 7] = wide("Static\0");
static EDIT: [u16; 5] = wide("Edit\0");
static COMBO: [u16; 9] = wide("ComboBox\0");
static LIST: [u16; 8] = wide("ListBox\0");
static COMBO_LIST: [u16; 10] = wide("ComboLBox\0");
pub(crate) unsafe fn register_builtin(name: *const u16) {
    if name as usize <= 65535 {
        return;
    }
    if unsafe { equal(name, wide::<8>("SysLink\0").as_ptr()) } {
        unsafe { crate::classic::register(0x8000) };
        return;
    }
    let (class, procedure) = if unsafe { equal(name, BUTTON.as_ptr()) } {
        (BUTTON.as_ptr(), button as WindowProc)
    } else if unsafe { equal(name, STATIC.as_ptr()) } {
        (STATIC.as_ptr(), label as WindowProc)
    } else if unsafe { equal(name, EDIT.as_ptr()) } {
        (EDIT.as_ptr(), crate::edit::procedure as WindowProc)
    } else if unsafe { equal(name, COMBO.as_ptr()) } {
        (COMBO.as_ptr(), crate::combo::procedure as WindowProc)
    } else if unsafe { equal(name, LIST.as_ptr()) } {
        (LIST.as_ptr(), crate::listbox::procedure as WindowProc)
    } else if unsafe { equal(name, COMBO_LIST.as_ptr()) } {
        (COMBO_LIST.as_ptr(), crate::listbox::procedure as WindowProc)
    } else {
        return;
    };
    for index in 0..crate::CLASS_CAPACITY {
        let existing = unsafe { (&raw const CLASSES).cast::<Class>().add(index).read() };
        if existing.procedure.is_some() && unsafe { equal(existing.name.as_ptr(), class) } {
            return;
        }
    }
    unsafe {
        RegisterClassExW(&WindowClass {
            size: core::mem::size_of::<WindowClass>() as u32,
            style: if class == STATIC.as_ptr() { 0 } else { 8 },
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: if [
                EDIT.as_ptr(),
                COMBO.as_ptr(),
                LIST.as_ptr(),
                COMBO_LIST.as_ptr(),
            ]
            .contains(&class)
            {
                8
            } else {
                0
            },
            instance: GetModuleHandleW(core::ptr::null()),
            icon: 0,
            cursor: 0,
            background: GetSysColorBrush(15),
            menu_name: core::ptr::null(),
            class_name: class,
            small_icon: 0,
        });
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendMessageW(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    let Some(proc) = (unsafe { procedure(window) }) else {
        unsafe { SetLastError(6) };
        return 0;
    };
    if matches!(message, 0x0c | 0x0d) && unsafe { ansi_window(window) } {
        return unsafe { dialog_items::wide_caption(proc, window, message, wparam, lparam) };
    }
    unsafe { proc(window, message, wparam, lparam) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowTextW(window: Handle, output: *mut u16, count: i32) -> i32 {
    if count <= 0 {
        return 0;
    }
    if unsafe { window_record(window) }.is_some() {
        return unsafe { SendMessageW(window, 0x0d, count as usize, output as isize) } as i32;
    }
    let Some(info) = crate::window_query::query(window) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    if output.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let length = info
        .title
        .iter()
        .position(|u| *u == 0)
        .unwrap_or(info.title.len())
        .min(count as usize - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(info.title.as_ptr(), output, length);
        output.add(length).write(0);
    }
    length as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowTextLengthW(window: Handle) -> i32 {
    if unsafe { window_record(window) }.is_some() {
        return unsafe { SendMessageW(window, 0x0e, 0, 0) } as i32;
    }
    crate::window_query::query(window).map_or_else(
        || {
            unsafe { SetLastError(1400) };
            0
        },
        |info| {
            info.title
                .iter()
                .position(|u| *u == 0)
                .unwrap_or(info.title.len()) as i32
        },
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowTextW(window: Handle, text: *const u16) -> i32 {
    (unsafe { SendMessageW(window, 0x0c, 0, text as isize) }) as i32
}
pub(crate) unsafe fn text_message(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    let Some(record) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(6) };
        return 0;
    };
    match message {
        0x0e => record.text_len as isize,
        0x0d => {
            if wparam == 0 {
                return 0;
            }
            if lparam == 0 {
                unsafe { SetLastError(87) };
                return 0;
            }
            let count = record.text_len.min(wparam - 1);
            unsafe {
                core::ptr::copy_nonoverlapping(record.text.as_ptr(), lparam as *mut u16, count);
                (lparam as *mut u16).add(count).write(0);
            }
            count as isize
        }
        0x0c => {
            let text = lparam as *const u16;
            let length = unsafe { crate::length(text) };
            if length >= record.text.len() {
                unsafe { SetLastError(8) };
                return 0;
            }
            if record.style & WS_CAPTION == WS_CAPTION
                && native(abi::SET_TITLE, window as u64, text as u64, length as u64) == u64::MAX
            {
                unsafe { SetLastError(8) };
                return 0;
            }
            unsafe {
                change_window(window, |item| {
                    item.text.fill(0);
                    item.text_len = length;
                    if length != 0 {
                        core::ptr::copy_nonoverlapping(text, item.text.as_mut_ptr(), length);
                    }
                });
                InvalidateRect(window, core::ptr::null(), 1);
            }
            1
        }
        _ => 0,
    }
}
unsafe fn paint_base(_window: Handle, dc: Handle, record: Window) {
    unsafe {
        if record.font != 0 {
            SelectObject(dc, record.font);
        }
        SetBkMode(dc, 1);
    }
}
fn inset(r: Rect, n: i32) -> Rect {
    Rect {
        left: r.left + n,
        top: r.top + n,
        right: r.right - n,
        bottom: r.bottom - n,
    }
}
unsafe fn fill(dc: Handle, r: Rect, index: i32) {
    unsafe {
        FillRect(dc, &r, GetSysColorBrush(index));
    }
}
pub(crate) unsafe fn edge(dc: Handle, r: Rect, light: i32, dark: i32) -> Rect {
    unsafe {
        fill(
            dc,
            Rect {
                right: r.left + 1,
                bottom: r.bottom - 1,
                ..r
            },
            light,
        );
        fill(
            dc,
            Rect {
                bottom: r.top + 1,
                ..r
            },
            light,
        );
        fill(
            dc,
            Rect {
                left: r.right - 1,
                ..r
            },
            dark,
        );
        fill(
            dc,
            Rect {
                top: r.bottom - 1,
                ..r
            },
            dark,
        );
    }
    inset(r, 1)
}
pub(crate) fn display_text(text: &[u16], no_prefix: bool, out: &mut [u16; 512]) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < text.len() && count < out.len() {
        if !no_prefix && text[index] == 38 {
            index += 1;
            if index == text.len() {
                break;
            }
        }
        out[count] = text[index];
        count += 1;
        index += 1;
    }
    count
}
pub(crate) unsafe fn control_font(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> Option<isize> {
    if message == 0x30 {
        unsafe {
            change_window(window, |item| item.font = wparam);
            if lparam != 0 {
                InvalidateRect(window, core::ptr::null(), 1);
            }
        }
        Some(0)
    } else if message == 0x31 {
        Some(unsafe { window_record(window) }.map_or(0, |item| item.font as isize))
    } else {
        None
    }
}
unsafe extern "system" fn label(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if let Some(result) = unsafe { control_font(window, message, wparam, lparam) } {
        return result;
    }
    let Some(record) = (unsafe { window_record(window) }) else {
        return 0;
    };
    match message {
        0x81 => 1,
        0x84 => {
            if record.style & 0x100 == 0 {
                -1
            } else {
                1
            }
        }
        0x87 => 0x100,
        0x0f => {
            unsafe {
                let mut paint = PaintStruct::new();
                let dc = BeginPaint(window, &mut paint);
                if dc == 0 {
                    return 0;
                }
                paint_base(window, dc, record);
                let mut rect = Rect::default();
                GetClientRect(window, &mut rect);
                let brush = SendMessageW(record.parent, 0x138, dc, window as isize) as Handle;
                FillRect(
                    dc,
                    &rect,
                    if brush == 0 {
                        GetSysColorBrush(15)
                    } else {
                        brush
                    },
                );
                // SS_LEFT, SS_CENTER and SS_RIGHT wrap at word boundaries.
                // Ellipsis styles and SS_SIMPLE keep a single line.
                let kind = record.style & 0x1f;
                let layout = match kind {
                    0..=2 if record.style & 0xc000 == 0 => 0x10 | kind,
                    0x0c => 0, // SS_LEFTNOWORDWRAP still honors explicit newlines
                    _ => 0x20 | (record.style & 3),
                };
                DrawTextW(
                    dc,
                    record.text.as_ptr(),
                    record.text_len as i32,
                    &mut rect,
                    layout | if record.style & 0x80 != 0 { 0x800 } else { 0 },
                );
                EndPaint(window, &paint);
            }
            0
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
unsafe fn check_auto_radio(window: Handle, parent: Handle) {
    // WS_GROUP boundaries follow sibling order, regardless of control IDs.
    let mut ids = [0u32; abi::WINDOW_CAPACITY];
    if native(abi::ENUM_WINDOWS, ids.as_mut_ptr() as u64, ids.len() as u64, parent as u64) != 1 {
        return;
    }
    let mut start = 0;
    let mut found = false;
    let mut end = ids.len();
    for (index, &id) in ids.iter().enumerate() {
        if id == 0 {
            end = index;
            break;
        }
        let Some(w) = (unsafe { window_record(id as Handle) }) else { continue };
        if w.parent != parent {
            continue;
        }
        if w.style & 0x20000 != 0 {
            if found {
                end = index;
                break;
            }
            start = index;
        }
        found |= w.id == window;
    }
    if !found {
        return;
    }
    for &id in &ids[start..end] {
        let Some(w) = (unsafe { window_record(id as Handle) }) else { continue };
        let class = unsafe { (&raw const CLASSES).cast::<Class>().add(w.class_index) };
        if w.parent == parent && w.style & 0xf == 9
            && unsafe { equal((*class).name.as_ptr(), BUTTON.as_ptr()) } {
            unsafe { SendMessageW(w.id, 0xf1, usize::from(w.id == window), 0) };
        }
    }
}
unsafe fn clicked(window: Handle, _record: Window) {
    let Some(record) = (unsafe { window_record(window) }) else {
        return;
    };
    if record.style & 0x08000000 == 0 && record.parent != 0 {
        unsafe {
            if record.style & 0xf == 9 {
                check_auto_radio(window, record.parent);
            } else if matches!(record.style & 0xf, 3 | 6) {
                let states = if record.style & 0xf == 6 { 3 } else { 2 };
                change_window(window, |item| {
                    let next = ((item.state >> 8 & 3) + 1) % states;
                    item.state = (item.state & !0x300) | (next << 8);
                });
                if let Some(record) = window_record(window) {
                    paint_button(window, record);
                }
            }
            SendMessageW(
                record.parent,
                0x111,
                record.control_id & 0xffff,
                window as isize,
            );
        }
    }
}
unsafe fn paint_radio(dc: Handle, top: i32, record: Window) {
    unsafe {
        // BS_RADIOBUTTON leaves group selection to the owner.
        let disabled = record.style & 0x08000000 != 0;
        let face = if disabled || record.state & 1 != 0 {
            15
        } else {
            5
        };
        for (y, inset) in [4, 2, 1, 1, 0, 0, 0, 0, 0, 1, 1, 2, 4]
            .into_iter()
            .enumerate()
        {
            let row = |left, right| Rect {
                left,
                right,
                top: top + y as i32,
                bottom: top + y as i32 + 1,
            };
            fill(dc, row(inset, 13 - inset), if y < 7 { 16 } else { 20 });
            if (2..=10).contains(&y) {
                let inner = [5, 3, 3, 2, 2, 2, 3, 3, 5][y - 2];
                fill(dc, row(inner, 13 - inner), face);
            }
            if record.state & 0x100 != 0 && (4..=8).contains(&y) {
                let dot = if y == 4 || y == 8 { 5 } else { 4 };
                fill(dc, row(dot, 13 - dot), if disabled { 17 } else { 18 });
            }
        }
    }
}

unsafe fn paint_check(dc: Handle, top: i32, record: Window) {
    unsafe {
        let box_rect = Rect {
            left: 0,
            top,
            right: 13,
            bottom: top + 13,
        };
        let inner = edge(dc, box_rect, 16, 20);
        let inner = edge(dc, inner, 21, 22);
        fill(
            dc,
            inner,
            if record.state & 1 != 0 || record.style & 0x08000000 != 0 {
                15
            } else {
                5
            },
        );
        if record.state & 0x200 != 0 {
            fill(
                dc,
                Rect {
                    left: 3,
                    top: top + 3,
                    right: 10,
                    bottom: top + 10,
                },
                17,
            );
        } else if record.state & 0x100 != 0 {
            for (x, y) in [(3, 6), (4, 7), (5, 8), (6, 7), (7, 6), (8, 5), (9, 4)] {
                fill(
                    dc,
                    Rect {
                        left: x,
                        top: top + y,
                        right: x + 1,
                        bottom: top + y + 2,
                    },
                    if record.style & 0x08000000 != 0 {
                        17
                    } else {
                        18
                    },
                );
            }
        }
    }
}

unsafe fn paint_button(window: Handle, record: Window) {
    unsafe {
        let mut paint = PaintStruct::new();
        let dc = crate::update::redraw_control(window, &mut paint);
        if dc == 0 {
            return;
        }
        paint_base(window, dc, record);
        SetTextColor(
            dc,
            GetSysColor(if record.style & 0x08000000 != 0 {
                17
            } else {
                18
            }),
        );
        SetBkColor(dc, GetSysColor(15));
        let mut rect = Rect::default();
        GetClientRect(window, &mut rect);
        if record.style & 0xf == 0xb {
            // BS_OWNERDRAW: the parent owns the entire presentation, but USER
            // still owns capture, focus, disabled state and BN_CLICKED.
            let item = deados_bindings::DrawItem {
                control_type: 4, // ODT_BUTTON
                control_id: record.control_id as u32,
                item_id: 0,
                action: 1, // ODA_DRAWENTIRE
                state: u32::from(record.state & 1 != 0)
                    | if record.style & 0x08000000 != 0 { 4 } else { 0 }
                    | if GetFocus() == window { 0x10 } else { 0 },
                window: window as deados_bindings::Handle,
                dc: dc as deados_bindings::Handle,
                rect: deados_bindings::Rect {
                    left: rect.left,
                    top: rect.top,
                    right: rect.right,
                    bottom: rect.bottom,
                },
                data: 0,
            };
            SendMessageW(
                record.parent,
                0x2b,
                record.control_id,
                (&raw const item) as isize,
            );
            if window_record(window).is_some() {
                EndPaint(window, &paint);
            }
            return;
        }
        fill(dc, rect, 15);
        if record.style & 0xf == 7 {
            let mut text = [0; 512];
            let count = display_text(&record.text[..record.text_len], false, &mut text);
            let mut size = Size::default();
            GetTextExtentPoint32W(dc, text.as_ptr(), count as i32, &mut size);
            let frame = Rect {
                top: size.height / 2,
                ..rect
            };
            let inner = edge(dc, frame, 16, 20);
            edge(dc, inner, 20, 16);
            let caption = Rect {
                left: 8,
                top: 0,
                right: (12 + size.width).min(rect.right),
                bottom: size.height,
            };
            fill(dc, caption, 15);
            let mut label = Rect {
                left: 10,
                ..caption
            };
            DrawTextW(dc, text.as_ptr(), count as i32, &mut label, 0x820);
            EndPaint(window, &paint);
            return;
        }
        if matches!(record.style & 0xf, 2..=6 | 9) {
            let top = ((rect.bottom - 13) / 2).max(0);
            if matches!(record.style & 0xf, 4 | 9) {
                paint_radio(dc, top, record);
            } else {
                paint_check(dc, top, record);
            }
            let mut text = [0; 512];
            let count = display_text(&record.text[..record.text_len], false, &mut text);
            let mut size = Size::default();
            GetTextExtentPoint32W(dc, text.as_ptr(), count as i32, &mut size);
            let y = (rect.bottom - size.height) / 2;
            let mut label = Rect {
                left: 17,
                top: y,
                right: rect.right,
                bottom: y + size.height,
            };
            DrawTextW(
                dc,
                record.text.as_ptr(),
                record.text_len as i32,
                &mut label,
                0x20,
            );
            if GetFocus() == window {
                let focus = Rect {
                    left: 16,
                    top: y - 1,
                    right: (18 + size.width).min(rect.right),
                    bottom: y + size.height + 1,
                };
                native(abi::FOCUS_RECT, dc as u64, &focus as *const _ as u64, 0);
            }
            EndPaint(window, &paint);
            return;
        }
        let default = matches!(record.style & 0xf, 1 | 15);
        let pressed = record.state & 1 != 0;
        if geometry::modern() {
            let border = if default && record.style & 0x08000000 == 0 { 13 } else { 16 };
            let face = edge(dc, rect, border, border);
            fill(dc, face, if pressed { 12 } else { 22 });
        } else {
            let mut face = rect;
            if default {
                face = edge(dc, face, 6, 6);
            }
            if pressed {
                face = edge(dc, face, 16, 20);
                edge(dc, face, 21, 22);
            } else {
                face = edge(dc, face, 20, 21);
                edge(dc, face, 22, 16);
            }
        }
        let mut text = [0; 512];
        let count = display_text(&record.text[..record.text_len], false, &mut text);
        let mut size = Size::default();
        GetTextExtentPoint32W(dc, text.as_ptr(), count as i32, &mut size);
        let offset = i32::from(pressed);
        let mut label = Rect {
            left: offset,
            top: offset,
            right: rect.right + offset,
            bottom: rect.bottom + offset,
        };
        if matches!(record.style & 0xf, 14 | 15) {
            label.left += 12;
            label.top += 7;
            label.right -= 8;
            let text = &record.text[..record.text_len];
            let title = text.iter().position(|&c| c == 10).unwrap_or(text.len());
            DrawTextW(dc, text.as_ptr(), title as i32, &mut label, 0x8020);
            if let Some(slot) = note_slot(window) {
                let note = slot.read();
                label.top += size.height + 5;
                let body = if note.len != 0 {
                    &note.text[..note.len]
                } else {
                    text.get(title + 1..).unwrap_or_default()
                };
                draw_note(dc, label, body);
            }
        } else {
            DrawTextW(
                dc,
                record.text.as_ptr(),
                record.text_len as i32,
                &mut label,
                0x20 | 1 | 4,
            );
        }
        if GetFocus() == window {
            let focus = inset(rect, 4);
            native(abi::FOCUS_RECT, dc as u64, &focus as *const Rect as u64, 0);
        }
        EndPaint(window, &paint);
    }
}
unsafe fn inside(window: Handle, lparam: isize) -> bool {
    let mut rect = Rect::default();
    unsafe {
        GetClientRect(window, &mut rect);
    }
    let (x, y) = (i32::from(lparam as i16), i32::from((lparam >> 16) as i16));
    x >= 0 && y >= 0 && x < rect.right && y < rect.bottom
}
unsafe extern "system" fn button(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if let Some(result) = unsafe { control_font(window, message, wparam, lparam) } {
        return result;
    }
    let Some(record) = (unsafe { window_record(window) }) else {
        return 0;
    };
    if record.style & 0xf == 7 {
        return match message {
            0x81 => 1,
            0x84 => -1,
            0x87 => 0x100,
            0x0f => {
                unsafe { paint_button(window, record) };
                0
            }
            0x14 => 1,
            0x100 | 0x102 | 0x200..=0x209 => 0,
            _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        };
    }
    match message {
        0x81 => {
            if !matches!(record.style & 0xf, 0..=6 | 9 | 11 | 14 | 15) {
                unsafe { SetLastError(50) };
                0
            } else {
                1
            }
        }
        0x1609..=0x160b if matches!(record.style & 0xf, 14 | 15) => unsafe {
            command_note(window, message, wparam, lparam)
        },
        0x87 => {
            0x2000
                | match record.style & 0xf {
                    0 | 14 => 0x20,
                    1 | 15 => 0x10,
                    4 | 9 => 0x40,
                    _ => 0,
                }
        }
        0x0f => {
            unsafe { paint_button(window, record) };
            0
        }
        7 | 8 | 0xa => {
            unsafe {
                if message == 8 || message == 0xa && wparam == 0 {
                    change_window(window, |item| item.state &= 0x300);
                    if GetCapture() == window {
                        ReleaseCapture();
                    }
                }
                InvalidateRect(window, core::ptr::null(), 1);
                if message == 7 && record.parent != 0 && GetFocus() == window {
                    SendMessageW(record.parent, 0x28, window, 1);
                }
                if matches!(message, 7 | 8) && record.style & 0x4000 != 0 && record.parent != 0 {
                    SendMessageW(
                        record.parent,
                        0x111,
                        (record.control_id & 0xffff) | ((if message == 7 { 6 } else { 7 }) << 16),
                        window as isize,
                    );
                }
            };
            0
        }
        0x201 | 0x203 => {
            if record.style & 0x08000000 == 0 {
                unsafe {
                    SetFocus(window);
                    if window_record(window).is_none() {
                        return 0;
                    }
                    SetCapture(window);
                    if window_record(window).is_none() {
                        return 0;
                    }
                    change_window(window, |item| item.state = (item.state & 0x300) | 3);
                    if let Some(record) = window_record(window) {
                        paint_button(window, record);
                    }
                }
            }
            0
        }
        0x200 => {
            if record.state & 2 != 0 && unsafe { GetCapture() == window } {
                let pressed = unsafe { inside(window, lparam) };
                unsafe {
                    change_window(window, |item| {
                        if pressed {
                            item.state |= 1;
                        } else {
                            item.state &= !1;
                        }
                    });
                }
                if (record.state & 1 != 0) != pressed {
                    unsafe {
                        if let Some(record) = window_record(window) {
                            paint_button(window, record);
                        }
                    }
                }
            }
            0
        }
        0x202 => {
            let notify = record.state & 2 != 0
                && unsafe { GetCapture() == window && inside(window, lparam) };
            unsafe {
                change_window(window, |item| item.state &= 0x300);
                if GetCapture() == window {
                    ReleaseCapture();
                }
                if let Some(record) = window_record(window) {
                    paint_button(window, record);
                }
                if notify {
                    clicked(window, record);
                }
            }
            0
        }
        0x100 if wparam == 32 => {
            if record.style & 0x08000000 == 0 {
                unsafe {
                    change_window(window, |item| item.state = (item.state & 0x300) | 5);
                    if let Some(record) = window_record(window) {
                        paint_button(window, record);
                    }
                }
            }
            0
        }
        0x101 if wparam == 32 => {
            unsafe {
                change_window(window, |item| item.state &= 0x300);
                if let Some(record) = window_record(window) {
                    paint_button(window, record);
                }
                if record.state & 4 != 0 {
                    clicked(window, record);
                }
            }
            0
        }
        0x1f | 0x215 => {
            unsafe {
                if message == 0x1f || GetCapture() != window {
                    change_window(window, |item| item.state &= 0x300);
                    if message == 0x1f && GetCapture() == window {
                        ReleaseCapture();
                    }
                    if let Some(record) = window_record(window) {
                        paint_button(window, record);
                    }
                }
            }
            0
        }
        0xf3 => {
            if wparam != 0 {
                unsafe {
                    change_window(window, |item| item.state |= 1);
                }
            } else {
                unsafe {
                    change_window(window, |item| item.state &= !1);
                }
            }
            unsafe {
                if let Some(record) = window_record(window) {
                    paint_button(window, record);
                }
            }
            0
        }
        0xf4 => {
            if matches!(wparam & 0xf, 0..=6 | 9 | 14 | 15) {
                unsafe {
                    change_window(window, |item| {
                        item.style = (item.style & !0xf) | (wparam as u32 & 0xf)
                    });
                    if lparam != 0 {
                        if let Some(record) = window_record(window) {
                            paint_button(window, record);
                        }
                    }
                }
            }
            0
        }
        0xf5 => {
            if record.style & 0x08000000 == 0 {
                unsafe {
                    SendMessageW(window, 0x201, 1, 0);
                    if procedure(window).is_some() {
                        SendMessageW(window, 0x202, 0, 0);
                    }
                }
            }
            0
        }
        0xf0 => {
            if record.style & 0xf >= 2 {
                (record.state >> 8 & 3) as isize
            } else {
                0
            }
        }
        0xf1 => {
            let limit = match record.style & 0xf {
                5 | 6 => 2,
                2..=4 | 9 => 1,
                _ => return 0,
            };
            if wparam <= limit {
                unsafe {
                    change_window(window, |item| {
                        item.state = (item.state & !0x300) | ((wparam as u32) << 8)
                    });
                    if let Some(record) = window_record(window) {
                        paint_button(window, record);
                    }
                }
            }
            0
        }
        0xf2 => {
            (record.state >> 8 & 3) as isize
                | (if record.state & 1 != 0 { 4 } else { 0 })
                | (if unsafe { GetFocus() == window } {
                    8
                } else {
                    0
                })
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

// The window slot's owning thread is the only reader or writer.
#[derive(Copy, Clone)]
struct Note {
    text: [u16; 512],
    len: usize,
}
const EMPTY_NOTE: Note = Note {
    text: [0; 512],
    len: 0,
};
static mut NOTES: [Note; WINDOW_CAPACITY] = [EMPTY_NOTE; WINDOW_CAPACITY];
pub(crate) fn release_note(index: usize) {
    unsafe {
        (&raw mut NOTES).cast::<Note>().add(index).write(EMPTY_NOTE);
    }
}
fn note_slot(window: Handle) -> Option<*mut Note> {
    (0..WINDOW_CAPACITY)
        .find(|&i| local_slot(i) && local_window(i).id == window)
        .map(|i| unsafe { (&raw mut NOTES).cast::<Note>().add(i) })
}
unsafe fn command_note(window: Handle, msg: u32, w: usize, l: isize) -> isize {
    let Some(slot) = note_slot(window) else {
        return 0;
    };
    unsafe {
        if msg == 0x1609 {
            let mut note = EMPTY_NOTE;
            if l != 0 {
                let Some(text) = process::units(l as *const u16, 511) else {
                    SetLastError(122);
                    return 0;
                };
                note.text[..text.len()].copy_from_slice(text);
                note.len = text.len();
            }
            slot.write(note);
            InvalidateRect(window, core::ptr::null(), 1);
            return 1;
        }
        let note = slot.read();
        if msg == 0x160b {
            return note.len as isize;
        }
        if w == 0 || l == 0 {
            SetLastError(87);
            return 0;
        }
        let capacity = w as *mut u32;
        if capacity.read_unaligned() as usize <= note.len {
            capacity.write_unaligned(note.len as u32 + 1);
            SetLastError(122);
            return 0;
        }
        core::ptr::copy_nonoverlapping(note.text.as_ptr(), l as *mut u16, note.len + 1);
        1
    }
}

unsafe fn draw_note(dc: Handle, mut rect: Rect, text: &[u16]) {
    let mut extent = Size::default();
    for mut line in text.split(|c| *c == 10) {
        while !line.is_empty() && rect.top < rect.bottom {
            let mut n = line.len();
            while n > 0 {
                if unsafe { GetTextExtentPoint32W(dc, line.as_ptr(), n as i32, &mut extent) } == 0 {
                    return;
                }
                if extent.width <= rect.right - rect.left {
                    break;
                }
                let Some(space) = line[..n].iter().rposition(|&c| c == 32) else {
                    break;
                };
                n = space;
            }
            if n > 0 {
                unsafe {
                    DrawTextW(dc, line.as_ptr(), n as i32, &mut rect, 0x8820);
                }
            }
            rect.top += extent.height.max(1);
            line = line.get(n + 1..).unwrap_or_default();
        }
    }
}
