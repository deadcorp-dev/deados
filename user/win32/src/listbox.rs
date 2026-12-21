//! Standard ListBox and ComboLBox HWNDs. Items, selection,
//! scroll position and item data belong to this control, not an application.
use crate::*;
use alloc::vec::Vec;
use core::{
    cmp::{max, min},
    ptr,
};
pub(crate) const ACCEPT: u32 = 0x8120;
pub(crate) const CANCEL: u32 = 0x8121;
struct Item {
    text: Vec<u16>,
    data: isize,
    marked: bool,
}
struct List {
    items: Vec<Item>,
    // LBS_NODATA stores a count, never an item or a caller data pointer.
    virtual_count: Option<usize>,
    redraw: bool,
    multiple: bool,
    selected: Option<usize>,
    top: usize,
    height: i32,
    combo: bool,
    dragging: bool,
    thumb: Option<i32>,
    search: Vec<u16>,
    searched: u64,
}
impl List {
    fn count(&self) -> usize {
        self.virtual_count.unwrap_or(self.items.len())
    }
}
unsafe fn state(window: Handle) -> *mut List {
    if unsafe { window_record(window) }.is_none() {
        return ptr::null_mut();
    }
    unsafe { GetWindowLongPtrW(window, 0) as *mut List }
}
fn fold(unit: u16) -> u16 {
    if (65..=90).contains(&unit) {
        unit + 32
    } else {
        unit
    }
}
fn compare(a: &[u16], b: &[u16]) -> core::cmp::Ordering {
    a.iter().map(|u| fold(*u)).cmp(b.iter().map(|u| fold(*u)))
}
unsafe fn notify(window: Handle, code: isize) {
    if let Some(record) = unsafe { window_record(window) } {
        if record.parent != 0 && (record.style & 1 != 0 || code < 0) {
            unsafe {
                SendMessageW(
                    record.parent,
                    0x111,
                    (record.control_id & 65535) | ((code as usize & 65535) << 16),
                    window as isize,
                );
            }
        }
    }
}
unsafe fn parent_message(window: Handle, message: u32) {
    if let Some(record) = unsafe { window_record(window) } {
        if record.parent != 0 {
            unsafe {
                SendMessageW(record.parent, message, window, 0);
            }
        }
    }
}
unsafe fn area(window: Handle, list: &List) -> (Rect, usize, i32) {
    let mut rect = Rect::default();
    unsafe {
        GetClientRect(window, &mut rect);
    }
    let rows = max(1, rect.bottom / max(1, list.height)) as usize;
    let shown = unsafe { window_record(window) }.and_then(|r| r.bars[1].shown);
    let bar = if shown.unwrap_or(list.count() > rows) {
        17
    } else {
        0
    };
    (rect, rows, bar)
}
fn visible(list: &mut List, rows: usize) {
    if let Some(index) = list.selected {
        if index < list.top {
            list.top = index;
        }
        if index >= list.top + rows {
            list.top = index + 1 - rows;
        }
    }
    list.top = min(list.top, list.count().saturating_sub(rows));
}
unsafe fn select(window: Handle, index: Option<usize>, notification: bool) -> isize {
    let raw = unsafe { state(window) };
    if raw.is_null() {
        return -1;
    }
    if unsafe { window_record(window) }.is_some_and(|w| w.style & 0x4000 != 0) {
        return -1;
    }
    let list = unsafe { &mut *raw };
    if index.is_some_and(|i| i >= list.count()) {
        return -1;
    }
    let mut changed = list.selected != index;
    if list.multiple && notification {
        if let Some(i) = index {
            list.items[i].marked = !list.items[i].marked;
            changed = true;
        }
    }
    list.selected = index;
    let (_, rows, _) = unsafe { area(window, list) };
    visible(list, rows);
    unsafe {
        paint(window);
        if changed && notification {
            notify(window, 1);
        }
    }
    index.map_or(-1, |i| i as isize)
}
fn clipped(dc: Handle, text: &[u16], mut x: i32, y: i32, clip: Rect) {
    for chunk in text.chunks(512) {
        if x >= clip.right {
            break;
        }
        let packet = abi::ClippedText {
            text: abi::Text {
                x,
                y,
                text: chunk.as_ptr() as u64,
                units: chunk.len() as u32,
                reserved: 0,
            },
            clip,
        };
        native(abi::TEXT_CLIPPED, dc as u64, &packet as *const _ as u64, 0);
        let mut size = Size::default();
        if unsafe { GetTextExtentPoint32W(dc, chunk.as_ptr(), chunk.len() as i32, &mut size) } == 0
        {
            return;
        }
        x = x.saturating_add(size.width);
    }
}
unsafe fn paint(window: Handle) {
    unsafe { paint_to(window, 0) }
}

unsafe fn paint_to(window: Handle, target: Handle) {
    let Some(record) = (unsafe { window_record(window) }) else {
        return;
    };
    let raw = unsafe { state(window) };
    if raw.is_null() || !unsafe { (*raw).redraw } {
        return;
    }
    if target == 0 && unsafe { IsWindowVisible(window) } == 0 {
        return;
    }
    unsafe {
        let mut ps = PaintStruct::new();
        // A caller can supply a DC for double-buffered control painting.
        // Only pair our own acquired DC with EndPaint.
        let dc = if target == 0 {
            crate::update::redraw_control(window, &mut ps)
        } else {
            target
        };
        if dc == 0 {
            return;
        }
        let saved = if target != 0 { SaveDC(dc) } else { 0 };
        if target != 0 && saved == 0 {
            return;
        }
        draw_items(window, dc, record);
        if target == 0 {
            EndPaint(window, &ps);
        } else {
            RestoreDC(dc, saved);
        }
    }
}

unsafe fn draw_items(window: Handle, dc: Handle, record: Window) {
    unsafe {
        if record.font != 0 {
            SelectObject(dc, record.font);
        }
        SetBkMode(dc, 1);
        let brush = if record.parent != 0 {
            SendMessageW(record.parent, 0x134, dc, window as isize) as Handle
        } else {
            0
        };
        let raw = state(window);
        if raw.is_null() {
            return;
        }
        let list = &*raw;
        let (rect, rows, bar) = area(window, list);
        FillRect(
            dc,
            &rect,
            if brush == 0 {
                GetSysColorBrush(5)
            } else {
                brush
            },
        );
        let (first, height, count, selected, owner_draw) = (
            list.top,
            list.height,
            list.count(),
            list.selected,
            record.style & 0x10 != 0,
        );
        for index in first..min(count, first + rows + 1) {
            let top = (index - first) as i32 * height;
            if top >= rect.bottom {
                break;
            }
            let row = Rect {
                left: 0,
                top,
                right: rect.right - bar,
                bottom: min(rect.bottom, top + height),
            };
            let selected = if (*raw).multiple {
                (&(*raw).items)[index].marked
            } else {
                selected == Some(index)
            };
            if owner_draw {
                // No borrow of the list survives the owner's callback.
                let info = deados_bindings::DrawItem {
                    control_type: 2,
                    control_id: record.control_id as u32,
                    item_id: index as u32,
                    action: 1,
                    state: u32::from(selected)
                        | if record.style & 0x08000000 != 0 { 4 } else { 0 }
                        | if index == (*raw).selected.unwrap_or(0) && GetFocus() == window {
                            0x10
                        } else {
                            0
                        },
                    window: window as deados_bindings::Handle,
                    dc: dc as deados_bindings::Handle,
                    rect: deados_bindings::Rect {
                        left: 0,
                        top,
                        right: row.right,
                        bottom: top + height,
                    },
                    data: (&(*raw).items)
                        .get(index)
                        .map_or(0, |item| item.data as usize),
                };
                SendMessageW(
                    record.parent,
                    0x2b,
                    record.control_id,
                    (&raw const info) as isize,
                );
                if state(window) != raw {
                    return;
                }
                if (*raw).count() != count || (*raw).top != first || (*raw).height != height {
                    break;
                }
                continue;
            }
            if selected {
                FillRect(dc, &row, GetSysColorBrush(13));
            }
            SetTextColor(
                dc,
                GetSysColor(if !selected && record.style & 0x08000000 != 0 {
                    17
                } else if selected {
                    14
                } else {
                    8
                }),
            );
            clipped(dc, &(&*raw).items[index].text, 2, top, row);
            if selected && GetFocus() == window {
                native(abi::FOCUS_RECT, dc as u64, &row as *const _ as u64, 0);
            }
        }
        if bar != 0 {
            let list = &*raw;
            let disabled = window_record(window).map_or(0, |r| r.bars[1].disabled);
            let strip = Rect {
                left: rect.right - bar,
                right: rect.right,
                top: 0,
                bottom: rect.bottom,
            };
            FillRect(dc, &strip, GetSysColorBrush(15));
            for (top, direction) in [(0, -1), (rect.bottom - 17, 1)] {
                let button = Rect {
                    left: strip.left,
                    top,
                    right: strip.right,
                    bottom: top + 17,
                };
                controls::edge(dc, button, 20, 16);
                let middle = (strip.left + strip.right) / 2;
                for n in 0..4 {
                    let y = top + 6 + if direction < 0 { n } else { 3 - n };
                    FillRect(
                        dc,
                        &Rect {
                            left: middle - n,
                            top: y,
                            right: middle + n + 1,
                            bottom: y + 1,
                        },
                        GetSysColorBrush(if disabled & (if direction < 0 { 1 } else { 2 }) != 0 {
                            17
                        } else {
                            18
                        }),
                    );
                }
            }
            let track = max(1, rect.bottom - 34);
            let height = max(10, track * rows as i32 / max(1, list.count()) as i32).min(track);
            let offset = (i64::from(track - height) * list.top as i64
                / max(1, list.count().saturating_sub(rows)) as i64) as i32;
            controls::edge(
                dc,
                Rect {
                    left: strip.left,
                    top: 17 + offset,
                    right: strip.right,
                    bottom: 17 + offset + height,
                },
                20,
                16,
            );
        }
    }
}
unsafe fn hit(window: Handle, lp: isize) -> Option<usize> {
    let raw = unsafe { state(window) };
    if raw.is_null() {
        return None;
    }
    let list = unsafe { &*raw };
    let (rect, _, bar) = unsafe { area(window, list) };
    let (x, y) = (i32::from(lp as i16), i32::from((lp >> 16) as i16));
    if x < 0 || y < 0 || x >= rect.right - bar || y >= rect.bottom {
        return None;
    }
    let index = list.top + (y / max(1, list.height)) as usize;
    (index < list.count()).then_some(index)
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
            let nodata = record.style & 0x2000 != 0;
            let fixed = record.style & 0x10 != 0;
            let multiple = record.style & 8 != 0;
            if record.style & (0x20 | 0x800) != 0
                || fixed && !nodata && record.style & 0x40 == 0
                || nodata && (!fixed || multiple || record.style & (2 | 0x40) != 0)
            {
                SetLastError(50);
                return 0;
            }
            let pointer =
                HeapAlloc(GetProcessHeap(), 0, core::mem::size_of::<List>()).cast::<List>();
            if pointer.is_null() {
                SetLastError(8);
                return 0;
            }
            let creation = &*(lp as *const window::Creation);
            pointer.write(List {
                items: Vec::new(),
                virtual_count: nodata.then_some(0),
                multiple,
                redraw: record.style & 4 == 0,
                selected: None,
                top: 0,
                height: 18,
                combo: equal(creation.class, wide::<10>("ComboLBox\0").as_ptr()),
                dragging: false,
                thumb: None,
                search: Vec::new(),
                searched: 0,
            });
            SetWindowLongPtrW(window, 0, pointer as isize);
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
        if message == 0xb {
            let was_enabled = (*raw).redraw;
            (*raw).redraw = wp != 0;
            if wp != 0 && !was_enabled {
                InvalidateRect(window, ptr::null(), 1);
            }
            return 0;
        }
        if message == WM_CREATE && window_record(window).is_some_and(|r| r.style & 0x10 != 0) {
            let record = window_record(window).unwrap();
            let mut measure = deados_bindings::MeasureItem {
                control_type: 2,
                control_id: record.control_id as u32,
                item_id: 0,
                width: 0,
                height: (*raw).height as u32,
                data: 0,
            };
            let handled = SendMessageW(
                record.parent,
                0x2c,
                record.control_id,
                (&raw mut measure) as isize,
            );
            if state(window) != raw {
                return -1;
            }
            // Retain the default if the owner declines measurement or supplies
            // a value outside the supported LB_SETITEMHEIGHT range.
            if handled != 0 && (1..=255).contains(&measure.height) {
                (*raw).height = measure.height as i32;
            }
            return 0;
        }
        if (*raw).virtual_count.is_some() {
            match message {
                0x184 | 0x1a7 => {
                    let count = if message == 0x184 { 0 } else { wp };
                    if count > i32::MAX as usize {
                        return -1;
                    }
                    (*raw).virtual_count = Some(count);
                    if (*raw).selected.is_some_and(|i| i >= count) {
                        (*raw).selected = None;
                    }
                    let (_, rows, _) = area(window, &*raw);
                    visible(&mut *raw, rows);
                    paint(window);
                    return 0;
                }
                // No string lookup or per-item storage. Mixed insertion
                // and deletion on a virtual list are not implemented.
                0x180..=0x182 | 0x189 | 0x18a | 0x18c | 0x18f | 0x199 | 0x19a | 0x1a2 => return -1,
                0x102 => return 0,
                _ => {}
            }
        } else if message == 0x1a7 {
            return -1;
        }
        if message == 0x30 {
            controls::control_font(window, message, wp, 0);
            let mut size = Size::default();
            if let Some(dc) = controls::FontDc::new(window) {
                GetTextExtentPoint32W(dc.handle, wide::<1>("M").as_ptr(), 1, &mut size);
            }
            if window_record(window).is_some_and(|r| r.style & 0x10 == 0) {
                (*raw).height = max(1, size.height + 2);
            }
            if lp != 0 {
                paint(window);
            }
            return 0;
        }
        if let Some(result) = controls::control_font(window, message, wp, lp) {
            return result;
        }
        match message {
            0xf | 0x318 => {
                if wp != 0 || message == 0xf {
                    paint_to(window, wp);
                }
                0
            }
            0x87 => 0x81,
            0x180 | 0x181 => {
                let Ok(text) = edit::capture(lp as *const u16) else {
                    notify(window, -2);
                    return -2;
                };
                let list = &mut *raw;
                if list.items.try_reserve(1).is_err() {
                    notify(window, -2);
                    return -2;
                }
                // Only LB_ADDSTRING honors LBS_SORT. LB_INSERTSTRING specifies the position.
                let sorted = message == 0x180 && window_record(window).unwrap().style & 2 != 0;
                let at = if sorted {
                    list.items.partition_point(|item| {
                        compare(&item.text, &text) != core::cmp::Ordering::Greater
                    })
                } else if message == 0x180 || wp == usize::MAX {
                    list.count()
                } else {
                    min(wp, list.count())
                };
                list.items.insert(
                    at,
                    Item {
                        text,
                        data: 0,
                        marked: false,
                    },
                );
                if let Some(index) = list.selected {
                    if index >= at {
                        list.selected = Some(index + 1);
                    }
                }
                paint(window);
                at as isize
            }
            0x182 => {
                let list = &mut *raw;
                if wp >= list.count() {
                    return -1;
                }
                list.items.remove(wp);
                if let Some(index) = list.selected {
                    list.selected = if index == wp {
                        None
                    } else {
                        Some(if index > wp { index - 1 } else { index })
                    };
                }
                list.top = min(list.top, list.count().saturating_sub(1));
                let count = list.count();
                paint(window);
                count as isize
            }
            0x184 => {
                (*raw).items.clear();
                (*raw).selected = None;
                (*raw).top = 0;
                paint(window);
                0
            }
            0x185 if (*raw).multiple => {
                if lp as i32 == -1 {
                    for item in &mut (*raw).items {
                        item.marked = wp != 0;
                    }
                } else if let Some(item) = (&mut (*raw).items).get_mut(lp as usize) {
                    item.marked = wp != 0;
                } else {
                    return -1;
                }
                paint(window);
                0
            }
            0x187 => {
                if wp >= (*raw).count() {
                    return -1;
                }
                if (*raw).multiple {
                    isize::from((&(*raw).items)[wp].marked)
                } else {
                    isize::from((*raw).selected == Some(wp))
                }
            }
            0x190 | 0x191 if (*raw).multiple => {
                let mut count = 0;
                for (i, item) in (*raw).items.iter().enumerate() {
                    if !item.marked {
                        continue;
                    }
                    if message == 0x191 {
                        if count >= wp {
                            break;
                        }
                        if lp == 0 {
                            return -1;
                        }
                        (lp as *mut i32).add(count).write(i as i32);
                    }
                    count += 1;
                }
                count as isize
            }
            0x19e if (*raw).multiple => {
                if select(window, Some(wp), false) < 0 {
                    -1
                } else {
                    0
                }
            }
            0x185 | 0x190 | 0x191 => -1,
            0x186 if (*raw).multiple => -1,
            0x186 => select(
                window,
                if wp == usize::MAX { None } else { Some(wp) },
                false,
            ),
            0x188 | 0x19f => (*raw).selected.map_or(-1, |i| i as isize),
            0x189 => {
                let Some(item) = (&(*raw).items).get(wp) else {
                    return -1;
                };
                if lp == 0 {
                    return -1;
                }
                ptr::copy(item.text.as_ptr(), lp as *mut u16, item.text.len());
                (lp as *mut u16).add(item.text.len()).write(0);
                item.text.len() as isize
            }
            0x18a => (&(*raw).items)
                .get(wp)
                .map_or(-1, |item| item.text.len() as isize),
            0x18b => (*raw).count() as isize,
            0x18c | 0x18f | 0x1a2 => {
                let Ok(text) = edit::capture(lp as *const u16) else {
                    return -1;
                };
                let list = &*raw;
                let count = list.count();
                let start = if wp == usize::MAX {
                    0
                } else {
                    wp.saturating_add(1)
                };
                let found = (0..count).map(|n| (start + n) % count).find(|i| {
                    let item = &list.items[*i].text;
                    if message == 0x1a2 {
                        compare(item, &text) == core::cmp::Ordering::Equal
                    } else {
                        item.len() >= text.len()
                            && compare(&item[..text.len()], &text) == core::cmp::Ordering::Equal
                    }
                });
                if message == 0x18c {
                    if found.is_some() {
                        select(window, found, false);
                    }
                }
                found.map_or(-1, |i| i as isize)
            }
            0x18e => (*raw).top as isize,
            0x197 => {
                if wp >= (*raw).count() {
                    return -1;
                }
                let (_, rows, _) = area(window, &*raw);
                (*raw).top = min(wp, (*raw).count().saturating_sub(rows));
                paint(window);
                0
            }
            0x198 => {
                let list = &*raw;
                if wp >= list.count() || lp == 0 {
                    return -1;
                }
                let (rect, _, bar) = area(window, list);
                let top = (wp as i64 - list.top as i64) * i64::from(list.height);
                (lp as *mut Rect).write(Rect {
                    left: 0,
                    top: top as i32,
                    right: rect.right - bar,
                    bottom: top as i32 + list.height,
                });
                0
            }
            0x199 => (&(*raw).items).get(wp).map_or(-1, |i| i.data),
            0x19a => {
                if let Some(item) = (&mut (*raw).items).get_mut(wp) {
                    item.data = lp;
                    0
                } else {
                    -1
                }
            }
            0x1a0 => {
                if !(1..=255).contains(&(lp as i32)) {
                    return -1;
                }
                (*raw).height = lp as i32;
                paint(window);
                0
            }
            0x1a1 => (*raw).height as isize,
            7 | 8 => {
                paint(window);
                notify(window, if message == 7 { 4 } else { 5 });
                0
            }
            0xa | 5 => {
                paint(window);
                0
            }
            0x100 => {
                let count = (*raw).count();
                if count == 0 {
                    return 0;
                }
                let current = (*raw).selected.unwrap_or(0);
                let (_, rows, _) = area(window, &*raw);
                let at = match wp {
                    32 if (*raw).multiple => current,
                    38 => current.saturating_sub(1),
                    40 => {
                        if (*raw).selected.is_none() {
                            0
                        } else {
                            min(count - 1, current + 1)
                        }
                    }
                    33 => current.saturating_sub(rows),
                    34 => min(count - 1, current + rows),
                    36 => 0,
                    35 => count - 1,
                    13 => {
                        if (*raw).combo {
                            parent_message(window, ACCEPT);
                        }
                        return 0;
                    }
                    27 => {
                        if (*raw).combo {
                            parent_message(window, CANCEL);
                        }
                        return 0;
                    }
                    _ => return 0,
                };
                let toggle = !(*raw).multiple || wp == 32;
                select(window, Some(at), toggle);
                0
            }
            0x102 => {
                if wp < 32 || wp > 65535 || (wp == 32 && (*raw).multiple) {
                    return 0;
                }
                let now = GetTickCount64();
                if now - (*raw).searched > 1000 {
                    (*raw).search.clear();
                }
                (*raw).searched = now;
                if (*raw).search.try_reserve(1).is_err() {
                    return 0;
                }
                (*raw).search.push(wp as u16);
                let list = &*raw;
                let found = list.items.iter().position(|item| {
                    item.text.len() >= list.search.len()
                        && compare(&item.text[..list.search.len()], &list.search)
                            == core::cmp::Ordering::Equal
                });
                if found.is_some() {
                    select(window, found, true);
                }
                0
            }
            0x20a => {
                let (_, rows, _) = area(window, &*raw);
                let maximum = (*raw).count().saturating_sub(rows);
                (*raw).top = (*raw)
                    .top
                    .saturating_add_signed(crate::wheel_rows(wp))
                    .min(maximum);
                paint(window);
                0
            }
            0x201 | 0x203 => {
                let (rect, rows, bar) = area(window, &*raw);
                let (x, y) = (i32::from(lp as i16), i32::from((lp >> 16) as i16));
                if bar != 0 && x >= rect.right - bar && x < rect.right && y >= 0 && y < rect.bottom
                {
                    let disabled = window_record(window).map_or(0, |r| r.bars[1].disabled);
                    if y < 17 && disabled & 1 != 0 || y >= rect.bottom - 17 && disabled & 2 != 0 {
                        return 0;
                    }
                    let maximum = (*raw).count().saturating_sub(rows);
                    let track = max(1, rect.bottom - 34);
                    let thumb =
                        max(10, track * rows as i32 / max(1, (*raw).count()) as i32).min(track);
                    let top = 17
                        + (i64::from(track - thumb) * (*raw).top as i64 / max(1, maximum) as i64)
                            as i32;
                    (*raw).top = if y < 17 {
                        (*raw).top.saturating_sub(1)
                    } else if y >= rect.bottom - 17 {
                        min(maximum, (*raw).top + 1)
                    } else if y < top {
                        (*raw).top.saturating_sub(rows)
                    } else if y >= top + thumb {
                        min(maximum, (*raw).top + rows)
                    } else {
                        (*raw).thumb = Some(y - top);
                        (*raw).top
                    };
                    SetCapture(window);
                    paint(window);
                    return 0;
                }
                if let Some(index) = hit(window, lp) {
                    if !(*raw).combo {
                        SetFocus(window);
                    }
                    let raw = state(window);
                    if raw.is_null() {
                        return 0;
                    }
                    (*raw).dragging = true;
                    SetCapture(window);
                    select(window, Some(index), true);
                    if message == 0x203 && !state(window).is_null() {
                        notify(window, 2);
                    }
                } else if (*raw).combo {
                    parent_message(window, CANCEL);
                }
                0
            }
            0x200 => {
                if let Some(grab) = (*raw).thumb {
                    let (rect, rows, _) = area(window, &*raw);
                    let track = max(1, rect.bottom - 34);
                    let thumb =
                        max(10, track * rows as i32 / max(1, (*raw).count()) as i32).min(track);
                    let maximum = (*raw).count().saturating_sub(rows);
                    let y = i32::from((lp >> 16) as i16) - 17 - grab;
                    (*raw).top = ((y.clamp(0, track - thumb) as u64 * maximum as u64)
                        / max(1, track - thumb) as u64) as usize;
                    paint(window);
                } else if (*raw).dragging {
                    if let Some(index) = hit(window, lp) {
                        if !(*raw).multiple || (*raw).selected != Some(index) {
                            select(window, Some(index), true);
                        }
                    }
                }
                0
            }
            0x202 => {
                let accept = (*raw).dragging && hit(window, lp).is_some();
                let combo = (*raw).combo;
                (*raw).dragging = false;
                (*raw).thumb = None;
                if GetCapture() == window {
                    ReleaseCapture();
                }
                if accept && combo {
                    parent_message(window, ACCEPT);
                }
                0
            }
            0x1f | 0x215 => {
                let interrupted = (*raw).dragging || (*raw).thumb.is_some();
                (*raw).dragging = false;
                (*raw).thumb = None;
                if (*raw).combo && (message == 0x1f || interrupted) {
                    parent_message(window, CANCEL);
                }
                0
            }
            _ => DefWindowProcW(window, message, wp, lp),
        }
    }
}
