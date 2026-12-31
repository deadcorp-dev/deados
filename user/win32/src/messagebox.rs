//! Application-modal MessageBoxW built from genuine dialog/Static/Button HWNDs.
//! Icons are authored runtime artwork; control interaction belongs to USER.
use crate::*;
use alloc::vec::Vec;
use core::{
    cmp::{max, min},
    ptr,
};
type Buttons = &'static [(u16, &'static str)];
struct State {
    buttons: Buttons,
    default: usize,
    cancel: u16,
    icon: u32,
    icon_x: i32,
    icon_y: i32,
}
const MB_TOPMOST: u32 = 0x40000;
const BUTTON_WIDTH: i32 = 50;
const OK: &[(u16, &str)] = &[(1, "OK")];
const OK_CANCEL: &[(u16, &str)] = &[(1, "OK"), (2, "Cancel")];
const ABORT_RETRY_IGNORE: &[(u16, &str)] = &[(3, "&Abort"), (4, "&Retry"), (5, "&Ignore")];
const YES_NO_CANCEL: &[(u16, &str)] = &[(6, "&Yes"), (7, "&No"), (2, "Cancel")];
const YES_NO: &[(u16, &str)] = &[(6, "&Yes"), (7, "&No")];
const RETRY_CANCEL: &[(u16, &str)] = &[(4, "&Retry"), (2, "Cancel")];
const CANCEL_TRY_CONTINUE: &[(u16, &str)] = &[(2, "Cancel"), (10, "&Try Again"), (11, "&Continue")];
fn extent(font: Handle, text: &[u16]) -> Result<Size, u32> {
    let packet = abi::Text {
        text: text.as_ptr() as u64,
        units: text.len() as u32,
        ..abi::Text::default()
    };
    let mut result = Size::default();
    if native(
        abi::FONT_EXTENT,
        font as u64,
        &packet as *const _ as u64,
        &mut result as *mut _ as u64,
    ) == u64::MAX
    {
        Err(87)
    } else {
        Ok(result)
    }
}
fn lines(text: &[u16], font: Handle, width: i32) -> Result<Vec<Vec<u16>>, u32> {
    let mut lines = Vec::new();
    let mut at = 0;
    loop {
        let start = at;
        let mut end = at;
        let mut measured = 0;
        let mut space = None;
        while end < text.len() && !matches!(text[end], 10 | 13) && end - start < 511 {
            let advance = extent(font, &text[end..end + 1])?.width;
            if measured + advance > width && end > start {
                break;
            }
            measured += advance;
            if text[end] == 32 {
                space = Some(end);
            }
            end += 1;
        }
        let wrapped = end < text.len() && !matches!(text[end], 10 | 13);
        if wrapped {
            if let Some(space) = space.filter(|i| *i > start) {
                end = space;
            }
        }
        let mut row = Vec::new();
        row.try_reserve_exact(end - start).map_err(|_| 8u32)?;
        row.extend_from_slice(&text[start..end]);
        lines.try_reserve(1).map_err(|_| 8u32)?;
        lines.push(row);
        at = end;
        if at == text.len() {
            break;
        }
        if matches!(text[at], 10 | 13) {
            let first = text[at];
            at += 1;
            if first == 13 && text.get(at) == Some(&10) {
                at += 1;
            }
        } else {
            while text.get(at) == Some(&32) {
                at += 1;
            }
        }
        if lines.len() >= 60 {
            return Err(8);
        }
    }
    Ok(lines)
}
unsafe fn icon(dc: Handle, state: &State) {
    unsafe {
        let (x, y) = (state.icon_x, state.icon_y);
        let brush = CreateSolidBrush(match state.icon {
            0x10 => 0x2020cf,
            0x30 => 0x00dfff,
            _ => 0xb56a20,
        });
        if brush == 0 {
            return;
        }
        for row in 0i32..32 {
            let half = if state.icon == 0x30 {
                min(15, (row + 1) / 2)
            } else {
                let dy = 2 * row - 31;
                let mut half = 0;
                while (2 * half + 1) * (2 * half + 1) + dy * dy <= 31 * 31 {
                    half += 1;
                }
                half
            };
            FillRect(
                dc,
                &Rect {
                    left: x + 16 - half,
                    top: y + row,
                    right: x + 16 + half,
                    bottom: y + row + 1,
                },
                brush,
            );
        }
        DeleteObject(brush);
        // Fixed-color icon artwork needs black on yellow and white on
        // red or blue independently of the session selection colors.
        let ink = GetStockObject(if state.icon == 0x30 { 4 } else { 0 });
        if state.icon == 0x10 {
            for n in 0..15 {
                for left in [x + 8 + n, x + 22 - n] {
                    FillRect(
                        dc,
                        &Rect {
                            left,
                            top: y + 8 + n,
                            right: left + 3,
                            bottom: y + 11 + n,
                        },
                        ink,
                    );
                }
            }
        } else {
            let glyph: [u8; 7] = match state.icon {
                0x20 => [14, 17, 1, 2, 4, 0, 4],
                0x30 => [4, 4, 4, 4, 4, 0, 4],
                _ => [4, 0, 12, 4, 4, 4, 14],
            };
            for (row, bits) in glyph.iter().enumerate() {
                for column in 0..5 {
                    if bits & (1 << (4 - column)) != 0 {
                        FillRect(
                            dc,
                            &Rect {
                                left: x + 11 + column * 2,
                                top: y + 9 + row as i32 * 2,
                                right: x + 13 + column * 2,
                                bottom: y + 11 + row as i32 * 2,
                            },
                            ink,
                        );
                    }
                }
            }
        }
    }
}
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == 0x110 {
            SetWindowLongPtrW(window, 16, lp);
            let state = &*(lp as *const State);
            if state.cancel == 0 {
                native(abi::CLOSE_ENABLED, window as u64, 0, 0);
                change_window(window, |record| record.close_enabled = false);
            }
            SendMessageW(window, 0x401, state.buttons[state.default].0 as usize, 0);
            SetFocus(GetDlgItem(window, state.buttons[state.default].0 as i32));
            return 0;
        }
        let raw = GetWindowLongPtrW(window, 16) as *const State;
        if raw.is_null() {
            return 0;
        }
        let state = &*raw;
        if message == 0xf && state.icon != 0 {
            let mut paint = PaintStruct::new();
            let dc = BeginPaint(window, &mut paint);
            if dc != 0 {
                icon(dc, state);
            }
            EndPaint(window, &paint);
            return 1;
        }
        if message == 0x111 {
            let id = wp as u16;
            if id == 2 && !state.buttons.iter().any(|(id, _)| *id == 2) {
                if state.cancel != 0 {
                    EndDialog(window, state.cancel as isize);
                }
            } else if state.buttons.iter().any(|(button, _)| *button == id) {
                EndDialog(window, id as isize);
            }
            return 1;
        }
        if message == WM_CLOSE {
            if state.cancel != 0 {
                EndDialog(window, state.cancel as isize);
            }
            return 1;
        }
    }
    0
}
unsafe fn show(
    owner: Handle,
    text: *const u16,
    caption: *const u16,
    kind: u32,
) -> Result<i32, u32> {
    if kind & !(0x37f | MB_TOPMOST) != 0 {
        return Err(50);
    }
    let buttons = match kind & 15 {
        0 => OK,
        1 => OK_CANCEL,
        2 => ABORT_RETRY_IGNORE,
        3 => YES_NO_CANCEL,
        4 => YES_NO,
        5 => RETRY_CANCEL,
        6 => CANCEL_TRY_CONTINUE,
        _ => return Err(87),
    };
    unsafe { present(owner, text, caption, kind, buttons, BUTTON_WIDTH) }
}
/// A message box with the caller's button labels, all `button_width` dialog
/// units wide. `kind` selects the icon, the default button and MB_TOPMOST.
pub(crate) unsafe fn present(
    owner: Handle,
    text: *const u16,
    caption: *const u16,
    kind: u32,
    buttons: Buttons,
    button_width: i32,
) -> Result<i32, u32> {
    const WS_EX_TOPMOST: u32 = 8;
    let pitch = button_width + 6;
    let icon_kind = kind & 0x70;
    if !matches!(icon_kind, 0 | 0x10 | 0x20 | 0x30 | 0x40) {
        return Err(87);
    }
    let default = ((kind >> 8) & 3) as usize;
    if default >= buttons.len() {
        return Err(87);
    }
    if owner != 0 && unsafe { window_record(owner) }.is_none() {
        return Err(1400);
    }
    let text = unsafe { edit::capture(text) }.map_err(|_| 8u32)?;
    let caption = if caption.is_null() {
        Vec::from(wide::<5>("Error"))
    } else {
        unsafe { edit::capture(caption) }.map_err(|_| 8u32)?
    };
    let font = unsafe {
        CreateFontW(
            -12,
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
            wide::<13>("MS Shell Dlg\0").as_ptr(),
        )
    };
    if font == 0 {
        return Err(unsafe { GetLastError() });
    }
    let layout = (|| {
        let alphabet = extent(
            font,
            &wide::<52>("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"),
        )?;
        let base_x = ((alphabet.width / 26 + 1) / 2).max(1);
        let base_y = alphabet.height.max(1);
        let rows = lines(
            &text,
            font,
            min(520, unsafe { GetSystemMetrics(0) } - 120).max(60),
        )?;
        let mut text_width = 0;
        for row in &rows {
            text_width = max(text_width, extent(font, row)?.width);
        }
        let icon_width = if icon_kind != 0 { 48 } else { 0 };
        let width = max(
            180,
            ((text_width + icon_width) * 4 + base_x - 1) / base_x + 24,
        )
        .max(buttons.len() as i32 * pitch + 18);
        let text_height = rows.len() as i32 * base_y;
        let content = max(text_height, if icon_kind != 0 { 32 } else { 0 });
        let button_y = 12 + (content * 8 + base_y - 1) / base_y + 12;
        let height = button_y + 15 + 12;
        if width * base_x / 4 + 6 > unsafe { GetSystemMetrics(0) }
            || height * base_y / 8 + 25 > unsafe { GetSystemMetrics(1) }
        {
            return Err(8u32);
        }
        let mut template = builder::Builder::with_exstyle(
            [0, 0, width as i16, height as i16],
            &caption,
            (rows.len() + buttons.len()) as u16,
            if kind & MB_TOPMOST != 0 {
                WS_EX_TOPMOST
            } else {
                0
            },
        )?;
        let text_x = 12 + (icon_width * 4 + base_x - 1) / base_x;
        for (index, row) in rows.iter().enumerate() {
            template.item(
                0x82,
                0xffff,
                0x80,
                [
                    text_x as i16,
                    (12 + index as i32 * 8) as i16,
                    (width - text_x - 12) as i16,
                    8,
                ],
                row,
            )?;
        }
        let start = (width - (buttons.len() as i32 * pitch - 6)) / 2;
        for (index, (id, label)) in buttons.iter().enumerate() {
            let text: Vec<u16> = label.encode_utf16().collect();
            template.item(
                0x80,
                *id,
                0x10000 | u32::from(index == default),
                [
                    (start + index as i32 * pitch) as i16,
                    button_y as i16,
                    button_width as i16,
                    15,
                ],
                &text,
            )?;
        }
        Ok((template, base_x, base_y))
    })();
    unsafe {
        DeleteObject(font);
    }
    let (template, base_x, base_y) = layout?;
    let mut state = State {
        buttons,
        default,
        cancel: if buttons.iter().any(|(id, _)| *id == 2) {
            2
        } else if let [(only, _)] = buttons {
            *only
        } else {
            0
        },
        icon: icon_kind,
        icon_x: 12 * base_x / 4,
        icon_y: 12 * base_y / 8,
    };
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(ptr::null()),
            template.pointer(),
            owner,
            Some(procedure),
            &mut state as *mut _ as isize,
        )
    };
    if result < 0 {
        Err(unsafe { GetLastError() })
    } else {
        Ok(result as i32)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MessageBoxW(
    owner: Handle,
    text: *const u16,
    caption: *const u16,
    kind: u32,
) -> i32 {
    match unsafe { show(owner, text, caption, kind) } {
        Ok(result) => result,
        Err(error) => {
            unsafe {
                SetLastError(error);
            }
            0
        }
    }
}
