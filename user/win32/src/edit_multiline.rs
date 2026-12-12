use super::*;

const SCROLL: i32 = 16;

pub(super) unsafe fn enabled(window: Handle) -> bool {
    unsafe { window_record(window) }.is_some_and(|r| r.style & 4 != 0)
}

/// Store hard line breaks as CRLF, independently of the source file encoding.
pub(super) fn normalize(input: &[u16]) -> Result<Vec<u16>, ()> {
    let mut output = Vec::new();
    output
        .try_reserve(input.len().checked_mul(2).ok_or(())?)
        .map_err(|_| ())?;
    let mut it = input.iter().copied().peekable();
    while let Some(unit) = it.next() {
        if matches!(unit, 10 | 13) {
            if unit == 13 && it.peek() == Some(&10) {
                it.next();
            }
            output.extend_from_slice(&[13, 10]);
        } else {
            output.push(unit);
        }
    }
    Ok(output)
}

fn lines(text: &[u16]) -> Vec<(usize, usize)> {
    let mut rows = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < text.len() {
        if matches!(text[i], 10 | 13) {
            rows.push((start, i));
            i += if text[i] == 13 && text.get(i + 1) == Some(&10) {
                2
            } else {
                1
            };
            start = i;
        } else {
            i += 1;
        }
    }
    rows.push((start, text.len()));
    rows
}

fn wraps(window: Handle) -> bool {
    unsafe { window_record(window) }.is_some_and(|r| r.style & 0x80 == 0)
}
fn rows(window: Handle, edit: &mut Edit) -> Vec<(usize, usize)> {
    if !wraps(window) {
        return lines(&edit.text);
    }
    let (area, _, _, _) = unsafe { layout(window) };
    let space = (area.right - area.left - 2).max(1);
    if edit.wrap_width == space {
        return edit.wrapped.clone();
    }
    let mut result = Vec::new();
    for (mut a, b) in lines(&edit.text) {
        if a == b {
            result.push((a, b));
            continue;
        }
        while a < b {
            if pixel_width(window, &edit.text[a..b]) <= space {
                result.push((a, b));
                break;
            }
            // Binary search actual text extent. Avoid splitting a surrogate
            // pair and prefer a preceding whitespace break when one exists.
            let mut lo = a + 1;
            let mut hi = b;
            while lo < hi {
                let mid = lo + (hi - lo + 1) / 2;
                if pixel_width(window, &edit.text[a..mid]) <= space {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            let mut end = lo;
            if end < b && (0xdc00..=0xdfff).contains(&edit.text[end]) && end > a + 1 {
                end -= 1;
            }
            if end <= a || end == a + 1 && (0xd800..=0xdbff).contains(&edit.text[a]) {
                end = next(&edit.text, a).min(b);
            }
            if let Some(pos) = edit.text[a..end].iter().rposition(|u| matches!(*u, 9 | 32)) {
                end = a + pos + 1;
            }
            result.push((a, end));
            a = end;
        }
    }
    edit.wrap_width = space;
    edit.wrapped = result.clone();
    result
}
fn row_at(rows: &[(usize, usize)], index: usize) -> usize {
    rows.partition_point(|r| r.0 <= index).saturating_sub(1)
}

unsafe fn layout(window: Handle) -> (Rect, i32, bool, bool) {
    let (mut area, height) = unsafe { geometry(window) };
    let style = unsafe { window_record(window) }.map_or(0, |r| r.style);
    let v = style & 0x00200000 != 0;
    let h = style & 0x00100000 != 0;
    if v {
        area.right = (area.right - SCROLL).max(area.left + 1);
    }
    if h {
        area.bottom = (area.bottom - SCROLL).max(1);
    }
    (area, height.max(1), v, h)
}

fn pixel_width(window: Handle, text: &[u16]) -> i32 {
    // Tabs are eight space columns. The text primitive is glyph-based and
    // accepts neither tab stops nor embedded line breaks.
    if text.is_empty() {
        return 0;
    }
    if !text.contains(&9) {
        return width(window, text, false);
    }
    let mut total = 0i32;
    let tab = width(window, &[32; 8], false).max(1);
    for (i, part) in text.split(|u| *u == 9).enumerate() {
        if i > 0 {
            total = total.saturating_add(tab - total % tab);
        }
        total = total.saturating_add(width(window, part, false));
    }
    total
}

fn index_at(window: Handle, text: &[u16], x: i32) -> usize {
    if x <= 0 {
        return 0;
    }
    let tab = width(window, &[32; 8], false).max(1);
    let mut at = 0;
    let mut px = 0;
    while at < text.len() {
        let end = next(text, at);
        let span = if text[at] == 9 {
            tab - px % tab
        } else {
            width(window, &text[at..end], false)
        };
        if x < px + (span + 1) / 2 {
            break;
        }
        px += span;
        at = end;
    }
    at
}

unsafe fn hit_point(window: Handle, edit: &mut Edit, x: i32, y: i32) -> usize {
    let (area, height, _, _) = unsafe { layout(window) };
    let rows = rows(window, edit);
    let row = (edit.first_row + (y.max(0) / height) as usize).min(rows.len() - 1);
    let (a, b) = rows[row];
    a + index_at(window, &edit.text[a..b], x - area.left + edit.horizontal)
}

fn max_width(window: Handle, edit: &mut Edit, rows: &[(usize, usize)]) -> i32 {
    if let Some(width) = edit.maximum_width {
        return width;
    }
    // Measured glyph widths, including tab stops, rather than column counts.
    let measured = rows
        .iter()
        .map(|&(a, b)| pixel_width(window, &edit.text[a..b]))
        .max()
        .unwrap_or(0)
        .saturating_add(4);
    edit.maximum_width = Some(measured);
    measured
}

fn viewport(window: Handle, edit: &mut Edit, rows: &[(usize, usize)], area: Rect, height: i32) {
    let visible = ((area.bottom - area.top) / height).max(1) as usize;
    if edit.follow {
        let row = row_at(rows, edit.caret);
        if row < edit.first_row {
            edit.first_row = row;
        }
        if row >= edit.first_row + visible {
            edit.first_row = row + 1 - visible;
        }
        let (a, b) = rows[row];
        let x = pixel_width(window, &edit.text[a..edit.caret.clamp(a, b)]);
        let w = (area.right - area.left - 2).max(1);
        if x < edit.horizontal {
            edit.horizontal = x;
        }
        if x >= edit.horizontal + w {
            edit.horizontal = x - w + 1;
        }
        edit.follow = false;
    }
    edit.first_row = edit.first_row.min(rows.len().saturating_sub(visible));
    edit.horizontal = if wraps(window) {
        0
    } else {
        edit.horizontal.clamp(
            0,
            (max_width(window, edit, rows) - (area.right - area.left)).max(0),
        )
    };
}

pub(super) unsafe fn paint(window: Handle) {
    unsafe {
        let Some(record) = window_record(window) else {
            return;
        };
        let raw = state(window);
        if raw.is_null() {
            return;
        }
        let mut ps = PaintStruct::new();
        let dc = crate::update::redraw_control(window, &mut ps);
        if dc == 0 {
            return;
        }
        if record.font != 0 {
            SelectObject(dc, record.font);
        }
        let edit = &mut *raw;
        let rows = rows(window, edit);
        let (area, height, v, h) = layout(window);
        let visible = ((area.bottom - area.top) / height).max(1);
        viewport(window, edit, &rows, area, height);
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        FillRect(
            dc,
            &client,
            GetSysColorBrush(if record.style & (READ_ONLY | 0x08000000) != 0 {
                15
            } else {
                5
            }),
        );
        SetBkMode(dc, 1);
        let focused = GetFocus() == window;
        let show_sel = focused || record.style & 0x100 != 0;
        let (sel_a, sel_b) = (min(edit.anchor, edit.caret), max(edit.anchor, edit.caret));
        let tab = width(window, &[32; 8], false).max(1);
        let caret_row = row_at(&rows, edit.caret);
        for (i, &(a, b)) in rows
            .iter()
            .enumerate()
            .skip(edit.first_row)
            .take(visible as usize + 1)
        {
            let y = (i - edit.first_row) as i32 * height;
            if y >= area.bottom {
                break;
            }
            let clip = Rect {
                top: y,
                bottom: min(y + height, area.bottom),
                ..area
            };
            let mut pos = a;
            let mut px = 0i32;
            while pos < b && px - edit.horizontal + area.left < area.right {
                // Draw runs in chunks; only tabs and selection boundaries split runs.
                let mut end = min(pos + 512, b);
                if let Some(offset) = edit.text[pos..end].iter().position(|u| *u == 9) {
                    end = if offset == 0 { pos + 1 } else { pos + offset };
                }
                if show_sel {
                    for boundary in [sel_a, sel_b] {
                        if boundary > pos && boundary < end {
                            end = boundary;
                        }
                    }
                }
                let is_tab = edit.text[pos] == 9;
                let span = if is_tab {
                    tab - px % tab
                } else {
                    width(window, &edit.text[pos..end], false)
                };
                let x = area.left + px - edit.horizontal;
                let highlighted = show_sel && pos >= sel_a && pos < sel_b;
                if highlighted && x + span > area.left {
                    FillRect(
                        dc,
                        &Rect {
                            left: max(x, area.left),
                            right: min(x + span, area.right),
                            ..clip
                        },
                        GetSysColorBrush(13),
                    );
                }
                if !is_tab && x + span > area.left {
                    SetTextColor(dc, GetSysColor(if highlighted { 14 } else { 8 }));
                    let packet = abi::ClippedText {
                        text: abi::Text {
                            x,
                            y,
                            text: edit.text.as_ptr().add(pos) as u64,
                            units: (end - pos) as u32,
                            reserved: 0,
                        },
                        clip,
                    };
                    native(abi::TEXT_CLIPPED, dc as u64, &packet as *const _ as u64, 0);
                }
                px = px.saturating_add(span);
                pos = end;
            }
            if show_sel
                && sel_a <= b
                && sel_b > b
                && edit.text.get(b).is_some_and(|u| matches!(*u, 10 | 13))
                && pos == b
            {
                let x = area.left + px - edit.horizontal;
                if x < area.right && x + 5 > area.left {
                    FillRect(
                        dc,
                        &Rect {
                            left: max(x, area.left),
                            right: min(x + 5, area.right),
                            ..clip
                        },
                        GetSysColorBrush(13),
                    );
                }
            }
            if focused && edit.blink && i == caret_row {
                let x = area.left + pixel_width(window, &edit.text[a..edit.caret.clamp(a, b)])
                    - edit.horizontal;
                if x >= area.left && x < area.right {
                    FillRect(
                        dc,
                        &Rect {
                            left: x,
                            right: x + 1,
                            ..clip
                        },
                        GetSysColorBrush(8),
                    );
                }
            }
        }
        if v && client.right > SCROLL && area.bottom > 2 * SCROLL {
            listview::scrollbar(
                dc,
                Rect {
                    left: area.right,
                    top: 0,
                    right: client.right,
                    bottom: area.bottom,
                },
                true,
                rows.len() as i32,
                visible,
                edit.first_row as i32,
            );
        }
        if h && area.right > 2 * SCROLL {
            listview::scrollbar(
                dc,
                Rect {
                    left: 0,
                    top: area.bottom,
                    right: area.right,
                    bottom: client.bottom,
                },
                false,
                max_width(window, edit, &rows),
                area.right - area.left,
                edit.horizontal,
            );
        }
        if v && h {
            FillRect(
                dc,
                &Rect {
                    left: area.right,
                    top: area.bottom,
                    ..client
                },
                GetSysColorBrush(15),
            );
        }
        EndPaint(window, &ps);
    }
}

pub(super) unsafe fn message(
    window: Handle,
    raw: *mut Edit,
    msg: u32,
    wp: usize,
    lp: isize,
) -> Option<isize> {
    unsafe {
        let edit = &mut *raw;
        match msg {
            0x87 => return Some(0x1 | 0x4 | 0x8 | 0x80),
            0xba => return Some(rows(window, edit).len() as isize),
            0xbb => {
                // EM_LINEINDEX
                let rows = rows(window, edit);
                let i = if wp as i32 == -1 {
                    row_at(&rows, edit.caret)
                } else {
                    wp
                };
                return Some(rows.get(i).map_or(-1, |r| r.0 as isize));
            }
            0xc9 => {
                // EM_LINEFROMCHAR
                let rows = rows(window, edit);
                return Some(row_at(
                    &rows,
                    if wp as i32 == -1 {
                        min(edit.anchor, edit.caret)
                    } else {
                        wp.min(edit.text.len())
                    },
                ) as isize);
            }
            0xc1 => {
                // EM_LINELENGTH
                let rows = rows(window, edit);
                if wp as i32 == -1 {
                    let start = min(edit.anchor, edit.caret);
                    let end = max(edit.anchor, edit.caret);
                    let first = rows[row_at(&rows, start)];
                    let last = rows[row_at(&rows, end)];
                    // Count the unselected prefix and suffix of the boundary
                    // lines. Interior selected lines contribute nothing.
                    return Some(((start - first.0) + last.1).saturating_sub(end) as isize);
                }
                let (a, b) = rows[row_at(&rows, wp.min(edit.text.len()))];
                return Some((b - a) as isize);
            }
            0xce => return Some(edit.first_row as isize),
            0xb7 => {
                edit.follow = true;
                paint(window);
            }
            0xb6 => {
                // EM_LINESCROLL
                let delta = (lp as i32) as isize;
                edit.first_row = edit.first_row.saturating_add_signed(delta);
                edit.horizontal = edit
                    .horizontal
                    .saturating_add((wp as i32).saturating_mul(width(window, &[32], false)))
                    .max(0);
                edit.follow = false;
                paint(window);
                return Some(1);
            }
            0x5 => {
                edit.follow = true;
                paint(window);
            }
            0x201 | 0x203 => {
                if window_record(window).unwrap().style & 0x08000000 != 0 {
                    return Some(0);
                }
                let (x, y) = (i32::from(lp as i16), i32::from((lp >> 16) as i16));
                let (area, height, v, h) = layout(window);
                if v && x >= area.right || h && y >= area.bottom {
                    let vertical = v && x >= area.right;
                    let (total, page, current, position, extent) = if vertical {
                        (
                            rows(window, edit).len() as i32,
                            (area.bottom / height).max(1),
                            edit.first_row as i32,
                            y,
                            area.bottom,
                        )
                    } else {
                        let r = rows(window, edit);
                        (
                            max_width(window, edit, &r),
                            (area.right - area.left).max(1),
                            edit.horizontal,
                            x,
                            area.right,
                        )
                    };
                    let range = (total - page).max(0);
                    if range > 0 {
                        let (a, b) = listview::thumb(total, page, current, 0, extent);
                        let mut capture = false;
                        let value = if position < SCROLL {
                            current - if vertical { 1 } else { 16 }
                        } else if position >= extent - SCROLL {
                            current + if vertical { 1 } else { 16 }
                        } else if position < a {
                            current - page
                        } else if position >= b {
                            current + page
                        } else {
                            let travel = (extent - 2 * SCROLL - (b - a)).max(1);
                            edit.scroll_drag = Some((vertical, position, current, range, travel));
                            capture = true;
                            current
                        };
                        let value = value.clamp(0, range);
                        if vertical {
                            edit.first_row = value as usize;
                        } else {
                            edit.horizontal = value;
                        }
                        edit.follow = false;
                        // Finalize local state before any capture notification.
                        // The paint helper looks up the live window again.
                        if capture {
                            SetCapture(window);
                        }
                        paint(window);
                    }
                    return Some(0);
                }
                SetFocus(window);
                let raw = state(window);
                if raw.is_null() {
                    return Some(0);
                }
                let e = &mut *raw;
                let at = hit_point(window, e, x, y);
                if msg == 0x203 {
                    let (a, b) = word_span(&e.text, at);
                    e.anchor = a;
                    e.caret = b;
                    e.word_drag = Some((a, b));
                } else {
                    if GetKeyState(16) >= 0 {
                        e.anchor = at;
                    }
                    e.caret = at;
                    e.word_drag = None;
                }
                e.dragging = true;
                e.group = 0;
                e.blink = true;
                e.follow = true;
                SetCapture(window);
                paint(window);
            }
            0x200 => {
                if let Some((vertical, origin, start, range, travel)) = edit.scroll_drag {
                    if GetCapture() == window {
                        let position = if vertical {
                            i32::from((lp >> 16) as i16)
                        } else {
                            i32::from(lp as i16)
                        };
                        let value = (start as i64
                            + (position - origin) as i64 * range as i64 / travel as i64)
                            .clamp(0, range as i64) as i32;
                        if vertical {
                            edit.first_row = value as usize;
                        } else {
                            edit.horizontal = value;
                        }
                        edit.follow = false;
                        paint(window);
                    }
                    return Some(0);
                }
                if edit.dragging && GetCapture() == window {
                    let (x, y) = (i32::from(lp as i16), i32::from((lp >> 16) as i16));
                    let (area, _, _, _) = layout(window);
                    if y < 0 {
                        edit.first_row = edit.first_row.saturating_sub(1);
                    }
                    if y >= area.bottom {
                        edit.first_row = edit.first_row.saturating_add(1);
                    }
                    let at = hit_point(window, edit, x, y);
                    drag_to(edit, at);
                    edit.blink = true;
                    edit.follow = true;
                    paint(window);
                }
            }
            0x20a => {
                let steps = ((wp >> 16) as i16 as i32 / 120) * 3;
                edit.first_row = edit.first_row.saturating_add_signed(-steps as isize);
                edit.follow = false;
                paint(window);
            }
            0x100 if matches!(wp, 33 | 34 | 35 | 36 | 38 | 40) => {
                let rows = rows(window, edit);
                let i = row_at(&rows, edit.caret);
                let (a, b) = rows[i];
                let ctrl = GetKeyState(17) < 0;
                let at = match wp {
                    35 if ctrl => edit.text.len(),
                    36 if ctrl => 0,
                    35 => b,
                    36 => a,
                    _ => {
                        let (area, height, _, _) = layout(window);
                        let page = (area.bottom / height).max(1) as usize;
                        let row = match wp {
                            33 => i.saturating_sub(page),
                            34 => (i + page).min(rows.len() - 1),
                            38 => i.saturating_sub(1),
                            _ => (i + 1).min(rows.len() - 1),
                        };
                        let (start, end) = rows[row];
                        let x = pixel_width(window, &edit.text[a..edit.caret.clamp(a, b)]);
                        start + index_at(window, &edit.text[start..end], x)
                    }
                };
                edit.caret = at;
                if GetKeyState(16) >= 0 {
                    edit.anchor = at;
                }
                edit.blink = true;
                edit.group = 0;
                edit.follow = true;
                paint(window);
            }
            0x102 if matches!(wp, 9 | 13) => {
                if window_record(window).unwrap().style & (READ_ONLY | 0x08000000) == 0
                    && GetKeyState(17) >= 0
                {
                    replace(
                        window,
                        if wp == 13 { &[13, 10] } else { &[9] },
                        true,
                        0,
                        true,
                    );
                }
            }
            _ => return None,
        }
        Some(0)
    }
}
