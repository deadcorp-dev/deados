//! Classic Unicode status bar: text parts, bottom docking and a resize grip.
//! The part spacing and flat sunken edges follow the classic ReactOS layout.
use crate::*;
use alloc::vec::Vec;
use core::ptr;
use deados_bindings::comctl32::*;

static CLASS: [u16; 19] = wide("msctls_statusbar32\0");
const VERTICAL_BORDER: i32 = 2;
const GAP: i32 = 2;
const GRIP: i32 = 17;

struct Part {
    right: i32,
    style: usize,
    text: Vec<u16>,
}
impl Part {
    fn new(right: i32) -> Self {
        Self {
            right,
            style: 0,
            text: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
struct Drag {
    parent: Handle,
    origin: Point,
    outer: Rect,
    minimum: Point,
    maximum: Point,
}
struct Bar {
    parts: Vec<Part>,
    height: i32,
    drag: Option<Drag>,
}
unsafe fn state(window: Handle) -> *mut Bar {
    unsafe { GetWindowLongPtrW(window, 0) as *mut Bar }
}

pub(crate) unsafe fn register() -> bool {
    for index in 0..crate::CLASS_CAPACITY {
        let class = unsafe { (&raw const CLASSES).cast::<Class>().add(index).read() };
        if class.procedure.is_some() && unsafe { equal(class.name.as_ptr(), CLASS.as_ptr()) } {
            return true;
        }
    }
    unsafe {
        RegisterClassExW(&WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 8,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 8,
            instance: GetModuleHandleW(ptr::null()),
            icon: 0,
            cursor: 0,
            background: GetSysColorBrush(15),
            menu_name: ptr::null(),
            class_name: CLASS.as_ptr(),
            small_icon: 0,
        }) != 0
    }
}

fn bounds(parts: &[Part], index: usize, client: Rect, grip: bool) -> Rect {
    Rect {
        left: if index == 0 {
            0
        } else {
            parts[index - 1].right.saturating_add(GAP)
        },
        top: VERTICAL_BORDER,
        right: if parts[index].right == -1 {
            (client.right - if grip { GRIP + 1 } else { 0 }).max(0)
        } else {
            parts[index].right
        },
        bottom: client.bottom,
    }
}

unsafe fn grip_parent(window: Handle) -> Option<Handle> {
    let record = unsafe { window_record(window) }?;
    let parent = unsafe { window_record(record.parent) }?;
    // Only top-level, resizable, restored parents support sizing.
    (record.style & SBARS_SIZEGRIP != 0
        && parent.style & (0x40000000 | 0x00040000) == 0x00040000
        && unsafe { IsZoomed(record.parent) } == 0)
        .then_some(record.parent)
}

unsafe fn dock(window: Handle, height: i32) {
    unsafe {
        let Some(record) = window_record(window) else {
            return;
        };
        let Some(parent) = window_record(record.parent) else {
            return;
        };
        let mut client = Rect::default();
        let mut outer = Rect::default();
        let mut current = Rect::default();
        if GetClientRect(record.parent, &mut client) == 0
            || GetWindowRect(record.parent, &mut outer) == 0
            || GetWindowRect(window, &mut current) == 0
        {
            return;
        }
        let (left, top) = window::insets(parent);
        let h = height.min(client.bottom);
        let y = client.bottom - h;
        if current.left == outer.left + left
            && current.top == outer.top + top + y
            && current.right - current.left == client.right
            && current.bottom - current.top == h
        {
            // MoveWindow synchronously sends WM_SIZE. Avoid recursive sizing.
            InvalidateRect(window, ptr::null(), 1);
        } else if client.right > 0 && h > 0 {
            MoveWindow(window, 0, y, client.right, h, 1);
        }
    }
}

unsafe fn paint(window: Handle, bar: &Bar) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc == 0 {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        FillRect(dc, &client, GetSysColorBrush(15));
        let font = window_record(window).map_or(0, |r| r.font);
        let old = SelectObject(dc, if font == 0 { GetStockObject(17) } else { font });
        SetTextColor(dc, GetSysColor(18));
        SetBkMode(dc, 1);
        let grip = grip_parent(window).is_some();
        for (i, part) in bar.parts.iter().enumerate() {
            let mut r = bounds(&bar.parts, i, client, grip);
            r.right = r.right.min(client.right - if grip { GRIP + 1 } else { 0 });
            if r.right - r.left < 2 || r.bottom - r.top < 2 {
                continue;
            }
            if part.style & SBT_POPOUT != 0 {
                r = controls::edge(dc, r, 20, 16);
            } else if part.style & SBT_NOBORDERS == 0 {
                r = controls::edge(dc, r, 16, 20);
            }
            r.left += 1;
            r.right -= 1;
            if !part.text.is_empty() && r.right > r.left {
                // Tabs divide the three alignments in a classic status pane.
                for (alignment, text) in part.text.split(|&u| u == 9).take(3).enumerate() {
                    if !text.is_empty() {
                        DrawTextW(
                            dc,
                            text.as_ptr(),
                            text.len() as i32,
                            &mut r,
                            0x824 | alignment as u32,
                        );
                    }
                }
            }
        }
        if grip && client.right >= GRIP && client.bottom >= GRIP {
            draw_grip(dc, client);
        }
        if old != 0 {
            SelectObject(dc, old);
        }
        EndPaint(window, &ps);
    }
}

unsafe fn draw_grip(dc: Handle, client: Rect) {
    let grip = Rect {
        left: client.right - GRIP,
        top: client.bottom - GRIP,
        ..client
    };
    unsafe { FillRect(dc, &grip, GetSysColorBrush(15)) };
    // Marlett 16-ppem size-grip highlight (o) and shadow (p), see
    // licenses/reactos/Marlett.txt. Two diagonal strokes per stripe.
    for (color, x, y, rows) in [
        (
            20,
            3,
            3,
            &[1, 2, 4, 8, 17, 34, 68, 136, 273, 546, 1092, 2184][..],
        ),
        (
            16,
            4,
            4,
            &[1, 3, 6, 12, 25, 51, 102, 204, 409, 819, 1638][..],
        ),
    ] {
        let width = if color == 20 { 12 } else { 11 };
        for (row, &mask) in rows.iter().enumerate() {
            for col in 0..width {
                if mask & (1 << (width - col - 1)) != 0 {
                    let left = grip.left + x + col;
                    let top = grip.top + y + row as i32;
                    unsafe {
                        FillRect(
                            dc,
                            &Rect {
                                left,
                                top,
                                right: left + 1,
                                bottom: top + 1,
                            },
                            GetSysColorBrush(color),
                        );
                    }
                }
            }
        }
    }
}

unsafe fn pointer(window: Handle, lp: isize) -> Option<Point> {
    let mut r = Rect::default();
    (unsafe { GetWindowRect(window, &mut r) } != 0).then_some(Point {
        x: r.left + lp as i16 as i32,
        y: r.top + (lp >> 16) as i16 as i32,
    })
}

unsafe fn begin_drag(window: Handle, lp: isize) {
    unsafe {
        let Some(parent) = grip_parent(window) else {
            return;
        };
        let mut client = Rect::default();
        let mut outer = Rect::default();
        GetClientRect(window, &mut client);
        if (lp as i16 as i32) < client.right - GRIP
            || ((lp >> 16) as i16 as i32) < client.bottom - GRIP
            || GetWindowRect(parent, &mut outer) == 0
        {
            return;
        }
        let Some(origin) = pointer(window, lp) else {
            return;
        };
        // Query the parent's tracking limits before taking capture.
        let limits = crate::window::tracking_limits(parent);
        SetCapture(window);
        let p = state(window);
        if !p.is_null() && GetCapture() == window {
            (*p).drag = Some(Drag {
                parent,
                origin,
                outer,
                minimum: Point {
                    x: limits.minimum_track_size.x.max(1),
                    y: limits.minimum_track_size.y.max(1),
                },
                maximum: Point {
                    x: limits
                        .maximum_track_size
                        .x
                        .max(limits.minimum_track_size.x)
                        .max(1),
                    y: limits
                        .maximum_track_size
                        .y
                        .max(limits.minimum_track_size.y)
                        .max(1),
                },
            });
        }
    }
}

unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x81 {
            let Some(record) = window_record(window) else {
                return 0;
            };
            if record.style & 0x40000000 == 0 || record.style & 0xffff & !SBARS_SIZEGRIP != 0 {
                SetLastError(50);
                return 0;
            }
            let mut parts = Vec::new();
            let mut first = Part::new(-1);
            if parts.try_reserve_exact(1).is_err()
                || first.text.try_reserve_exact(record.text_len).is_err()
            {
                SetLastError(8);
                return 0;
            }
            first
                .text
                .extend_from_slice(&record.text[..record.text_len]);
            parts.push(first);
            let p = HeapAlloc(GetProcessHeap(), 0, size_of::<Bar>()).cast::<Bar>();
            if p.is_null() {
                return 0;
            }
            p.write(Bar {
                parts,
                height: 21,
                drag: None,
            });
            SetWindowLongPtrW(window, 0, p as isize);
            return 1;
        }
        let p = state(window);
        if p.is_null() {
            return DefWindowProcW(window, msg, wp, lp);
        }
        if msg == 0x30 || msg == WM_CREATE {
            if msg == 0x30 {
                controls::control_font(window, msg, wp, lp);
            }
            if let Some(dc) = controls::FontDc::new(window) {
                if window_record(window).is_some_and(|r| r.font == 0) {
                    SelectObject(dc.handle, GetStockObject(17));
                }
                let mut size = Size::default();
                if GetTextExtentPoint32W(dc.handle, [65u16].as_ptr(), 1, &mut size) != 0 {
                    // Two pixels of top spacing, two bevel pixels and
                    // four pixels of vertical text padding.
                    (*p).height = size.height + 8;
                }
            }
            dock(window, (*p).height);
            return 0;
        }
        if let Some(result) = controls::control_font(window, msg, wp, lp) {
            return result;
        }
        match msg {
            0x82 => {
                SetWindowLongPtrW(window, 0, 0);
                ptr::drop_in_place(p);
                HeapFree(GetProcessHeap(), 0, p.cast());
                0
            }
            5 if wp == 0 || wp == 2 => {
                dock(window, (*p).height);
                0
            }
            0x14 => 1,
            0xf => {
                paint(window, &*p);
                0
            }
            SB_SETPARTS if (1..=256).contains(&wp) && lp != 0 => {
                let edges = core::slice::from_raw_parts(lp as *const i32, wp);
                if edges.iter().enumerate().any(|(i, &x)| {
                    (x < 0 && (x != -1 || i + 1 != wp)) || (i != 0 && x >= 0 && x < edges[i - 1])
                }) {
                    return 0;
                }
                let parts = &mut (*p).parts;
                if parts.try_reserve(wp.saturating_sub(parts.len())).is_err() {
                    SetLastError(8);
                    return 0;
                }
                parts.resize_with(wp, || Part::new(-1));
                for (part, &edge) in parts.iter_mut().zip(edges) {
                    part.right = edge;
                }
                InvalidateRect(window, ptr::null(), 1);
                1
            }
            SB_GETPARTS => {
                let parts = &(*p).parts;
                if lp != 0 {
                    for (i, part) in parts.iter().take(wp).enumerate() {
                        (lp as *mut i32).add(i).write(part.right);
                    }
                }
                parts.len() as isize
            }
            SB_GETBORDERS if lp != 0 => {
                ptr::copy_nonoverlapping([0i32, VERTICAL_BORDER, GAP].as_ptr(), lp as *mut i32, 3);
                1
            }
            SB_GETRECT if wp < (*p).parts.len() && lp != 0 => {
                let mut client = Rect::default();
                GetClientRect(window, &mut client);
                (lp as *mut Rect).write(bounds(
                    &(*p).parts,
                    wp,
                    client,
                    grip_parent(window).is_some(),
                ));
                1
            }
            SB_SETTEXTW | 0x0c => {
                let pane = if msg == 0x0c { 0 } else { wp & 0xff };
                let style = if msg == 0x0c { 0 } else { wp & !0xff };
                if style & !(SBT_NOBORDERS | SBT_POPOUT) != 0 {
                    return 0;
                }
                let Some(part) = (&mut (*p).parts).get_mut(pane) else {
                    return 0;
                };
                let units = if lp == 0 {
                    &[][..]
                } else if let Some(units) = crate::process::units(lp as *const u16, 512) {
                    units
                } else {
                    return 0;
                };
                if part.text != units || part.style != style {
                    if part
                        .text
                        .try_reserve(units.len().saturating_sub(part.text.len()))
                        .is_err()
                    {
                        SetLastError(8);
                        return 0;
                    }
                    part.text.clear();
                    part.text.extend_from_slice(units);
                    part.style = style;
                    InvalidateRect(window, ptr::null(), 1);
                }
                1
            }
            SB_GETTEXTW | SB_GETTEXTLENGTHW | 0x0d | 0x0e => {
                let Some(part) = (&(*p).parts).get(if matches!(msg, 0x0d | 0x0e) { 0 } else { wp })
                else {
                    return 0;
                };
                let len = if msg == 0x0d {
                    part.text.len().min(wp.saturating_sub(1))
                } else {
                    part.text.len()
                };
                if matches!(msg, SB_GETTEXTW | 0x0d) && lp != 0 && (msg != 0x0d || wp != 0) {
                    ptr::copy_nonoverlapping(part.text.as_ptr(), lp as *mut u16, len);
                    (lp as *mut u16).add(len).write(0);
                }
                (len | if matches!(msg, SB_GETTEXTW | SB_GETTEXTLENGTHW) {
                    part.style << 16
                } else {
                    0
                }) as isize
            }
            0x201 => {
                begin_drag(window, lp);
                0
            }
            0x200 => {
                if let Some(drag) = (*p).drag {
                    if GetCapture() == window {
                        if let Some(now) = pointer(window, lp) {
                            let width = (drag.outer.right - drag.outer.left + now.x
                                - drag.origin.x)
                                .clamp(drag.minimum.x, drag.maximum.x);
                            let height = (drag.outer.bottom - drag.outer.top + now.y
                                - drag.origin.y)
                                .clamp(drag.minimum.y, drag.maximum.y);
                            MoveWindow(
                                drag.parent,
                                drag.outer.left,
                                drag.outer.top,
                                width,
                                height,
                                1,
                            );
                        }
                    }
                }
                0
            }
            0x202 | 0x1f | 0x215 => {
                (*p).drag = None;
                if msg != 0x215 && GetCapture() == window {
                    ReleaseCapture();
                }
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateStatusWindowW(
    style: i32,
    text: *const u16,
    parent: Handle,
    id: u32,
) -> Handle {
    if style as u32 & 0x40000000 == 0 || parent == 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    if !unsafe { register() } {
        return 0;
    }
    unsafe {
        CreateWindowExW(
            0,
            CLASS.as_ptr(),
            text,
            style as u32,
            0,
            0,
            0,
            0,
            parent,
            id as Handle,
            0,
            ptr::null(),
        )
    }
}
