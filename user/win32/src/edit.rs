//! Standard Edit: owned text, selection, undo, measured scrolling,
//! focus/caret, capture, clipboard and actual parent notifications.
use crate::*;
use alloc::vec::Vec;
use core::{
    cmp::{max, min},
    ptr,
};
#[path = "edit_multiline.rs"]
mod multiline;

const TIMER: usize = 0x45444954;
const READ_ONLY: u32 = 0x800;
struct Edit {
    text: Vec<u16>,
    undo: Vec<u16>,
    anchor: usize,
    caret: usize,
    undo_anchor: usize,
    undo_caret: usize,
    undo_valid: bool,
    group: u8,
    first: usize,
    first_row: usize,
    horizontal: i32,
    maximum_width: Option<i32>,
    wrap_width: i32,
    wrapped: Vec<(usize, usize)>,
    scroll_drag: Option<(bool, i32, i32, i32, i32)>,
    follow: bool,
    limit: usize,
    modified: bool,
    blink: bool,
    dragging: bool,
    drag_x: i32,
    word_drag: Option<(usize, usize)>,
    blink_due: u64,
}
pub(crate) unsafe fn is_class(name: *const u16) -> bool {
    unsafe { equal(name, wide::<5>("Edit\0").as_ptr()) }
}
unsafe fn state(window: Handle) -> *mut Edit {
    if unsafe { window_record(window) }.is_none() {
        return ptr::null_mut();
    }
    unsafe { GetWindowLongPtrW(window, 0) as *mut Edit }
}
fn previous(text: &[u16], at: usize) -> usize {
    let at = at.saturating_sub(1);
    if at > 0 && text[at] == 10 && text[at - 1] == 13 {
        at - 1
    } else if at > 0
        && (0xdc00..=0xdfff).contains(&text[at])
        && (0xd800..=0xdbff).contains(&text[at - 1])
    {
        at - 1
    } else {
        at
    }
}
fn next(text: &[u16], at: usize) -> usize {
    if at >= text.len() {
        return text.len();
    }
    at + if at + 1 < text.len() && text[at] == 13 && text[at + 1] == 10 {
        2
    } else if at + 1 < text.len()
        && (0xd800..=0xdbff).contains(&text[at])
        && (0xdc00..=0xdfff).contains(&text[at + 1])
    {
        2
    } else {
        1
    }
}
fn separator(unit: u16) -> bool {
    unit <= 32
}
fn word(text: &[u16], mut at: usize, right: bool) -> usize {
    if right {
        let start = at;
        while at < text.len() && !separator(text[at]) && (at == start || text[at] != 92) {
            at = next(text, at);
        }
        while at < text.len() && separator(text[at]) {
            at = next(text, at);
        }
    } else {
        while at > 0 && separator(text[previous(text, at)]) {
            at = previous(text, at);
        }
        while at > 0 && !separator(text[previous(text, at)]) {
            at = previous(text, at);
            if text[at] == 92 {
                break;
            }
        }
    }
    at
}
fn word_span(text: &[u16], at: usize) -> (usize, usize) {
    let pivot = if at > 0 {
        previous(text, at.min(text.len()))
    } else {
        0
    };
    (
        word(text, next(text, pivot), false),
        word(text, pivot, true),
    )
}
fn drag_to(edit: &mut Edit, at: usize) {
    if let Some((start, end)) = edit.word_drag {
        let range = word_span(&edit.text, at);
        if at < start {
            edit.anchor = end;
            edit.caret = range.0;
        } else {
            edit.anchor = start;
            edit.caret = range.1;
        }
    } else {
        edit.caret = at;
    }
}
fn copy(text: &[u16]) -> Result<Vec<u16>, ()> {
    let mut output = Vec::new();
    output.try_reserve_exact(text.len()).map_err(|_| ())?;
    output.extend_from_slice(text);
    Ok(output)
}
pub(crate) unsafe fn capture(text: *const u16) -> Result<Vec<u16>, ()> {
    let mut length = 0usize;
    if !text.is_null() {
        while unsafe { text.add(length).read() } != 0 {
            length = length
                .checked_add(1)
                .filter(|n| *n <= 0x7ffffffe)
                .ok_or(())?;
        }
    }
    if length == 0 {
        Ok(Vec::new())
    } else {
        copy(unsafe { core::slice::from_raw_parts(text, length) })
    }
}
unsafe fn notify(window: Handle, code: usize) {
    if let Some(record) = unsafe { window_record(window) } {
        if record.parent != 0 {
            unsafe {
                SendMessageW(
                    record.parent,
                    0x111,
                    (record.control_id & 65535) | code << 16,
                    window as isize,
                )
            };
        }
    }
}
unsafe fn changed(window: Handle) {
    unsafe {
        notify(window, 0x400); // EN_UPDATE, before display.
        if !state(window).is_null() {
            paint(window);
            notify(window, 0x300); // EN_CHANGE, after display.
        }
    }
}
unsafe fn error(window: Handle) {
    unsafe {
        SetLastError(8);
        notify(window, 0x500);
    }
}
unsafe fn replace(window: Handle, input: &[u16], undo: bool, group: u8, limited: bool) -> bool {
    let raw = unsafe { state(window) };
    if raw.is_null() {
        return false;
    }
    let edit = unsafe { &mut *raw };
    let (a, b) = (min(edit.anchor, edit.caret), max(edit.anchor, edit.caret));
    let multiline = unsafe { multiline::enabled(window) };
    let normalized;
    let input = if multiline {
        let Ok(value) = multiline::normalize(input) else {
            unsafe { error(window) };
            return false;
        };
        normalized = value;
        normalized.as_slice()
    } else {
        input
    };
    let mut count = if multiline {
        input.len()
    } else {
        input
            .iter()
            .position(|u| matches!(*u, 10 | 13))
            .unwrap_or(input.len())
    };
    if limited {
        count = min(count, edit.limit.saturating_sub(edit.text.len() - (b - a)));
    }
    // Never cut a valid surrogate pair at a typed/pasted limit boundary.
    if count < input.len()
        && count > 0
        && (((0xd800..=0xdbff).contains(&input[count - 1])
            && (0xdc00..=0xdfff).contains(&input[count]))
            || (input[count - 1] == 13 && input[count] == 10))
    {
        count -= 1;
    }
    let truncated = count < input.len();
    if count == 0 && a == b {
        if truncated {
            unsafe { notify(window, 0x501) };
        }
        return true;
    }
    let size = edit.text.len() - (b - a) + count;
    if edit
        .text
        .try_reserve(size.saturating_sub(edit.text.len()))
        .is_err()
    {
        unsafe { error(window) };
        return false;
    }
    if undo && (group == 0 || edit.group != group || !edit.undo_valid) {
        let Ok(saved) = copy(&edit.text) else {
            unsafe { error(window) };
            return false;
        };
        edit.undo = saved;
        edit.undo_anchor = edit.anchor;
        edit.undo_caret = edit.caret;
        edit.undo_valid = true;
    } else if !undo {
        edit.undo_valid = false;
        edit.undo.clear();
    }
    let old_len = edit.text.len();
    if size > old_len {
        edit.text.resize(size, 0);
    }
    edit.text.copy_within(b..old_len, a + count);
    edit.text[a..a + count].copy_from_slice(&input[..count]);
    edit.text.truncate(size);
    edit.anchor = a + count;
    edit.caret = a + count;
    edit.modified = true;
    edit.maximum_width = None;
    edit.wrap_width = -1;
    edit.follow = true;
    edit.blink = true;
    edit.group = group;
    // The mutable edit loan ends before any application callback.
    if truncated {
        unsafe { notify(window, 0x501) };
    }
    if unsafe { state(window) }.is_null() {
        return true;
    }
    unsafe { changed(window) };
    true
}
pub(crate) fn width(window: Handle, text: &[u16], password: bool) -> i32 {
    let Some(dc) = (unsafe { controls::FontDc::new(window) }) else {
        return 0;
    };
    let mut result = 0i32;
    let bullets = [0x2022u16; 512];
    for chunk in text.chunks(512) {
        let mut size = Size::default();
        let pointer = if password {
            bullets.as_ptr()
        } else {
            chunk.as_ptr()
        };
        if unsafe { GetTextExtentPoint32W(dc.handle, pointer, chunk.len() as i32, &mut size) } == 0
        {
            return 0;
        }
        result = result.saturating_add(size.width);
    }
    result
}
unsafe fn geometry(window: Handle) -> (Rect, i32) {
    let mut rect = Rect::default();
    let mut size = Size::default();
    unsafe {
        GetClientRect(window, &mut rect);
        if let Some(dc) = controls::FontDc::new(window) {
            GetTextExtentPoint32W(dc.handle, wide::<1>("M").as_ptr(), 1, &mut size);
        }
    }
    (
        Rect {
            left: 1,
            top: 0,
            right: max(1, rect.right - 1),
            bottom: rect.bottom,
        },
        max(1, size.height),
    )
}
unsafe fn keep_visible(window: Handle, edit: &mut Edit, area: Rect, password: bool) {
    if edit.caret < edit.first {
        edit.first = edit.caret;
    }
    edit.first = min(edit.first, edit.text.len());
    if edit.first != 0 && width(window, &edit.text, password) < area.right - area.left {
        edit.first = 0;
    }
    if width(window, &edit.text[edit.first..edit.caret], password) >= area.right - area.left {
        edit.first = max(edit.first, edit.caret.saturating_sub(256));
        while edit.first < edit.caret
            && width(window, &edit.text[edit.first..edit.caret], password) >= area.right - area.left
        {
            edit.first = next(&edit.text, edit.first);
        }
    }
}
fn aligned_start(window: Handle, edit: &Edit, area: Rect, style: u32) -> i32 {
    if edit.first != 0 || style & 3 == 0 {
        return area.left;
    }
    let room = (area.right - area.left - 1 - width(window, &edit.text, style & 0x20 != 0)).max(0);
    area.left
        + match style & 3 {
            1 => room / 2,
            2 => room,
            _ => 0,
        }
}

unsafe fn paint(window: Handle) {
    if unsafe { multiline::enabled(window) } {
        unsafe { multiline::paint(window) };
        return;
    }
    let Some(record) = (unsafe { window_record(window) }) else {
        return;
    };
    if unsafe { state(window) }.is_null() {
        return;
    }
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = crate::update::redraw_control(window, &mut ps);
        if dc == 0 {
            return;
        }
        if record.font != 0 {
            SelectObject(dc, record.font);
        }
        let readonly = record.style & READ_ONLY != 0;
        SetTextColor(
            dc,
            GetSysColor(if record.style & 0x08000000 != 0 {
                17
            } else {
                8
            }),
        );
        SetBkColor(
            dc,
            GetSysColor(if readonly || record.style & 0x08000000 != 0 {
                15
            } else {
                5
            }),
        );
        let brush = if record.parent == 0 {
            0
        } else {
            SendMessageW(
                record.parent,
                if readonly { 0x138 } else { 0x133 },
                dc,
                window as isize,
            ) as Handle
        };
        let raw = state(window);
        if raw.is_null() {
            return;
        }
        let edit = &mut *raw;
        let mut rect = Rect::default();
        GetClientRect(window, &mut rect);
        FillRect(
            dc,
            &rect,
            if brush == 0 {
                GetSysColorBrush(if readonly { 15 } else { 5 })
            } else {
                brush
            },
        );
        let (area, height) = geometry(window);
        let password = record.style & 0x20 != 0;
        keep_visible(window, edit, area, password);
        let selected = GetFocus() == window || record.style & 0x100 != 0;
        let (a, b) = (min(edit.anchor, edit.caret), max(edit.anchor, edit.caret));
        SetBkMode(dc, 1);
        let mut at = edit.first;
        let start = aligned_start(window, edit, area, record.style);
        let mut x = start;
        let bullets = [0x2022u16; 512];
        while at < edit.text.len() && x < area.right {
            let mut end = min(edit.text.len(), at + 512);
            for boundary in [a, b] {
                if selected && boundary > at && boundary < end {
                    end = boundary;
                }
            }
            let highlight = selected && at >= a && at < b;
            let pixels = width(window, &edit.text[at..end], password);
            if highlight {
                FillRect(
                    dc,
                    &Rect {
                        left: x,
                        top: area.top,
                        right: min(area.right, x.saturating_add(pixels)),
                        bottom: min(area.bottom, area.top + height),
                    },
                    GetSysColorBrush(13),
                );
            }
            SetTextColor(
                dc,
                GetSysColor(if highlight {
                    14
                } else if record.style & 0x08000000 != 0 {
                    17
                } else {
                    8
                }),
            );
            let packet = abi::ClippedText {
                text: abi::Text {
                    x,
                    y: area.top,
                    text: if password {
                        bullets.as_ptr()
                    } else {
                        edit.text.as_ptr().add(at)
                    } as u64,
                    units: (end - at) as u32,
                    reserved: 0,
                },
                clip: area,
            };
            native(abi::TEXT_CLIPPED, dc as u64, &packet as *const _ as u64, 0);
            x = x.saturating_add(pixels);
            at = end;
        }
        if GetFocus() == window && edit.blink && record.style & 0x08000000 == 0 {
            let x = start + width(window, &edit.text[edit.first..edit.caret], password);
            FillRect(
                dc,
                &Rect {
                    left: x,
                    top: area.top,
                    right: min(area.right, x + 1),
                    bottom: min(area.bottom, area.top + height),
                },
                GetSysColorBrush(8),
            );
        }
        EndPaint(window, &ps);
    }
}
unsafe fn hit(window: Handle, x: i32) -> usize {
    let raw = unsafe { state(window) };
    if raw.is_null() {
        return 0;
    }
    let edit = unsafe { &*raw };
    let (area, _) = unsafe { geometry(window) };
    let style = unsafe { window_record(window) }.map_or(0, |r| r.style);
    let password = style & 0x20 != 0;
    let mut at = edit.first;
    let mut px = aligned_start(window, edit, area, style);
    while at < edit.text.len() {
        let end = next(&edit.text, at);
        let span = width(window, &edit.text[at..end], password);
        if x < px + (span + 1) / 2 {
            break;
        }
        px += span;
        at = end;
    }
    at
}
unsafe fn clipboard(window: Handle, message: u32) {
    let raw = unsafe { state(window) };
    if raw.is_null() {
        return;
    }
    let record = unsafe { window_record(window) }.unwrap();
    if message == 0x301 || message == 0x300 {
        let edit = unsafe { &*raw };
        let a = min(edit.anchor, edit.caret);
        let b = max(edit.anchor, edit.caret);
        if a == b || record.style & 0x20 != 0 {
            return;
        }
        if message == 0x300 && record.style & READ_ONLY != 0 {
            return;
        }
        if native(
            abi::CLIPBOARD_WRITE,
            unsafe { edit.text.as_ptr().add(a) } as u64,
            (b - a) as u64,
            0,
        ) == u64::MAX
        {
            unsafe { error(window) };
            return;
        }
        if message == 0x300 {
            unsafe { replace(window, &[], true, 0, false) };
        }
    } else if record.style & READ_ONLY == 0 {
        let required = native(abi::CLIPBOARD_READ, 0, 0, 0) as usize;
        if required == 0 {
            return;
        }
        let mut text = Vec::new();
        if required > 32768 || text.try_reserve_exact(required).is_err() {
            unsafe { error(window) };
            return;
        }
        text.resize(required, 0u16);
        let actual = native(
            abi::CLIPBOARD_READ,
            text.as_mut_ptr() as u64,
            required as u64,
            0,
        ) as usize;
        if actual == required {
            unsafe { replace(window, &text[..required - 1], true, 0, true) };
        }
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
            let record = window_record(window).unwrap();
            if record.style & (8 | 16) != 0 || record.style & 4 != 0 && record.style & 0x20 != 0 {
                SetLastError(50);
                return 0;
            }
            let initial = if lp == 0 {
                ptr::null()
            } else {
                (*(lp as *const window::Creation)).title
            };
            let Ok(text) = capture(initial) else {
                SetLastError(8);
                return 0;
            };
            let text = if record.style & 4 != 0 {
                let Ok(value) = multiline::normalize(&text) else {
                    SetLastError(8);
                    return 0;
                };
                value
            } else {
                text
            };
            let edit = HeapAlloc(GetProcessHeap(), 0, core::mem::size_of::<Edit>()).cast::<Edit>();
            if edit.is_null() {
                SetLastError(8);
                return 0;
            }
            edit.write(Edit {
                text,
                undo: Vec::new(),
                anchor: 0,
                caret: 0,
                undo_anchor: 0,
                undo_caret: 0,
                undo_valid: false,
                group: 0,
                first: 0,
                first_row: 0,
                horizontal: 0,
                maximum_width: None,
                wrap_width: -1,
                wrapped: Vec::new(),
                scroll_drag: None,
                follow: true,
                limit: 30000,
                modified: false,
                blink: true,
                dragging: false,
                drag_x: 0,
                word_drag: None,
                blink_due: 0,
            });
            SetWindowLongPtrW(window, 0, edit as isize);
            return 1;
        }
        let raw = state(window);
        if raw.is_null() {
            return DefWindowProcW(window, message, wp, lp);
        }
        if message == 0x82 {
            SetWindowLongPtrW(window, 0, 0);
            KillTimer(window, TIMER);
            ptr::drop_in_place(raw);
            HeapFree(GetProcessHeap(), 0, raw.cast());
            return 0;
        }
        if message == 0x30 {
            (*raw).maximum_width = None;
            (*raw).wrap_width = -1;
        }
        if let Some(value) = controls::control_font(window, message, wp, lp) {
            return value;
        }
        if multiline::enabled(window) {
            if let Some(value) = multiline::message(window, raw, message, wp, lp) {
                return value;
            }
        }
        match message {
            0xf => {
                paint(window);
                0
            }
            0x87 => 0x1 | 0x8 | 0x80,
            0xe => (*raw).text.len() as isize,
            0xd => {
                if wp == 0 {
                    return 0;
                }
                if lp == 0 {
                    SetLastError(87);
                    return 0;
                }
                let count = min(wp - 1, (*raw).text.len());
                ptr::copy((*raw).text.as_ptr(), lp as *mut u16, count);
                (lp as *mut u16).add(count).write(0);
                count as isize
            }
            0xc => {
                let Ok(text) = capture(lp as *const u16) else {
                    error(window);
                    return 0;
                };
                let text = if multiline::enabled(window) {
                    let Ok(value) = multiline::normalize(&text) else {
                        error(window);
                        return 0;
                    };
                    value
                } else {
                    text
                };
                (*raw).text = text;
                (*raw).first_row = 0;
                (*raw).horizontal = 0;
                (*raw).maximum_width = None;
                (*raw).wrap_width = -1;
                (*raw).follow = true;
                (*raw).caret = 0;
                (*raw).anchor = 0;
                (*raw).first = 0;
                (*raw).undo_valid = false;
                (*raw).undo.clear();
                (*raw).group = 0;
                (*raw).modified = false;
                changed(window);
                1
            }
            0xb0 => {
                let (a, b) = (
                    min((*raw).anchor, (*raw).caret),
                    max((*raw).anchor, (*raw).caret),
                );
                if wp != 0 {
                    (wp as *mut u32).write(a as u32);
                }
                if lp != 0 {
                    (lp as *mut u32).write(b as u32);
                }
                if a > 65535 || b > 65535 {
                    -1
                } else {
                    (a | b << 16) as isize
                }
            }
            0xb1 => {
                let len = (*raw).text.len();
                if wp as i32 == -1 {
                    (*raw).caret = max((*raw).anchor, (*raw).caret);
                    (*raw).anchor = (*raw).caret;
                } else {
                    (*raw).anchor = min(wp, len);
                    (*raw).caret = if lp < 0 { len } else { min(lp as usize, len) };
                }
                (*raw).group = 0;
                (*raw).blink = true;
                (*raw).follow = true;
                paint(window);
                0
            }
            0xc2 => {
                let Ok(text) = capture(lp as *const u16) else {
                    error(window);
                    return 0;
                };
                replace(window, &text, wp != 0, 0, true);
                0
            }
            0xc5 => {
                (*raw).limit = if wp == 0 {
                    0x7ffffffe
                } else {
                    min(wp, 0x7ffffffe)
                };
                0
            }
            0xd5 => (*raw).limit as isize,
            0xb8 => isize::from((*raw).modified),
            0xb9 => {
                (*raw).modified = wp != 0;
                0
            }
            0xc6 => isize::from((*raw).undo_valid),
            0xcd => {
                (*raw).undo.clear();
                (*raw).undo_valid = false;
                (*raw).group = 0;
                0
            }
            0xc7 | 0x304 => {
                if !(*raw).undo_valid {
                    return 0;
                }
                let edit = &mut *raw;
                core::mem::swap(&mut edit.text, &mut edit.undo);
                core::mem::swap(&mut edit.anchor, &mut edit.undo_anchor);
                core::mem::swap(&mut edit.caret, &mut edit.undo_caret);
                edit.group = 0;
                edit.modified = true;
                edit.maximum_width = None;
                edit.wrap_width = -1;
                edit.first = 0;
                edit.follow = true;
                changed(window);
                1
            }
            0xcf => {
                change_window(window, |r| {
                    if wp != 0 {
                        r.style |= READ_ONLY
                    } else {
                        r.style &= !READ_ONLY
                    }
                });
                paint(window);
                1
            }
            0xb7 => {
                paint(window);
                0
            }
            0xba => 1,
            0xbe => (*raw).first as isize,
            7 | 8 => {
                (*raw).group = 0;
                (*raw).blink = message == 7;
                (*raw).dragging = false;
                (*raw).scroll_drag = None;
                if message == 7 && GetFocus() == window {
                    (*raw).blink_due = GetTickCount64() + u64::from(GetCaretBlinkTime());
                    SetTimer(window, TIMER, 50, None);
                } else {
                    KillTimer(window, TIMER);
                    if GetCapture() == window {
                        ReleaseCapture();
                    }
                }
                paint(window);
                notify(window, if message == 7 { 0x100 } else { 0x200 });
                if message == 7 && GetFocus() == window {
                    if let Some(record) = window_record(window) {
                        if record.parent != 0 {
                            SendMessageW(record.parent, 0x28, window, 1);
                        }
                    }
                }
                0
            }
            0xa => {
                if wp == 0 {
                    (*raw).dragging = false;
                    (*raw).scroll_drag = None;
                    if GetCapture() == window {
                        ReleaseCapture();
                    }
                }
                paint(window);
                0
            }
            0x113 if wp == TIMER => {
                if GetFocus() == window {
                    let now = GetTickCount64();
                    let mut redraw = false;
                    if now >= (*raw).blink_due {
                        (*raw).blink = !(*raw).blink;
                        (*raw).blink_due = now + u64::from(GetCaretBlinkTime());
                        redraw = true;
                    }
                    if !multiline::enabled(window) && (*raw).dragging && GetCapture() == window {
                        let (area, _) = geometry(window);
                        let at = if (*raw).drag_x < area.left {
                            Some(previous(&(*raw).text, (*raw).caret))
                        } else if (*raw).drag_x >= area.right {
                            Some(next(&(*raw).text, (*raw).caret))
                        } else {
                            None
                        };
                        if let Some(at) = at {
                            drag_to(&mut *raw, at);
                            (*raw).blink = true;
                            redraw = true;
                        }
                    }
                    if redraw {
                        paint(window);
                    }
                }
                0
            }
            0x201 | 0x203 => {
                if window_record(window).unwrap().style & 0x08000000 != 0 {
                    return 0;
                }
                SetFocus(window);
                if state(window).is_null() {
                    return 0;
                }
                let at = hit(window, i32::from(lp as i16));
                let raw = state(window);
                if message == 0x203 {
                    let (start, end) = word_span(&(*raw).text, at);
                    (*raw).anchor = start;
                    (*raw).caret = end;
                    (*raw).word_drag = Some((start, end));
                } else {
                    (*raw).word_drag = None;
                    if GetKeyState(16) >= 0 {
                        (*raw).anchor = at;
                    }
                    (*raw).caret = at;
                }
                (*raw).dragging = true;
                (*raw).drag_x = i32::from(lp as i16);
                (*raw).group = 0;
                (*raw).blink = true;
                SetCapture(window);
                paint(window);
                0
            }
            0x200 => {
                if (*raw).dragging && GetCapture() == window {
                    (*raw).drag_x = i32::from(lp as i16);
                    let at = hit(window, (*raw).drag_x);
                    drag_to(&mut *raw, at);
                    (*raw).blink = true;
                    paint(window);
                }
                0
            }
            0x202 => {
                (*raw).dragging = false;
                (*raw).scroll_drag = None;
                if GetCapture() == window {
                    ReleaseCapture();
                }
                0
            }
            0x1f | 0x215 => {
                (*raw).dragging = false;
                (*raw).scroll_drag = None;
                if message == 0x1f && GetCapture() == window {
                    ReleaseCapture();
                }
                0
            }
            0x300..=0x302 => {
                clipboard(window, message);
                0
            }
            0x303 => {
                if window_record(window).unwrap().style & READ_ONLY == 0 {
                    replace(window, &[], true, 0, false);
                }
                0
            }
            0x100 => {
                let ctrl = GetKeyState(17) < 0;
                let shift = GetKeyState(16) < 0;
                if ctrl {
                    match wp {
                        65 => {
                            (*raw).anchor = 0;
                            (*raw).caret = (*raw).text.len();
                            (*raw).group = 0;
                            (*raw).follow = true;
                            paint(window);
                            return 0;
                        }
                        67 | 88 | 86 => {
                            clipboard(
                                window,
                                match wp {
                                    67 => 0x301,
                                    88 => 0x300,
                                    _ => 0x302,
                                },
                            );
                            return 0;
                        }
                        90 => {
                            return if window_record(window).unwrap().style & READ_ONLY == 0 {
                                SendMessageW(window, 0xc7, 0, 0)
                            } else {
                                0
                            };
                        }
                        _ => {}
                    }
                }
                if wp == 45 && (ctrl || shift) {
                    clipboard(window, if ctrl { 0x301 } else { 0x302 });
                    return 0;
                }
                if wp == 46 && shift {
                    clipboard(window, 0x300);
                    return 0;
                }
                if matches!(wp, 35 | 36 | 37 | 39) {
                    let edit = &mut *raw;
                    let at = match wp {
                        35 => edit.text.len(),
                        36 => 0,
                        37 if !shift && edit.anchor != edit.caret => min(edit.anchor, edit.caret),
                        39 if !shift && edit.anchor != edit.caret => max(edit.anchor, edit.caret),
                        37 => {
                            if ctrl {
                                word(&edit.text, edit.caret, false)
                            } else {
                                previous(&edit.text, edit.caret)
                            }
                        }
                        _ => {
                            if ctrl {
                                word(&edit.text, edit.caret, true)
                            } else {
                                next(&edit.text, edit.caret)
                            }
                        }
                    };
                    edit.caret = at;
                    if !shift {
                        edit.anchor = at;
                    }
                    edit.group = 0;
                    edit.follow = true;
                    edit.blink = true;
                    paint(window);
                } else if wp == 46 && window_record(window).unwrap().style & READ_ONLY == 0 {
                    if (*raw).anchor == (*raw).caret {
                        (*raw).caret = if ctrl {
                            word(&(*raw).text, (*raw).caret, true)
                        } else {
                            next(&(*raw).text, (*raw).caret)
                        };
                    }
                    replace(window, &[], true, 2, false);
                }
                0
            }
            0x102 => {
                if window_record(window).unwrap().style & (READ_ONLY | 0x08000000) != 0 {
                    return 0;
                }
                if GetKeyState(17) < 0 || wp < 32 && wp != 8 {
                    return 0;
                }
                if wp == 8 {
                    if (*raw).anchor == (*raw).caret {
                        (*raw).anchor = previous(&(*raw).text, (*raw).caret);
                    }
                    replace(window, &[], true, 2, false);
                } else if wp <= 65535 {
                    if window_record(window).unwrap().style & 0x2000 == 0 || (48..=57).contains(&wp)
                    {
                        replace(window, &[wp as u16], true, 1, true);
                    }
                }
                0
            }
            _ => DefWindowProcW(window, message, wp, lp),
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetCaretBlinkTime() -> u32 {
    500
}
