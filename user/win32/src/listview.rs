//! COMCTL32 report-view list control: text columns, rows, selection, notifications,
//! header resizing and scrolling. The application owns the row contents only.
use crate::*;
use alloc::vec::Vec;
use core::{
    cmp::{max, min},
    ptr,
};
use deados_bindings::comctl32::*;

static CLASS: [u16; 14] = wide("SysListView32\0");
const STATES: u32 = LVIS_FOCUSED | LVIS_SELECTED | LVIS_DROPHILITED;
const MAX_COLUMNS: usize = 32;
const MAX_ITEMS: usize = 4096;
const LVS_SINGLESEL: u32 = 4;
const HEADER: i32 = 19;
const SCROLL: i32 = 16;
#[derive(Clone)]
struct Column {
    title: Vec<u16>,
    width: i32,
    format: i32,
    subitem: usize,
}
struct Row {
    selected: bool,
    drop_highlight: bool,
    texts: Vec<Vec<u16>>,
    data: isize,
}
struct View {
    columns: Vec<Column>,
    rows: Vec<Row>,
    anchor: Option<usize>,
    focused: Option<usize>,
    top: usize,
    left: i32,
    row_height: i32,
    extended: u32,
    redraw: bool,
    header_pressed: Option<usize>,
    drag: Option<(usize, i32, i32)>,
    scroll_drag: Option<(bool, i32, i32)>,
}
struct Layout {
    client: Rect,
    body: Rect,
    header: i32,
    vertical: bool,
    horizontal: bool,
    content: i32,
    visible: usize,
}
impl View {
    fn layout(&self, window: Handle, style: u32) -> Layout {
        let mut client = Rect::default();
        unsafe {
            GetClientRect(window, &mut client);
        }
        let header = if style & 0x4000 != 0 {
            0
        } else {
            HEADER.min(client.bottom)
        };
        let content = self.columns.iter().map(|c| c.width).sum::<i32>();
        let mut vertical = self.rows.len() as i32 * self.row_height > client.bottom - header;
        let mut horizontal = content > client.right - if vertical { SCROLL } else { 0 };
        if horizontal && self.rows.len() as i32 * self.row_height > client.bottom - header - SCROLL
        {
            vertical = true;
        }
        if vertical && content > client.right - SCROLL {
            horizontal = true;
        }
        let right = (client.right - if vertical { SCROLL } else { 0 }).max(0);
        let bottom = (client.bottom - if horizontal { SCROLL } else { 0 }).max(header);
        Layout {
            client,
            body: Rect {
                left: 0,
                top: header,
                right,
                bottom,
            },
            header,
            vertical,
            horizontal,
            content,
            visible: ((bottom - header) / self.row_height).max(1) as usize,
        }
    }
    fn clamp(&mut self, l: &Layout) {
        self.top = self.top.min(self.rows.len().saturating_sub(l.visible));
        self.left = self.left.clamp(0, (l.content - l.body.right).max(0));
    }
    fn ensure(&mut self, row: usize, l: &Layout) {
        if row < self.top {
            self.top = row;
        } else if row >= self.top + l.visible {
            self.top = row + 1 - l.visible;
        }
        self.clamp(l);
    }
    fn flags(&self, row: usize) -> u32 {
        u32::from(self.focused == Some(row))
            | (u32::from(self.rows[row].drop_highlight) * LVIS_DROPHILITED)
            | if self.rows[row].selected {
                LVIS_SELECTED
            } else {
                0
            }
    }
}
unsafe fn state(window: Handle) -> *mut View {
    if unsafe { window_record(window) }.is_none() {
        return ptr::null_mut();
    }
    unsafe { GetWindowLongPtrW(window, 0) as *mut View }
}
pub(crate) unsafe fn register() -> bool {
    for i in 0..crate::CLASS_CAPACITY {
        let class = unsafe { (&raw const CLASSES).cast::<Class>().add(i).read() };
        if class.procedure.is_some() && unsafe { equal(class.name.as_ptr(), CLASS.as_ptr()) } {
            return true;
        }
    }
    unsafe {
        RegisterClassExW(&WindowClass {
            size: core::mem::size_of::<WindowClass>() as u32,
            style: 8,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 8,
            instance: GetModuleHandleW(ptr::null()),
            icon: 0,
            cursor: 0,
            background: GetSysColorBrush(5),
            menu_name: ptr::null(),
            class_name: CLASS.as_ptr(),
            small_icon: 0,
        }) != 0
    }
}
fn text(p: *const u16) -> Result<Vec<u16>, u32> {
    if p as usize == usize::MAX {
        return Err(50);
    }
    if p.is_null() {
        return Ok(Vec::new());
    }
    let text = unsafe { process::units(p, 512) }.ok_or(87u32)?;
    let mut result = Vec::new();
    result.try_reserve_exact(text.len()).map_err(|_| 8u32)?;
    result.extend_from_slice(text);
    Ok(result)
}
unsafe fn copy_text(out: *mut u16, cap: i32, source: &[u16]) -> usize {
    if out.is_null() || cap <= 0 {
        return 0;
    }
    let len = source.len().min(cap as usize - 1);
    unsafe {
        ptr::copy_nonoverlapping(source.as_ptr(), out, len);
        out.add(len).write(0);
    }
    len
}
fn fail(error: u32, ret: isize) -> isize {
    unsafe { SetLastError(error) };
    ret
}
unsafe fn repaint(window: Handle) {
    let p = unsafe { state(window) };
    if !p.is_null() && unsafe { (*p).redraw } {
        unsafe {
            InvalidateRect(window, ptr::null(), 0);
        }
    }
}
unsafe fn notify(
    window: Handle,
    code: u32,
    item: i32,
    sub: i32,
    old: u32,
    new: u32,
    point: Point,
    data: isize,
) {
    if let Some(record) = unsafe { window_record(window) } {
        let note = ListNotification {
            header: NotifyHeader {
                window: window as deados_bindings::Handle,
                id: record.control_id,
                code,
            },
            item,
            subitem: sub,
            old_state: old,
            new_state: new,
            changed: if old != new { LVIF_STATE } else { 0 },
            point: deados_bindings::Point {
                x: point.x,
                y: point.y,
            },
            parameter: data,
        };
        unsafe {
            if code == (-3i32) as u32 || code == (-5i32) as u32 {
                let activation = ListActivation {
                    notification: note,
                    key_flags: u32::from(GetKeyState(18) < 0)
                        | (u32::from(GetKeyState(17) < 0) << 1)
                        | (u32::from(GetKeyState(16) < 0) << 2),
                };
                SendMessageW(
                    record.parent,
                    0x4e,
                    record.control_id,
                    (&raw const activation) as isize,
                );
            } else {
                SendMessageW(
                    record.parent,
                    0x4e,
                    record.control_id,
                    (&raw const note) as isize,
                );
            }
        }
    }
}
// Commit the state before notifying the parent. Its handler can query
// the whole selection, change it again or destroy the control.
unsafe fn selection(
    window: Handle,
    focus: Option<usize>,
    anchor: Option<usize>,
    drop_change: Option<(usize, bool)>,
    selected: impl Fn(usize, bool) -> bool,
) -> isize {
    let p = unsafe { state(window) };
    if p.is_null() {
        return 0;
    }
    let changes = {
        let v = unsafe { &mut *p };
        let mut changes = Vec::new();
        for (i, row) in v.rows.iter().enumerate() {
            let before = v.flags(i);
            let highlighted = match drop_change {
                Some((target, true)) => i == target,
                Some((target, false)) if target == usize::MAX || target == i => false,
                _ => row.drop_highlight,
            };
            let after = u32::from(focus == Some(i))
                | (u32::from(highlighted) * LVIS_DROPHILITED)
                | if selected(i, row.selected) {
                    LVIS_SELECTED
                } else {
                    0
                };
            if before != after {
                if changes.try_reserve(1).is_err() {
                    return fail(8, 0);
                }
                changes.push((i, before, after, row.data));
            }
        }
        for &(i, _, after, _) in &changes {
            v.rows[i].drop_highlight = after & LVIS_DROPHILITED != 0;
            v.rows[i].selected = after & LVIS_SELECTED != 0;
        }
        v.anchor = anchor;
        let focus_changed = v.focused != focus;
        v.focused = focus;
        if let Some(i) = focus.filter(|_| drop_change.is_none() || focus_changed) {
            let l = v.layout(window, unsafe { window_record(window) }.unwrap().style);
            v.ensure(i, &l);
        }
        changes
    };
    unsafe { repaint(window) };
    for (i, old, new, data) in changes {
        if unsafe { state(window) } != p {
            break;
        }
        unsafe {
            notify(
                window,
                LVN_ITEMCHANGED,
                i as i32,
                0,
                old,
                new,
                Point { x: 0, y: 0 },
                data,
            );
        }
    }
    1
}

unsafe fn set_state(window: Handle, index: usize, mask: u32, value: u32) -> isize {
    unsafe {
        let v = &*state(window);
        let all = index == usize::MAX;
        let single = window_record(window).unwrap().style & LVS_SINGLESEL != 0;
        let set = mask & value;
        if all
            && (set & (LVIS_FOCUSED | LVIS_DROPHILITED) != 0 || single && set & LVIS_SELECTED != 0)
        {
            return fail(50, 0);
        }
        let focus = if set & LVIS_FOCUSED != 0 {
            Some(index)
        } else if mask & LVIS_FOCUSED != 0 && (all || v.focused == Some(index)) {
            None
        } else {
            v.focused
        };
        let anchor = if set & LVIS_FOCUSED != 0 {
            focus
        } else if all && mask & LVIS_SELECTED != 0 {
            None
        } else {
            v.anchor
        };
        let drop_change =
            (mask & LVIS_DROPHILITED != 0).then_some((index, set & LVIS_DROPHILITED != 0));
        selection(window, focus, anchor, drop_change, |i, was| {
            if mask & LVIS_SELECTED == 0 {
                was
            } else if all || i == index {
                set & LVIS_SELECTED != 0
            } else {
                was && !(single && set & LVIS_SELECTED != 0)
            }
        })
    }
}

unsafe fn choose(window: Handle, row: Option<usize>, keyboard: bool, context: bool) {
    unsafe {
        let p = state(window);
        if p.is_null() {
            return;
        }
        let v = &*p;
        let multi = window_record(window).unwrap().style & LVS_SINGLESEL == 0;
        let ctrl = multi && !context && GetKeyState(17) < 0;
        let shift = multi && !context && GetKeyState(16) < 0;
        if let Some(i) = row {
            if i >= v.rows.len() {
                return;
            }
            if context && v.rows[i].selected || keyboard && ctrl && !shift {
                selection(window, row, v.anchor, None, |_, was| was);
            } else if shift {
                let anchor = v.anchor.or(v.focused).unwrap_or(i);
                selection(window, row, Some(anchor), None, |j, was| {
                    (ctrl && was) || (min(anchor, i)..=max(anchor, i)).contains(&j)
                });
            } else {
                selection(window, row, row, None, |j, was| (i == j) ^ (ctrl && was));
            }
        } else if !ctrl {
            selection(window, None, None, None, |_, _| false);
        }
    }
}

unsafe fn fill(dc: Handle, r: Rect, color: i32) {
    unsafe {
        FillRect(dc, &r, GetSysColorBrush(color));
    }
}
unsafe fn text_cell(dc: Handle, text: &[u16], mut r: Rect, align: i32, color: i32, bg: i32) {
    r.left += 4;
    r.right -= 4;
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    unsafe {
        SetTextColor(dc, GetSysColor(color));
        SetBkColor(dc, GetSysColor(bg));
        SetBkMode(dc, 1);
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut r,
            0x20 | 4
                | 0x800
                | 0x8000
                | if align == 1 {
                    2
                } else if align == 2 {
                    1
                } else {
                    0
                },
        );
    }
}
pub(crate) fn thumb(total: i32, visible: i32, value: i32, start: i32, end: i32) -> (i32, i32) {
    let track = (end - start - 2 * SCROLL).max(1);
    let length = (track * visible / max(1, total)).clamp(8.min(track), track);
    let offset = (track - length) * value / max(1, total - visible);
    (start + SCROLL + offset, start + SCROLL + offset + length)
}
pub(crate) unsafe fn scrollbar(
    dc: Handle,
    strip: Rect,
    vertical: bool,
    total: i32,
    visible: i32,
    value: i32,
) {
    unsafe {
        // Classic stippled scrollbar track. Submit one packed DIB rather than
        // thousands of per-pixel drawing calls.
        fill(dc, strip, 15);
        let width = (strip.right - strip.left).max(0) as usize;
        let height = (strip.bottom - strip.top).max(0) as usize;
        let mut pixels = Vec::new();
        if width > 0
            && height > 0
            && width <= 8192
            && height <= 8192
            && pixels.try_reserve_exact(width * height).is_ok()
        {
            let colors = abi::system_colors_rgb(geometry::appearance());
            for y in 0..height {
                for x in 0..width {
                    pixels.push(colors[if (x + y) & 1 == 0 { 15 } else { 20 }]);
                }
            }
            dib(dc, strip.left, strip.top, width, height, &pixels);
        }
        let (start, end) = if vertical {
            (strip.top, strip.bottom)
        } else {
            (strip.left, strip.right)
        };
        let enabled = total > visible;
        let (a, b) = thumb(total, visible, value, start, end);
        let part = |a, b| {
            if vertical {
                Rect {
                    top: a,
                    bottom: b,
                    ..strip
                }
            } else {
                Rect {
                    left: a,
                    right: b,
                    ..strip
                }
            }
        };
        for (r, first) in [
            (part(start, start + SCROLL), true),
            (part(end - SCROLL, end), false),
        ] {
            fill(dc, r, 15);
            let inner = controls::edge(dc, r, 20, 21);
            controls::edge(dc, inner, 22, 16);
            let cx = (r.left + r.right) / 2;
            let cy = (r.top + r.bottom) / 2;
            for i in 0..4 {
                let offset = if first { i - 2 } else { 1 - i };
                let px = if vertical {
                    Rect {
                        left: cx - i,
                        top: cy + offset,
                        right: cx + i + 1,
                        bottom: cy + offset + 1,
                    }
                } else {
                    Rect {
                        left: cx + offset,
                        top: cy - i,
                        right: cx + offset + 1,
                        bottom: cy + i + 1,
                    }
                };
                fill(dc, px, if enabled { 18 } else { 17 });
            }
        }
        if enabled {
            fill(dc, part(a, b), 15);
            let inner = controls::edge(dc, part(a, b), 20, 21);
            controls::edge(dc, inner, 22, 16);
        }
    }
}
unsafe fn paint(window: Handle) {
    let p = unsafe { state(window) };
    if p.is_null() {
        return;
    }
    let record = unsafe { window_record(window) }.unwrap();
    unsafe {
        let v = &*p;
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc == 0 {
            return;
        }
        let old = SelectObject(
            dc,
            if record.font == 0 {
                GetStockObject(17)
            } else {
                record.font
            },
        );
        let l = v.layout(window, record.style);
        fill(dc, l.client, 5);
        if l.header != 0 {
            fill(
                dc,
                Rect {
                    left: 0,
                    top: 0,
                    right: l.body.right,
                    bottom: l.header,
                },
                15,
            );
            let mut x = -v.left;
            for col in &v.columns {
                let cell = Rect {
                    left: x.max(0),
                    top: 0,
                    right: (x + col.width).min(l.body.right),
                    bottom: l.header,
                };
                if cell.right > cell.left {
                    controls::edge(dc, cell, 20, 21);
                    text_cell(dc, &col.title, cell, col.format, 18, 15);
                }
                x += col.width;
            }
            if x < l.body.right {
                controls::edge(
                    dc,
                    Rect {
                        left: x.max(0),
                        top: 0,
                        right: l.body.right,
                        bottom: l.header,
                    },
                    20,
                    21,
                );
            }
        }
        let focus = GetFocus() == window;
        for i in v.top..min(v.rows.len(), v.top + l.visible + 1) {
            let y = l.header + (i - v.top) as i32 * v.row_height;
            if y >= l.body.bottom {
                break;
            }
            let row = Rect {
                left: 0,
                top: y,
                right: l.body.right,
                bottom: (y + v.row_height).min(l.body.bottom),
            };
            let selected = v.rows[i].drop_highlight
                || (v.rows[i].selected && (focus || record.style & 8 != 0));
            let active = focus || v.rows[i].drop_highlight;
            let full = v.extended & LVS_EX_FULLROWSELECT != 0;
            if selected && full {
                fill(dc, row, if active { 13 } else { 15 });
            }
            let mut x = -v.left;
            for (column, col) in v.columns.iter().enumerate() {
                let cell = Rect {
                    left: x.max(0),
                    right: (x + col.width).min(l.body.right),
                    ..row
                };
                x += col.width;
                if cell.right <= cell.left {
                    continue;
                }
                let highlighted = selected && (full || column == 0);
                if highlighted && !full {
                    fill(dc, cell, if active { 13 } else { 15 });
                }
                let text = v.rows[i]
                    .texts
                    .get(col.subitem)
                    .map_or(&[][..], |t| t.as_slice());
                text_cell(
                    dc,
                    text,
                    cell,
                    col.format,
                    if highlighted && active { 14 } else { 8 },
                    if highlighted {
                        if active { 13 } else { 15 }
                    } else {
                        5
                    },
                );
            }
            if focus && v.focused == Some(i) {
                let r = Rect {
                    right: if full {
                        row.right
                    } else {
                        v.columns
                            .first()
                            .map_or(row.right, |c| c.width.min(row.right))
                    },
                    ..row
                };
                native(abi::FOCUS_RECT, dc as u64, (&raw const r) as u64, 0);
            }
        }
        if l.vertical {
            scrollbar(
                dc,
                Rect {
                    left: l.body.right,
                    top: l.header,
                    right: l.client.right,
                    bottom: l.body.bottom,
                },
                true,
                v.rows.len() as i32,
                l.visible as i32,
                v.top as i32,
            );
        }
        if l.horizontal {
            scrollbar(
                dc,
                Rect {
                    left: 0,
                    top: l.body.bottom,
                    right: l.body.right,
                    bottom: l.client.bottom,
                },
                false,
                l.content,
                l.body.right,
                v.left,
            );
        }
        if l.horizontal && l.vertical {
            fill(
                dc,
                Rect {
                    left: l.body.right,
                    top: l.body.bottom,
                    right: l.client.right,
                    bottom: l.client.bottom,
                },
                15,
            );
        }
        if old != 0 {
            SelectObject(dc, old);
        }
        EndPaint(window, &ps);
    }
}
// Body notifications identify the actual column, not a header resize grip.
fn body_subitem(v: &View, x: i32) -> i32 {
    let mut left = -v.left;
    for column in &v.columns {
        let right = left + column.width;
        if x >= left && x < right {
            return column.subitem as i32;
        }
        left = right;
    }
    0
}
fn header_hit(v: &View, x: i32) -> Option<(usize, bool)> {
    let mut left = -v.left;
    for (i, c) in v.columns.iter().enumerate() {
        let right = left + c.width;
        if (x - right).abs() <= 3 {
            return Some((i, true));
        }
        if x >= left && x < right {
            return Some((i, false));
        }
        left = right;
    }
    None
}
unsafe fn update_text(v: &mut View, row: usize, sub: usize, value: Vec<u16>) -> Result<(), u32> {
    if sub >= MAX_COLUMNS || row >= v.rows.len() {
        return Err(87);
    }
    let texts = &mut v.rows[row].texts;
    if sub >= texts.len() {
        texts.try_reserve(sub + 1 - texts.len()).map_err(|_| 8u32)?;
        texts.resize_with(sub + 1, Vec::new);
    }
    texts[sub] = value;
    Ok(())
}
unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x81 {
            let Some(record) = window_record(window) else {
                return 0;
            };
            if record.style & 3 != 1 || record.style & (0x10 | 0x20 | 0x1000 | 0x400) != 0 {
                SetLastError(50);
                return 0;
            }
            let data = HeapAlloc(GetProcessHeap(), 0, core::mem::size_of::<View>()).cast::<View>();
            if data.is_null() {
                return 0;
            }
            data.write(View {
                columns: Vec::new(),
                rows: Vec::new(),
                anchor: None,
                focused: None,
                top: 0,
                left: 0,
                row_height: 16,
                extended: 0,
                redraw: true,
                header_pressed: None,
                drag: None,
                scroll_drag: None,
            });
            SetWindowLongPtrW(window, 0, data as isize);
            return 1;
        }
        let p = state(window);
        if p.is_null() {
            return DefWindowProcW(window, msg, wp, lp);
        }
        if msg == 0x30 {
            let result = controls::control_font(window, msg, wp, lp).unwrap_or(0);
            if let Some(dc) = controls::FontDc::new(window) {
                let mut size = Size::default();
                let letter = [65u16];
                if GetTextExtentPoint32W(dc.handle, letter.as_ptr(), 1, &mut size) != 0 {
                    (*p).row_height = (size.height + 3).max(15);
                }
            }
            return result;
        }
        if let Some(result) = controls::control_font(window, msg, wp, lp) {
            return result;
        }
        let style = window_record(window).unwrap().style;
        match msg {
            0x82 => {
                ptr::drop_in_place(p);
                HeapFree(GetProcessHeap(), 0, p.cast());
                SetWindowLongPtrW(window, 0, 0);
                0
            }
            0x87 => 1,
            0x14 => 1,
            0x0f => {
                paint(window);
                0
            }
            0xb => {
                (*p).redraw = wp != 0;
                if wp != 0 {
                    repaint(window);
                }
                0
            }
            7 | 8 | 5 => {
                let l = (*p).layout(window, style);
                (*p).clamp(&l);
                repaint(window);
                0
            }
            LVM_INSERTCOLUMNW => {
                if lp == 0 {
                    return fail(87, -1);
                }
                let c = &*(lp as *const ListColumn);
                if c.mask & !15 != 0 {
                    return fail(50, -1);
                }
                if (*p).columns.len() >= MAX_COLUMNS {
                    return fail(8, -1);
                }
                let width = if c.mask & LVCF_WIDTH != 0 {
                    c.width
                } else {
                    80
                };
                if !(1..=2048).contains(&width) {
                    return fail(87, -1);
                }
                let format = if c.mask & LVCF_FMT != 0 { c.format } else { 0 };
                if !(0..=2).contains(&format) {
                    return fail(50, -1);
                }
                let index = wp.min((*p).columns.len());
                let subitem = if c.mask & LVCF_SUBITEM != 0 {
                    c.subitem as usize
                } else {
                    index
                };
                if subitem >= MAX_COLUMNS {
                    return fail(87, -1);
                }
                let title = if c.mask & LVCF_TEXT != 0 {
                    match text(c.text) {
                        Ok(t) => t,
                        Err(e) => return fail(e, -1),
                    }
                } else {
                    Vec::new()
                };
                if (*p).columns.try_reserve(1).is_err() {
                    return fail(8, -1);
                }
                (*p).columns.insert(
                    index,
                    Column {
                        title,
                        width,
                        format,
                        subitem,
                    },
                );
                repaint(window);
                index as isize
            }
            LVM_DELETECOLUMN => {
                if wp >= (*p).columns.len() {
                    return 0;
                }
                (*p).columns.remove(wp);
                let l = (*p).layout(window, style);
                (*p).clamp(&l);
                repaint(window);
                1
            }
            LVM_GETCOLUMNWIDTH => (&(*p).columns).get(wp).map_or(0, |c| c.width as isize),
            LVM_SETCOLUMNWIDTH => {
                if !(1..=2048).contains(&(lp as i32)) {
                    return fail(50, 0);
                }
                if let Some(c) = (&mut (*p).columns).get_mut(wp) {
                    c.width = lp as i32;
                    let l = (*p).layout(window, style);
                    (*p).clamp(&l);
                    repaint(window);
                    1
                } else {
                    0
                }
            }
            LVM_GETCOLUMNW => {
                if lp == 0 {
                    return 0;
                }
                let Some(c) = (&(*p).columns).get(wp) else {
                    return 0;
                };
                let out = &mut *(lp as *mut ListColumn);
                if out.mask & !15 != 0 {
                    return fail(50, 0);
                }
                if out.mask & LVCF_FMT != 0 {
                    out.format = c.format;
                }
                if out.mask & LVCF_WIDTH != 0 {
                    out.width = c.width;
                }
                if out.mask & LVCF_SUBITEM != 0 {
                    out.subitem = c.subitem as i32;
                }
                if out.mask & LVCF_TEXT != 0 {
                    copy_text(out.text, out.text_max, &c.title);
                }
                1
            }
            LVM_INSERTITEMW => {
                if lp == 0 {
                    return fail(87, -1);
                }
                let item = &*(lp as *const ListItem);
                if item.mask & !(LVIF_TEXT | LVIF_PARAM | LVIF_STATE) != 0
                    || item.subitem != 0
                    || (item.mask & LVIF_STATE != 0 && item.state_mask & !STATES != 0)
                {
                    return fail(50, -1);
                }
                if (*p).rows.len() >= MAX_ITEMS {
                    return fail(8, -1);
                }
                let mut texts = Vec::new();
                if item.mask & LVIF_TEXT != 0 {
                    match text(item.text) {
                        Ok(t) => {
                            if texts.try_reserve(1).is_err() {
                                return fail(8, -1);
                            }
                            texts.push(t);
                        }
                        Err(e) => return fail(e, -1),
                    }
                }
                if (*p).rows.try_reserve(1).is_err() {
                    return fail(8, -1);
                }
                let index = (item.item.max(0) as usize).min((*p).rows.len());
                (*p).rows.insert(
                    index,
                    Row {
                        selected: false,
                        drop_highlight: false,
                        texts,
                        data: if item.mask & LVIF_PARAM != 0 {
                            item.parameter
                        } else {
                            0
                        },
                    },
                );
                for slot in [&raw mut (*p).anchor, &raw mut (*p).focused] {
                    if let Some(i) = *slot {
                        if i >= index {
                            *slot = Some(i + 1);
                        }
                    }
                }
                if item.mask & LVIF_STATE != 0 && item.state_mask & STATES != 0 {
                    set_state(window, index, item.state_mask, item.state);
                } else {
                    repaint(window);
                }
                index as isize
            }
            LVM_SETITEMW | LVM_SETITEMTEXTW => {
                if lp == 0 {
                    return 0;
                }
                let item = &*(lp as *const ListItem);
                let index = if msg == LVM_SETITEMTEXTW {
                    wp
                } else {
                    item.item as usize
                };
                if index >= (*p).rows.len() {
                    return 0;
                }
                let mask = if msg == LVM_SETITEMTEXTW {
                    LVIF_TEXT
                } else {
                    item.mask
                };
                if mask & !(LVIF_TEXT | LVIF_PARAM | LVIF_STATE) != 0
                    || (mask & LVIF_STATE != 0 && item.state_mask & !STATES != 0)
                {
                    return fail(50, 0);
                }
                if mask & LVIF_TEXT != 0 {
                    let value = match text(item.text) {
                        Ok(t) => t,
                        Err(e) => return fail(e, 0),
                    };
                    if let Err(e) = update_text(&mut *p, index, item.subitem as usize, value) {
                        return fail(e, 0);
                    }
                }
                if mask & LVIF_PARAM != 0 {
                    (&mut (*p).rows)[index].data = item.parameter;
                }
                if mask & LVIF_STATE != 0 {
                    return set_state(window, index, item.state_mask, item.state);
                } else {
                    repaint(window);
                }
                1
            }
            LVM_GETITEMW | LVM_GETITEMTEXTW => {
                if lp == 0 {
                    return 0;
                }
                let item = &mut *(lp as *mut ListItem);
                let index = if msg == LVM_GETITEMTEXTW {
                    wp
                } else {
                    item.item as usize
                };
                let Some(row) = (&(*p).rows).get(index) else {
                    return 0;
                };
                let mask = if msg == LVM_GETITEMTEXTW {
                    LVIF_TEXT
                } else {
                    item.mask
                };
                if mask & !(LVIF_TEXT | LVIF_PARAM | LVIF_STATE) != 0
                    || (mask & LVIF_STATE != 0 && item.state_mask & !STATES != 0)
                {
                    return fail(50, 0);
                }
                let count = if mask & LVIF_TEXT != 0 {
                    copy_text(
                        item.text,
                        item.text_max,
                        row.texts
                            .get(item.subitem as usize)
                            .map_or(&[][..], |v| v.as_slice()),
                    )
                } else {
                    0
                };
                if mask & LVIF_PARAM != 0 {
                    item.parameter = row.data;
                }
                if mask & LVIF_STATE != 0 {
                    item.state = (*p).flags(index) & item.state_mask;
                }
                if msg == LVM_GETITEMTEXTW {
                    count as isize
                } else {
                    1
                }
            }
            LVM_SUBITEMHITTEST => {
                if wp != 0 || lp == 0 {
                    return fail(if wp != 0 { 50 } else { 87 }, -1);
                }
                // wParam == 0 only guarantees the prefix through iSubItem.
                let hit = lp as *mut ListHitTest;
                let x = (*hit).point.x;
                let y = (*hit).point.y;
                let v = &*p;
                let l = v.layout(window, style);
                let mut flags = if x < 0 {
                    LVHT_TOLEFT
                } else if x >= l.client.right {
                    LVHT_TORIGHT
                } else {
                    0
                };
                flags |= if y < 0 {
                    LVHT_ABOVE
                } else if y >= l.client.bottom {
                    LVHT_BELOW
                } else {
                    0
                };
                (*hit).item = -1;
                (*hit).subitem = -1;
                if flags == 0 {
                    flags = LVHT_NOWHERE;
                    if y >= l.header
                        && y < l.body.bottom
                        && x < l.body.right
                        && x < l.content - v.left
                    {
                        let index = v.top + ((y - l.header) / v.row_height) as usize;
                        if index < v.rows.len() {
                            flags = LVHT_ONITEMLABEL;
                            (*hit).item = index as i32;
                            (*hit).subitem = body_subitem(v, x);
                        }
                    }
                }
                (*hit).flags = flags;
                (*hit).item as isize
            }
            LVM_GETITEMCOUNT => (*p).rows.len() as isize,
            LVM_GETSELECTEDCOUNT => (*p).rows.iter().filter(|row| row.selected).count() as isize,
            LVM_GETNEXTITEM => {
                if lp & !3 != 0 {
                    return fail(50, -1);
                }
                let start = if wp == usize::MAX {
                    0
                } else {
                    wp.saturating_add(1)
                };
                (start..(*p).rows.len())
                    .find(|i| (*p).flags(*i) & lp as u32 == lp as u32)
                    .map_or(-1, |i| i as isize)
            }
            LVM_GETITEMSTATE => {
                if wp < (*p).rows.len() {
                    ((*p).flags(wp) & lp as u32) as isize
                } else {
                    0
                }
            }
            LVM_SETITEMSTATE => {
                if lp == 0 {
                    return 0;
                }
                let item = &*(lp as *const ListItem);
                if item.state_mask & !STATES != 0 {
                    return fail(50, 0);
                }
                if wp != usize::MAX && wp >= (*p).rows.len() {
                    return 0;
                }
                set_state(window, wp, item.state_mask, item.state)
            }
            LVM_DELETEITEM => {
                if wp >= (*p).rows.len() {
                    return 0;
                }
                (*p).rows.remove(wp);
                for slot in [&raw mut (*p).anchor, &raw mut (*p).focused] {
                    *slot = (*slot).and_then(|i| {
                        if i == wp {
                            None
                        } else {
                            Some(i - usize::from(i > wp))
                        }
                    });
                }
                let l = (*p).layout(window, style);
                (*p).clamp(&l);
                repaint(window);
                1
            }
            LVM_DELETEALLITEMS => {
                (*p).rows.clear();
                (*p).anchor = None;
                (*p).focused = None;
                (*p).top = 0;
                repaint(window);
                1
            }
            LVM_ENSUREVISIBLE => {
                if wp >= (*p).rows.len() {
                    return 0;
                }
                let l = (*p).layout(window, style);
                (*p).ensure(wp, &l);
                repaint(window);
                1
            }
            LVM_SETEXTENDEDLISTVIEWSTYLE => {
                let old = (*p).extended;
                let mask = if wp == 0 { u32::MAX } else { wp as u32 };
                if (lp as u32 & mask) & !LVS_EX_FULLROWSELECT != 0 {
                    return fail(50, old as isize);
                }
                (*p).extended = (old & !mask) | (lp as u32 & mask);
                repaint(window);
                old as isize
            }
            LVM_GETEXTENDEDLISTVIEWSTYLE => (*p).extended as isize,
            0x205 => {
                let (x, y) = (i32::from(lp as i16), i32::from((lp >> 16) as i16));
                let l = (*p).layout(window, style);
                if x >= 0 && x < l.body.right && y >= l.header && y < l.body.bottom {
                    let index = (*p).top + ((y - l.header) / (*p).row_height) as usize;
                    if index < (*p).rows.len() {
                        SetFocus(window);
                        choose(window, Some(index), false, true);
                        let p = state(window);
                        if !p.is_null() && index < (*p).rows.len() {
                            notify(
                                window,
                                (-5i32) as u32,
                                index as i32,
                                body_subitem(&*p, x),
                                0,
                                0,
                                Point { x, y },
                                (&(*p).rows)[index].data,
                            );
                        }
                    }
                }
                0
            }
            0x201 | 0x203 => {
                let (x, y) = (i32::from(lp as i16), i32::from((lp >> 16) as i16));
                let l = (*p).layout(window, style);
                if y < l.header && x < l.body.right {
                    if let Some((column, resize)) = header_hit(&*p, x) {
                        if resize {
                            (*p).drag = Some((column, x, (&(*p).columns)[column].width));
                            SetCapture(window);
                        } else {
                            (*p).header_pressed = Some(column);
                            SetCapture(window);
                        }
                    }
                    return 0;
                }
                if l.vertical && x >= l.body.right && y >= l.header && y < l.body.bottom {
                    let (a, b) = thumb(
                        (*p).rows.len() as i32,
                        l.visible as i32,
                        (*p).top as i32,
                        l.header,
                        l.body.bottom,
                    );
                    if y >= a && y < b && y >= l.header + SCROLL && y < l.body.bottom - SCROLL {
                        (*p).scroll_drag = Some((true, y, (*p).top as i32));
                        SetCapture(window);
                        return 0;
                    }
                    let top = (*p).top;
                    (*p).top = if y < l.header + SCROLL {
                        top.saturating_sub(1)
                    } else if y >= l.body.bottom - SCROLL {
                        top + 1
                    } else if y < a {
                        top.saturating_sub(l.visible)
                    } else if y >= b {
                        top + l.visible
                    } else {
                        top
                    };
                    (*p).clamp(&l);
                    repaint(window);
                    return 0;
                }
                if l.horizontal && y >= l.body.bottom && x < l.body.right {
                    let (a, b) = thumb(l.content, l.body.right, (*p).left, 0, l.body.right);
                    if x >= a && x < b && x >= SCROLL && x < l.body.right - SCROLL {
                        (*p).scroll_drag = Some((false, x, (*p).left));
                        SetCapture(window);
                        return 0;
                    }
                    let left = (*p).left;
                    (*p).left = if x < SCROLL {
                        left - 16
                    } else if x >= l.body.right - SCROLL {
                        left + 16
                    } else if x < a {
                        left - l.body.right
                    } else if x >= b {
                        left + l.body.right
                    } else {
                        left
                    };
                    (*p).clamp(&l);
                    repaint(window);
                    return 0;
                }
                if y >= l.header && y < l.body.bottom && x < l.body.right {
                    let index = (*p).top + ((y - l.header) / (*p).row_height) as usize;
                    let row = (index < (*p).rows.len()).then_some(index);
                    SetFocus(window);
                    choose(window, row, false, false);
                    if msg == 0x203 {
                        let p = state(window);
                        if !p.is_null() && index < (*p).rows.len() {
                            notify(
                                window,
                                (-3i32) as u32,
                                index as i32,
                                header_hit(&*p, x).map_or(0, |(column, _)| {
                                    (&(*p).columns)[column].subitem as i32
                                }),
                                0,
                                0,
                                Point { x, y },
                                (&(*p).rows)[index].data,
                            );
                        }
                    }
                }
                0
            }
            0x200 => {
                if let Some((vertical, start, origin)) = (*p).scroll_drag {
                    let l = (*p).layout(window, style);
                    let (total, visible, point, begin, end) = if vertical {
                        (
                            (*p).rows.len() as i32,
                            l.visible as i32,
                            i32::from((lp >> 16) as i16),
                            l.header,
                            l.body.bottom,
                        )
                    } else {
                        (
                            l.content,
                            l.body.right,
                            i32::from(lp as i16),
                            0,
                            l.body.right,
                        )
                    };
                    let (a, b) = thumb(total, visible, origin, begin, end);
                    let travel = (end - begin - 2 * SCROLL - (b - a)).max(1);
                    let extent = (total - visible).max(0);
                    let value = (origin + (point - start) * extent / travel).clamp(0, extent);
                    if vertical {
                        (*p).top = value as usize;
                    } else {
                        (*p).left = value;
                    }
                    (*p).clamp(&l);
                    repaint(window);
                } else if let Some((column, start, width)) = (*p).drag {
                    let x = i32::from(lp as i16);
                    if let Some(c) = (&mut (*p).columns).get_mut(column) {
                        c.width = (width + x - start).clamp(24, 2048);
                    }
                    let l = (*p).layout(window, style);
                    (*p).clamp(&l);
                    repaint(window);
                }
                0
            }
            0x202 => {
                let pressed = (*p).header_pressed.take();
                let dragging = (*p).drag.take().is_some() | (*p).scroll_drag.take().is_some();
                if GetCapture() == window {
                    ReleaseCapture();
                }
                if !dragging {
                    let p = state(window);
                    if !p.is_null() {
                        let x = i32::from(lp as i16);
                        let y = i32::from((lp >> 16) as i16);
                        if let Some((i, false)) = header_hit(&*p, x) {
                            if pressed == Some(i) && y >= 0 && y < HEADER && style & 0x8000 == 0 {
                                notify(
                                    window,
                                    LVN_COLUMNCLICK,
                                    -1,
                                    i as i32,
                                    0,
                                    0,
                                    Point { x, y },
                                    0,
                                );
                            }
                        }
                    }
                }
                0
            }
            0x215 | 0x1f => {
                (*p).drag = None;
                (*p).scroll_drag = None;
                (*p).header_pressed = None;
                0
            }
            0x20a => {
                let l = (*p).layout(window, style);
                (*p).top = (*p).top.saturating_add_signed(crate::wheel_rows(wp));
                (*p).clamp(&l);
                repaint(window);
                0
            }
            0x100 => {
                let count = (*p).rows.len();
                if count == 0 {
                    return 0;
                }
                let index = (*p)
                    .focused
                    .or_else(|| (*p).rows.iter().position(|row| row.selected))
                    .unwrap_or(0);
                if style & LVS_SINGLESEL == 0 && GetKeyState(17) < 0 {
                    match wp {
                        65 => {
                            set_state(window, usize::MAX, LVIS_SELECTED, LVIS_SELECTED);
                            return 0;
                        }
                        32 => {
                            choose(window, Some(index), false, false);
                            return 0;
                        }
                        _ => {}
                    }
                }
                let l = (*p).layout(window, style);
                let next = match wp {
                    38 => index.saturating_sub(1),
                    40 => {
                        if (*p).focused.is_none() {
                            0
                        } else {
                            min(count - 1, index + 1)
                        }
                    }
                    33 => index.saturating_sub(l.visible),
                    34 => min(count - 1, index + l.visible),
                    36 => 0,
                    35 => count - 1,
                    _ => return 0,
                };
                choose(window, Some(next), true, false);
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}
