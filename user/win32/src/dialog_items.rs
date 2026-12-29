//! Dialog helpers use the control's own procedure and text store.
use crate::*;
use crate::{files::WideName, user_text::ansi_output};
use alloc::vec::Vec;

unsafe fn wide_text(text: *const u8) -> Option<WideName> {
    if !text.is_null() && text.addr() <= 65535 {
        unsafe { SetLastError(87) };
        return None;
    }
    match unsafe { WideName::from_ansi(text) } {
        Ok(value) => Some(value),
        Err(error) => {
            unsafe { SetLastError(error) };
            None
        }
    }
}
unsafe fn read_ansi(text: *mut u8, count: i32, get: impl FnOnce(*mut u16) -> i32) -> i32 {
    if count <= 0 || text.is_null() {
        return 0;
    }
    let mut buffer = Vec::new();
    if buffer.try_reserve_exact(count as usize).is_err() {
        unsafe { SetLastError(8) };
        return 0;
    }
    buffer.resize(count as usize, 0u16);
    let length = get(buffer.as_mut_ptr()).clamp(0, count - 1);
    unsafe { ansi_output(&buffer[..length as usize], text, count as usize) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowTextA(window: Handle, text: *const u8) -> i32 {
    let Some(value) = (unsafe { wide_text(text) }) else {
        return 0;
    };
    unsafe { SetWindowTextW(window, value.as_ptr()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowTextA(window: Handle, text: *mut u8, count: i32) -> i32 {
    unsafe { read_ansi(text, count, |p| GetWindowTextW(window, p, count)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MessageBoxA(
    owner: Handle,
    text: *const u8,
    caption: *const u8,
    kind: u32,
) -> i32 {
    let Some(body) = (unsafe { wide_text(text) }) else {
        return 0;
    };
    let Some(title) = (unsafe { wide_text(caption) }) else {
        return 0;
    };
    unsafe { MessageBoxW(owner, body.as_ptr(), title.as_ptr(), kind) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendMessageA(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if matches!(message, 0x0c | 0x0d) && unsafe { ansi_window(window) } {
        if let Some(proc) = unsafe { procedure(window) } {
            return unsafe { proc(window, message, wparam, lparam) };
        }
    }
    unsafe { dispatch_ansi(SendMessageW, window, message, wparam, lparam) }
}

// SendMessageW supplies UTF-16. An ANSI class procedure (including one
// forwarding to DefWindowProcA) expects bytes for both caption messages.
pub(super) unsafe fn wide_caption(
    callback: WindowProc,
    window: Handle,
    message: u32,
    count: usize,
    text: isize,
) -> isize {
    if text == 0 || (message == 0x0d && count == 0) {
        return unsafe { callback(window, message, count, text) };
    }
    let mut buffer = Vec::<u8>::new();
    if message == 0x0c {
        let Some(units) = (unsafe { process::units(text as *const u16, 32767) }) else {
            unsafe { SetLastError(87) };
            return 0;
        };
        let capacity = units.len() + 1;
        if buffer.try_reserve_exact(capacity).is_err() {
            unsafe { SetLastError(8) };
            return 0;
        }
        buffer.resize(capacity, 0);
        unsafe { ansi_output(units, buffer.as_mut_ptr(), capacity) };
        return unsafe { callback(window, message, count, buffer.as_ptr() as isize) };
    }
    if count > i32::MAX as usize || buffer.try_reserve_exact(count).is_err() {
        unsafe { SetLastError(8) };
        return 0;
    }
    buffer.resize(count, 0);
    let result = unsafe { callback(window, message, count, buffer.as_mut_ptr() as isize) };
    let copied = result.clamp(0, count as isize - 1) as usize;
    let out = text as *mut u16;
    for (i, &ch) in buffer[..copied].iter().enumerate() {
        unsafe { out.add(i).write(nls::codepage::decode_byte(ch)) };
    }
    unsafe { out.add(copied).write(0) };
    copied as isize
}
pub(super) unsafe fn dispatch_ansi(
    dispatch: WindowProc,
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    unsafe {
        match message {
            // WM_SETTEXT, EM_REPLACESEL, and string-valued combo/list messages.
            0x0c | 0xc2 | 0x143 | 0x14a | 0x14c | 0x14d | 0x158 | 0x180 | 0x181 | 0x18c | 0x18f
            | 0x1a2 => {
                let Some(value) = wide_text(lparam as *const u8) else {
                    return 0;
                };
                dispatch(window, message, wparam, value.as_ptr() as isize)
            }
            0x0d => read_ansi(lparam as *mut u8, wparam as i32, |p| {
                dispatch(window, message, wparam, p as isize) as i32
            }) as isize,
            0x102 | 0x103 | 0x106 | 0x107 | 0x120 => dispatch(
                window,
                message,
                nls::codepage::decode_byte(wparam as u8) as usize,
                lparam,
            ),
            // Do not hand byte buffers or ANSI structure pointers to a wide procedure.
            1 | 0x81 | 0xc4 | 0x148 | 0x189 | 0x18d | 0x1a9 | 0x213 | 0x229 => {
                SetLastError(50);
                if matches!(message, 0x148 | 0x189 | 0x18d | 0x1a9) {
                    -1
                } else {
                    0
                }
            }
            _ => dispatch(window, message, wparam, lparam),
        }
    }
}
unsafe fn item(window: Handle, id: i32) -> Option<Handle> {
    let control = unsafe { GetDlgItem(window, id) };
    if control == 0 {
        unsafe { SetLastError(1421) };
        None
    } else {
        Some(control)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDlgItemTextA(window: Handle, id: i32, text: *const u8) -> i32 {
    let Some(control) = (unsafe { item(window, id) }) else {
        return 0;
    };
    unsafe { SetWindowTextA(control, text) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDlgItemTextA(
    window: Handle,
    id: i32,
    text: *mut u8,
    count: i32,
) -> u32 {
    let Some(control) = (unsafe { item(window, id) }) else {
        return 0;
    };
    unsafe { GetWindowTextA(control, text, count) as u32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendDlgItemMessageA(
    window: Handle,
    id: i32,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    let Some(control) = (unsafe { item(window, id) }) else {
        return 0;
    };
    unsafe { SendMessageA(control, message, wparam, lparam) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDlgItemTextW(window: Handle, id: i32, text: *const u16) -> i32 {
    let Some(control) = (unsafe { item(window, id) }) else {
        return 0;
    };
    unsafe { SetWindowTextW(control, text) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDlgItemTextW(
    window: Handle,
    id: i32,
    text: *mut u16,
    count: i32,
) -> u32 {
    let Some(control) = (unsafe { item(window, id) }) else {
        return 0;
    };
    unsafe { GetWindowTextW(control, text, count) as u32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendDlgItemMessageW(
    window: Handle,
    id: i32,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    let Some(control) = (unsafe { item(window, id) }) else {
        return 0;
    };
    unsafe { SendMessageW(control, message, wparam, lparam) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CheckDlgButton(window: Handle, id: i32, check: u32) -> i32 {
    let Some(control) = (unsafe { item(window, id) }) else {
        return 0;
    };
    if check > 2 {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { SendMessageW(control, 0xf1, check as usize, 0) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CheckRadioButton(
    window: Handle,
    first: i32,
    last: i32,
    selected: i32,
) -> i32 {
    if window == 0 || unsafe { window_record(window) }.is_none() {
        unsafe { SetLastError(1400) };
        return 0;
    }
    // IDs may be sparse. Disabled and hidden children still participate.
    for index in 0..WINDOW_CAPACITY {
        let w = crate::local_window(index);
        let id = w.control_id as i32;
        if w.id != 0 && w.parent == window && w.style & 0x40000000 != 0
            && (first..=last).contains(&id)
        {
            unsafe { SendMessageW(w.id, 0xf1, usize::from(id == selected), 0) };
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsDlgButtonChecked(window: Handle, id: i32) -> u32 {
    unsafe { SendDlgItemMessageW(window, id, 0xf0, 0, 0) as u32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDlgItemInt(
    window: Handle,
    id: i32,
    value: u32,
    signed: i32,
) -> i32 {
    let negative = signed != 0 && (value as i32) < 0;
    let mut magnitude = if negative {
        value.wrapping_neg()
    } else {
        value
    };
    let mut buf = [0u16; 12];
    let mut i = buf.len() - 1;
    loop {
        i -= 1;
        buf[i] = 48 + (magnitude % 10) as u16;
        magnitude /= 10;
        if magnitude == 0 {
            break;
        }
    }
    if negative {
        i -= 1;
        buf[i] = 45
    }
    unsafe { SetDlgItemTextW(window, id, buf[i..].as_ptr()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDlgItemInt(
    window: Handle,
    id: i32,
    translated: *mut i32,
    signed: i32,
) -> u32 {
    if !translated.is_null() {
        unsafe { translated.write(0) }
    }
    let mut buf = [0u16; 512];
    let len = unsafe { GetDlgItemTextW(window, id, buf.as_mut_ptr(), buf.len() as i32) } as usize;
    if len == 0 || len >= buf.len() {
        return 0;
    }
    let mut text = &buf[..len];
    while text.first() == Some(&32) {
        text = &text[1..]
    }
    let negative = signed != 0 && text.first() == Some(&45);
    if negative {
        text = &text[1..]
    }
    let mut value = 0u32;
    let mut digits = 0;
    for &unit in text {
        if !(48..=57).contains(&unit) {
            break;
        }
        let Some(next) = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(u32::from(unit - 48)))
        else {
            return 0;
        };
        value = next;
        digits += 1;
    }
    // Build 26100 returns a parsed prefix for trailing junk, but leaves
    // lpTranslated false. INT_MIN also returns its bits with the flag clear.
    if signed != 0 && value > i32::MAX as u32 {
        return if negative && value == 0x80000000 {
            value
        } else {
            0
        };
    }
    if digits > 0 && digits == text.len() && !translated.is_null() {
        unsafe { translated.write(1) }
    }
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}
