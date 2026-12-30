//! Win32 modal and modeless dialogs over standard HWND controls and the application DLGPROC.
use crate::template::{Template, Value};
use crate::*;
use core::{ffi::c_void, ptr};
const DWLP_DLGPROC: i32 = size_of::<isize>() as i32;
const DLGWINDOWEXTRA: usize = 30;
static CLASS: [u16; 7] = wide("#32770\0");
static BUTTON: [u16; 7] = wide("Button\0");
static STATIC: [u16; 7] = wide("Static\0");
static EDIT: [u16; 5] = wide("Edit\0");
static COMBO: [u16; 9] = wide("ComboBox\0");
static LIST: [u16; 8] = wide("ListBox\0");
static EMPTY: [u16; 1] = [0];
#[derive(Clone, Copy)]
struct Dialog {
    used: bool,
    modeless: bool,
    units: (i32, i32),
    window: Handle,
    procedure: Option<WindowProc>,
    done: bool,
    result: isize,
    default_id: u32,
    font: Handle,
}
impl Dialog {
    const EMPTY: Self = Self {
        used: false,
        modeless: false,
        units: (0, 0),
        window: 0,
        procedure: None,
        done: false,
        result: 0,
        default_id: 0,
        font: 0,
    };
}
static mut DIALOGS: [Dialog; 8] = [Dialog::EMPTY; 8];
unsafe fn state(index: usize) -> Dialog {
    unsafe { (&raw const DIALOGS).cast::<Dialog>().add(index).read() }
}
unsafe fn change(index: usize, f: impl FnOnce(&mut Dialog)) {
    unsafe {
        f(&mut *(&raw mut DIALOGS).cast::<Dialog>().add(index));
    }
}
unsafe fn find(window: Handle) -> Option<usize> {
    (0..8).find(|index| {
        let state = unsafe { state(*index) };
        state.used && state.window == window && window != 0
    })
}
unsafe fn register() {
    for index in 0..crate::CLASS_CAPACITY {
        let c = unsafe { (&raw const CLASSES).cast::<Class>().add(index).read() };
        if c.procedure.is_some() && unsafe { equal(c.name.as_ptr(), CLASS.as_ptr()) } {
            return;
        }
    }
    unsafe {
        RegisterClassExW(&WindowClass {
            size: core::mem::size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: DLGWINDOWEXTRA as i32,
            instance: GetModuleHandleW(ptr::null()),
            icon: 0,
            cursor: 0,
            background: GetSysColorBrush(15),
            menu_name: ptr::null(),
            class_name: CLASS.as_ptr(),
            small_icon: 0,
        });
    }
}
fn text(value: Value) -> Result<*const u16, u32> {
    match value {
        Value::Empty => Ok(EMPTY.as_ptr()),
        Value::Text(p) => Ok(p),
        _ => Err(50),
    }
}
fn class(value: Value) -> Result<*const u16, u32> {
    match value {
        Value::Ordinal(0x80) => Ok(BUTTON.as_ptr()),
        Value::Ordinal(0x81) => Ok(EDIT.as_ptr()),
        Value::Ordinal(0x82) => Ok(STATIC.as_ptr()),
        Value::Ordinal(0x83) => Ok(LIST.as_ptr()),
        Value::Ordinal(0x85) => Ok(COMBO.as_ptr()),
        Value::Text(p) => Ok(p),
        _ => Err(1407),
    }
}
fn scale(value: i16, base: i32, divisor: i32) -> Result<i32, u32> {
    let value = i64::from(value) * i64::from(base);
    let half = i64::from(divisor) / 2;
    i32::try_from(if value < 0 {
        (value - half) / i64::from(divisor)
    } else {
        (value + half) / i64::from(divisor)
    })
    .map_err(|_| 87)
}
unsafe fn children(window: Handle, tab_only: bool) -> ([Handle; WINDOW_CAPACITY], usize) {
    let mut list = [0; WINDOW_CAPACITY];
    let mut count = 0;
    for index in 0..WINDOW_CAPACITY {
        let w = crate::local_window(index);
        if w.id != 0
            && w.parent == window
            && w.style & 0x40000000 != 0
            && w.style & 0x10000000 != 0
            && w.style & 0x08000000 == 0
            && (!tab_only || w.style & 0x10000 != 0)
        {
            list[count] = w.id;
            count += 1;
        }
    }
    (list, count)
}
unsafe fn tab_root(dialog: Handle, mut child: Handle) -> Handle {
    while let Some(record) = unsafe { window_record(child) } {
        if record.parent == dialog {
            return child;
        }
        child = record.parent;
    }
    0
}
unsafe fn contains_focus(window: Handle, mut focus: Handle) -> bool {
    while focus != 0 {
        if focus == window {
            return true;
        }
        let Some(record) = (unsafe { window_record(focus) }) else {
            break;
        };
        focus = record.parent;
    }
    false
}
fn mnemonic(text: &[u16], key: u16) -> bool {
    fn fold(unit: u16) -> u16 {
        if (65..=90).contains(&unit) {
            unit + 32
        } else {
            unit
        }
    }
    let mut index = 0;
    while index + 1 < text.len() {
        if text[index] == b'&' as u16 {
            index += 1;
            if text[index] != b'&' as u16 && fold(text[index]) == fold(key) {
                return true;
            }
        }
        index += 1;
    }
    false
}
unsafe fn activate_mnemonic(dialog: Handle, key: u16) -> bool {
    let (list, count) = unsafe { children(dialog, false) };
    let mut matches = [0; WINDOW_CAPACITY];
    let mut matched = 0;
    for (index, child) in list[..count].iter().enumerate() {
        let Some(record) = (unsafe { window_record(*child) }) else {
            continue;
        };
        let code = unsafe { SendMessageW(*child, 0x87, 0, 0) };
        if code & (0x100 | 0x2000) == 0 || code & 0x100 != 0 && record.style & 0x80 != 0 {
            continue;
        }
        if mnemonic(&record.text[..record.text_len], key) {
            matches[matched] = index;
            matched += 1;
        }
    }
    if matched == 0 {
        return false;
    }
    let focus = unsafe { tab_root(dialog, GetFocus()) };
    let current = list[..count].iter().position(|id| *id == focus);
    let index = current
        .and_then(|at| matches[..matched].iter().copied().find(|i| *i > at))
        .unwrap_or(matches[0]);
    let child = list[index];
    let code = unsafe { SendMessageW(child, 0x87, 0, 0) };
    if code & 0x100 != 0 {
        if let Some(target) = (1..=count)
            .map(|offset| list[(index + offset) % count])
            .find(|id| unsafe { window_record(*id) }.is_some_and(|r| r.style & 0x10000 != 0))
        {
            unsafe {
                SendMessageW(dialog, 0x28, target, 1);
            }
        }
    } else {
        unsafe {
            SendMessageW(dialog, 0x28, child, 1);
            if matched == 1 {
                SendMessageW(child, 0xf5, 0, 0);
            }
        }
    }
    true
}
unsafe fn update_default(window: Handle, focus: Handle) {
    let Some(index) = (unsafe { find(window) }) else {
        return;
    };
    let dialog = unsafe { state(index) };
    let target = if focus != 0 && unsafe { SendMessageW(focus, 0x87, 0, 0) } & 0x30 != 0 {
        focus
    } else {
        unsafe { GetDlgItem(window, dialog.default_id as i32) }
    };
    let (list, count) = unsafe { children(window, false) };
    for child in &list[..count] {
        if unsafe { SendMessageW(*child, 0x87, 0, 0) } & 0x30 != 0 {
            unsafe {
                let base = match window_record(*child).map(|w| w.style & 0xf) {
                    Some(14 | 15) => 14,
                    _ => 0,
                };
                SendMessageW(*child, 0xf4, base + usize::from(*child == target), 1);
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EndDialog(window: Handle, result: isize) -> i32 {
    let Some(index) = (unsafe { find(window) }) else {
        unsafe { SetLastError(6) };
        return 0;
    };
    if unsafe { state(index).modeless } {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe {
        change(index, |state| {
            state.done = true;
            state.result = result;
        });
    }
    1
}
unsafe extern "system" fn procedure(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if message == 0x81 {
        if lparam == 0 {
            return 0;
        }
        let parameter = unsafe { (lparam as *const usize).read() };
        if !(1..=8).contains(&parameter) {
            return 0;
        }
        let index = parameter - 1;
        let current = unsafe { state(index) };
        if !current.used || current.window != 0 {
            return 0;
        }
        unsafe {
            change(index, |state| state.window = window);
            SetWindowLongPtrW(
                window,
                DWLP_DLGPROC,
                current.procedure.map_or(0, |p| p as usize as isize),
            );
        }
        return 1;
    }
    let Some(index) = (unsafe { find(window) }) else {
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    if message == WM_DESTROY {
        unsafe {
            change(index, |state| {
                if !state.done {
                    state.done = true;
                    state.result = 0;
                }
            });
        }
    }
    let current = unsafe { state(index) };
    let pointer = unsafe { GetWindowLongPtrW(window, DWLP_DLGPROC) };
    if pointer != 0 {
        let callback = unsafe { core::mem::transmute::<isize, WindowProc>(pointer) };
        unsafe { SetWindowLongPtrW(window, 0, 0) };
        let handled = unsafe { callback(window, message, wparam, lparam) };
        if handled != 0 {
            return if matches!(message, 0x110 | 0x135..=0x138 | 0x2e | 0x2f | 0x37 | 0x39) {
                handled
            } else {
                unsafe { GetWindowLongPtrW(window, 0) }
            };
        }
    }
    match message {
        0x30 => {
            unsafe {
                change_window(window, |record| record.font = wparam);
            }
            0
        }
        0x31 => current.font as isize,
        0x135..=0x138 => unsafe {
            SetTextColor(wparam, GetSysColor(18));
            SetBkColor(wparam, GetSysColor(15));
            GetSysColorBrush(15) as isize
        },
        0x28 => {
            let target = if lparam != 0 {
                wparam
            } else {
                let (list, count) = unsafe { children(window, true) };
                if count == 0 {
                    return 0;
                }
                let position = list[..count]
                    .iter()
                    .position(|id| *id == unsafe { tab_root(window, GetFocus()) })
                    .unwrap_or(count - 1);
                list[if wparam == 0 {
                    (position + 1) % count
                } else {
                    (position + count - 1) % count
                }]
            };
            unsafe {
                if !contains_focus(target, GetFocus()) {
                    SetFocus(target);
                    let focus = GetFocus();
                    if SendMessageW(focus, 0x87, 0, 0) & 8 != 0 {
                        SendMessageW(focus, 0xb1, 0, -1);
                    }
                }
                update_default(window, GetFocus());
            }
            0
        }
        0x400 => {
            if current.default_id == 0 {
                0
            } else {
                ((0x534bu32 << 16) | current.default_id) as isize
            }
        }
        0x401 => {
            unsafe {
                change(index, |state| state.default_id = wparam as u32);
                update_default(window, GetFocus());
            }
            1
        }
        WM_CLOSE => {
            unsafe {
                SendMessageW(window, 0x111, 2, GetDlgItem(window, 2) as isize);
                if current.modeless && find(window) == Some(index) {
                    DestroyWindow(window);
                } else if !current.modeless && !state(index).done {
                    EndDialog(window, 2);
                }
            }
            0
        }
        0x87 => 0,
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsDialogMessageW(window: Handle, message: *mut Message) -> i32 {
    if message.is_null() || unsafe { find(window) }.is_none() {
        return 0;
    }
    let msg = unsafe { message.read() };
    let mut target = msg.window as Handle;
    let mut related = target == window;
    while !related && target != 0 {
        let Some(record) = (unsafe { window_record(target) }) else {
            break;
        };
        target = record.parent;
        related = target == window;
    }
    if related && unsafe { crate::menu::bar::key(&msg) } {
        return 1;
    }
    if !related || !matches!(msg.message, 0x100 | 0x106) {
        return 0;
    }
    let code = unsafe {
        SendMessageW(
            msg.window as Handle,
            0x87,
            msg.wparam as usize,
            message as isize,
        )
    };
    if code & 4 != 0 {
        return 0;
    }
    if msg.message == 0x106 {
        return i32::from(unsafe { activate_mnemonic(window, msg.wparam as u16) });
    }
    match msg.wparam as u32 {
        9 if code & 2 == 0 => {
            unsafe {
                SendMessageW(window, 0x28, usize::from(GetKeyState(16) < 0), 0);
            }
            1
        }
        13 => {
            let focus = unsafe { GetFocus() };
            let button = if unsafe { SendMessageW(focus, 0x87, 0, 0) } & 0x30 != 0 {
                focus
            } else {
                let index = unsafe { find(window) }.unwrap();
                let id = unsafe { state(index).default_id };
                unsafe { GetDlgItem(window, if id == 0 { 1 } else { id as i32 }) }
            };
            if button != 0 {
                unsafe {
                    SendMessageW(button, 0xf5, 0, 0);
                }
            }
            1
        }
        27 => {
            unsafe {
                SendMessageW(window, 0x111, 2, GetDlgItem(window, 2) as isize);
            }
            1
        }
        // A modeless loop may dispatch unhandled messages without translation.
        // IsDialogMessage handles ordinary dialog keys itself.
        _ => unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            1
        },
    }
}
unsafe fn construct(
    instance: Handle,
    template: &Template,
    parent: Handle,
    index: usize,
) -> Result<Handle, u32> {
    let class_name = match template.class {
        Value::Empty | Value::Ordinal(0x8002) => CLASS.as_ptr(),
        Value::Text(name) => name,
        _ => return Err(50),
    };
    let custom = !unsafe { equal(class_name, CLASS.as_ptr()) };
    let font = if let Some(spec) = template.font {
        if spec.points == 0 {
            return Err(87);
        }
        let height = -((i32::from(spec.points) * 96 + 36) / 72);
        let font = unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                i32::from(spec.weight),
                u32::from(spec.italic),
                0,
                0,
                u32::from(spec.charset),
                0,
                0,
                0,
                0,
                spec.face,
            )
        };
        if font == 0 {
            return Err(unsafe { GetLastError() });
        }
        font
    } else {
        0
    };
    unsafe {
        change(index, |state| state.font = font);
    }
    let (horizontal, vertical) = dialog_units(font)?;
    unsafe { change(index, |s| s.units = (horizontal, vertical)) };
    let width = scale(template.rect[2], horizontal, 4)? + 2 * abi::FRAME_BORDER;
    let height = scale(template.rect[3], vertical, 8)?
        + 2 * abi::FRAME_BORDER
        + abi::CAPTION_HEIGHT
        + if matches!(template.menu, Value::Empty) {
            0
        } else {
            abi::MENU_BAR_HEIGHT
        };
    let mut x = scale(template.rect[0], horizontal, 4)?;
    let mut y = scale(template.rect[1], vertical, 8)?;
    if template.style & 0x800 != 0 {
        x = (unsafe { GetSystemMetrics(0) } - width) / 2;
        y = (unsafe { GetSystemMetrics(1) } - height) / 2;
    }
    let title = text(template.title)?;
    let menu = match template.menu {
        Value::Empty => 0,
        Value::Ordinal(id) => unsafe { LoadMenuW(instance, id as usize as *const u16) },
        Value::Text(name) => unsafe { LoadMenuW(instance, name) },
    };
    if !matches!(template.menu, Value::Empty) && menu == 0 {
        return Err(unsafe { GetLastError() });
    }
    let window = unsafe {
        CreateWindowExW(
            template.exstyle | 1 | 0x10000,
            class_name,
            title,
            template.style & !0x10000000,
            x,
            y,
            width,
            height,
            parent,
            menu,
            instance,
            if custom { ptr::null() } else { (index + 1) as *const c_void },
        )
    };
    if window == 0 {
        let error = unsafe { GetLastError() };
        if menu != 0 && unsafe { IsMenu(menu) } != 0 {
            unsafe {
                DestroyMenu(menu);
            }
        }
        return Err(error);
    }
    if custom {
        // A registered dialog class receives its own creation messages.
        // Install the dialog state before creating controls and WM_INITDIALOG.
        unsafe {
            if !window_record(window).is_some_and(|w| w.extra_bytes >= DLGWINDOWEXTRA) {
                DestroyWindow(window);
                return Err(87);
            }
            change(index, |s| s.window = window);
            let callback = state(index).procedure.map_or(0, |p| p as usize as isize);
            SetWindowLongPtrW(window, DWLP_DLGPROC, callback);
        }
    }
    let mut controls = [0; WINDOW_CAPACITY];
    for (slot, item) in controls.iter_mut().zip(&template.items[..template.count]) {
        let child = unsafe {
            CreateWindowExW(
                item.exstyle,
                class(item.class)?,
                text(item.text)?,
                item.style | 0x40000000,
                scale(item.rect[0], horizontal, 4)?,
                scale(item.rect[1], vertical, 8)?,
                scale(item.rect[2], horizontal, 4)?,
                scale(item.rect[3], vertical, 8)?,
                window,
                item.id as Handle,
                instance,
                ptr::null(),
            )
        };
        if child == 0 {
            return Err(unsafe { GetLastError() });
        }
        unsafe {
            SendMessageW(child, 0x30, font, 0);
        }
        *slot = child;
        if item.style & 0xf == 1 && unsafe { SendMessageW(child, 0x87, 0, 0) } & 0x2000 != 0 {
            unsafe {
                change(index, |state| {
                    if state.default_id == 0 {
                        state.default_id = item.id;
                    }
                });
            }
        }
    }
    // Creation stacks each new child above its siblings. Restore template
    // order before WM_INITDIALOG, including controls that start out hidden.
    for &child in controls[..template.count].iter().rev() {
        if native(abi::RAISE_CHILD, child as u64, 0, 0) != 1 {
            return Err(1400);
        }
    }
    unsafe {
        SendMessageW(window, 0x30, font, 0);
    }
    Ok(window)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DialogBoxIndirectParamA(
    instance: Handle,
    pointer: *const c_void,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
) -> isize {
    // The indirect ANSI entry point also takes a UTF-16 dialog template.
    unsafe { DialogBoxIndirectParamW(instance, pointer, parent, callback, parameter) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DialogBoxIndirectParamW(
    instance: Handle,
    pointer: *const c_void,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
) -> isize {
    unsafe { modal(instance, pointer, parent, callback, parameter, 65536) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DialogBoxParamW(
    instance: Handle,
    name: *const u16,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
) -> isize {
    let resource = unsafe { crate::FindResourceW(instance, name, 5usize as *const u16) };
    if resource == 0 {
        return -1;
    }
    let size = unsafe { crate::SizeofResource(instance, resource) } as usize;
    let data = unsafe { crate::LoadResource(instance, resource) };
    if data == 0 {
        return -1;
    }
    unsafe {
        modal(
            instance,
            data as *const c_void,
            parent,
            callback,
            parameter,
            size,
        )
    }
}

unsafe fn create(
    instance: Handle,
    pointer: *const c_void,
    parent: Handle,
    callback: Option<WindowProc>,
    limit: usize,
) -> Result<(usize, Handle, bool), isize> {
    if parent != 0 && unsafe { window_record(parent) }.is_none() {
        unsafe { SetLastError(6) };
        return Err(0);
    }
    let parsed = match unsafe { crate::template::parse(pointer, limit) } {
        Ok(t) => t,
        Err(_) => {
            unsafe { SetLastError(87) };
            return Err(-1);
        }
    };
    let Some(index) = (0..8).find(|index| !unsafe { state(*index) }.used) else {
        unsafe { SetLastError(8) };
        return Err(-1);
    };
    unsafe {
        register();
        change(index, |state| {
            *state = Dialog {
                used: true,
                procedure: callback,
                ..Dialog::EMPTY
            }
        });
    }
    let created = unsafe { construct(instance, &parsed, parent, index) };
    let window = match created {
        Ok(window) => window,
        Err(error) => {
            let current = unsafe { state(index) };
            unsafe {
                if current.window != 0 {
                    DestroyWindow(current.window);
                }
                if current.font != 0 {
                    DeleteObject(current.font);
                }
                change(index, |state| *state = Dialog::EMPTY);
                SetLastError(error);
            }
            return Err(-1);
        }
    };
    Ok((index, window, parsed.style & 0x10000000 != 0))
}

unsafe fn initialize(window: Handle, parameter: isize) -> Handle {
    let (tabs, count) = unsafe { children(window, true) };
    let first = if count == 0 { 0 } else { tabs[0] };
    let pointer = unsafe { GetWindowLongPtrW(window, DWLP_DLGPROC) };
    let automatic = if pointer != 0 {
        let callback = unsafe { core::mem::transmute::<isize, WindowProc>(pointer) };
        (unsafe { callback(window, 0x110, first, parameter) }) != 0
    } else {
        true
    };
    if automatic {
        // WM_INITDIALOG may disable, hide or destroy the first tab stop.
        // Select from the controls that are still eligible after that callback.
        let (tabs, count) = unsafe { children(window, true) };
        if count == 0 { 0 } else { tabs[0] }
    } else {
        unsafe { GetFocus() }
    }
}

unsafe fn modal(
    instance: Handle,
    pointer: *const c_void,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
    limit: usize,
) -> isize {
    let (index, window, _) = match unsafe { create(instance, pointer, parent, callback, limit) } {
        Ok(result) => result,
        Err(code) => return code,
    };
    let previous_focus = unsafe { GetFocus() };
    let owner_was_enabled = parent != 0 && unsafe { EnableWindow(parent, 0) } == 0;
    let chosen = unsafe { initialize(window, parameter) };
    let mut quit = None;
    if !unsafe { state(index) }.done {
        unsafe {
            if chosen != 0 {
                SetFocus(chosen);
            }
            // Native dialog initialization assigns focus before the first
            // show. A focus callback can itself end the modal operation.
            if !state(index).done {
                ShowWindow(window, SW_SHOW);
                update_default(window, GetFocus());
            }
        }
        while !unsafe { state(index) }.done {
            let mut message = Message::default();
            let got = unsafe { GetMessageW(&mut message, 0, 0, 0) };
            if got <= 0 {
                if got == 0 {
                    quit = Some(message.wparam as i32);
                }
                unsafe {
                    EndDialog(window, -1);
                }
                break;
            }
            if unsafe { IsDialogMessageW(window, &mut message) } == 0 {
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
    let final_state = unsafe { state(index) };
    unsafe {
        let foreground = GetForegroundWindow() == window;
        if window_record(window).is_some() {
            DestroyWindow(window);
        }
        if final_state.font != 0 {
            DeleteObject(final_state.font);
        }
        if owner_was_enabled && window_record(parent).is_some() {
            EnableWindow(parent, 1);
        }
        if foreground && parent != 0 && window_record(parent).is_some() {
            SetForegroundWindow(parent);
        }
        if previous_focus != 0 && window_record(previous_focus).is_some() {
            SetFocus(previous_focus);
        }
        change(index, |state| *state = Dialog::EMPTY);
        if let Some(code) = quit {
            PostQuitMessage(code);
        }
    }
    final_state.result
}

/// Called after final WM_NCDESTROY, including when a parent is torn down.
/// The modal loop owns its own slot until it has recovered the result.
pub(super) unsafe fn release_modeless(window: Handle) {
    if let Some(index) = unsafe { find(window) } {
        let d = unsafe { state(index) };
        if d.modeless {
            unsafe { change(index, |s| *s = Dialog::EMPTY) };
            if d.font != 0 {
                unsafe { DeleteObject(d.font) };
            }
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDialogParamW(
    instance: Handle,
    name: *const u16,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
) -> Handle {
    let resource = unsafe { FindResourceW(instance, name, 5usize as *const u16) };
    if resource == 0 {
        return 0;
    }
    let limit = unsafe { SizeofResource(instance, resource) } as usize;
    let data = unsafe { LoadResource(instance, resource) };
    if data == 0 {
        return 0;
    }
    unsafe { modeless(instance, data as *const c_void, parent, callback, parameter, limit) }
}

pub(super) unsafe fn modeless(
    instance: Handle,
    data: *const c_void,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
    limit: usize,
) -> Handle {
    let Ok((index, window, visible)) =
        (unsafe { create(instance, data, parent, callback, limit) })
    else {
        return 0;
    };
    unsafe { change(index, |s| s.modeless = true) };
    let chosen = unsafe { initialize(window, parameter) };
    if unsafe { find(window) } != Some(index) {
        return 0;
    }
    if visible {
        unsafe {
            if chosen != 0 {
                SetFocus(chosen);
            }
            if find(window) == Some(index) {
                ShowWindow(window, SW_SHOW);
                update_default(window, GetFocus());
            }
        }
    }
    if unsafe { find(window) } == Some(index) {
        window
    } else {
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDialogParamA(
    instance: Handle,
    name: *const u8,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
) -> Handle {
    if name.addr() <= 65535 {
        return unsafe { CreateDialogParamW(instance, name.cast(), parent, callback, parameter) };
    }
    match unsafe { files::WideName::from_ansi(name) } {
        Ok(text) => unsafe {
            CreateDialogParamW(instance, text.as_ptr(), parent, callback, parameter)
        },
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DialogBoxParamA(
    instance: Handle,
    name: *const u8,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
) -> isize {
    if name.addr() <= 65535 {
        return unsafe { DialogBoxParamW(instance, name.cast(), parent, callback, parameter) };
    }
    match unsafe { files::WideName::from_ansi(name) } {
        Ok(text) => unsafe {
            DialogBoxParamW(instance, text.as_ptr(), parent, callback, parameter)
        },
        Err(e) => {
            unsafe { SetLastError(e) };
            -1
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MapDialogRect(window: Handle, rect: *mut Rect) -> i32 {
    let Some(index) = (unsafe { find(window) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    let Some(r) = (unsafe { rect.as_mut() }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    let (x, y) = unsafe { state(index).units };
    let convert = |n: i32, base: i32, divisor: i64| {
        let product = i64::from(n) * i64::from(base);
        i32::try_from((product + product.signum() * (divisor / 2)) / divisor).unwrap_or(-1)
    };
    *r = Rect {
        left: convert(r.left, x, 4),
        top: convert(r.top, y, 8),
        right: convert(r.right, x, 4),
        bottom: convert(r.bottom, y, 8),
    };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNextDlgTabItem(
    window: Handle,
    control: Handle,
    previous: i32,
) -> Handle {
    if unsafe { window_record(window) }.is_none() {
        unsafe { SetLastError(1400) };
        return 0;
    }
    let start = if control == 0 {
        0
    } else {
        unsafe { tab_root(window, control) }
    };
    if control != 0 && start == 0 {
        return 0;
    }
    let mut order = [0; WINDOW_CAPACITY];
    let mut count = 0;
    let mut from = None;
    for i in 0..WINDOW_CAPACITY {
        let w = crate::local_window(i);
        if w.id != 0 && w.parent == window && w.style & 0x40000000 != 0 {
            if w.id == start {
                from = Some(count)
            }
            if w.style & 0x18010000 == 0x10010000 {
                order[count] = w.id;
            }
            count += 1;
        }
    }
    if count == 0 {
        return 0;
    }
    let mut at = from.unwrap_or(if previous != 0 { 0 } else { count - 1 });
    for _ in 0..count {
        at = if previous != 0 {
            (at + count - 1) % count
        } else {
            (at + 1) % count
        };
        if order[at] != 0 {
            return order[at];
        }
    }
    control
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DefDlgProcA(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if unsafe { find(window) }.is_none() {
        return unsafe { DefWindowProcA(window, message, wparam, lparam) };
    }
    unsafe { dialog_items::dispatch_ansi(procedure, window, message, wparam, lparam) }
}

fn dialog_units(font: Handle) -> Result<(i32, i32), u32> {
    let alphabet = wide::<52>("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz");
    let packet = abi::Text {
        text: alphabet.as_ptr() as u64,
        units: 52,
        ..abi::Text::default()
    };
    let mut metrics = Size::default();
    if native(
        abi::FONT_EXTENT,
        font as u64,
        &packet as *const abi::Text as u64,
        &mut metrics as *mut Size as u64,
    ) == u64::MAX
    {
        return Err(87);
    }
    let horizontal = ((metrics.width / 26 + 1) / 2).max(1);
    let vertical = metrics.height.max(1);
    Ok((horizontal, vertical))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDialogBaseUnits() -> i32 {
    match dialog_units(unsafe { GetStockObject(13) }) {
        Ok((x, y)) => x | (y << 16),
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDialogIndirectParamA(
    instance: Handle,
    data: *const c_void,
    parent: Handle,
    callback: Option<WindowProc>,
    parameter: isize,
) -> Handle {
    unsafe { modeless(instance, data, parent, callback, parameter, 65536) }
}
