//! Horizontal COMCTL32 band container. Child HWNDs remain owned by USER.
use crate::*;
use core::mem::offset_of;

#[repr(C)]
struct Info {
    size: u32,
    mask: u32,
    style: u32,
    fore: u32,
    back: u32,
    text: *mut u16,
    chars: u32,
    image: i32,
    child: Handle,
    min_width: u32,
    min_height: u32,
    width: u32,
    bitmap: Handle,
    id: u32,
    height: u32,
    max_height: u32,
    step: u32,
    ideal: u32,
    data: isize,
    header: u32,
    chevron: Rect,
    state: u32,
}
const _: () = {
    let wide = size_of::<Handle>() == 8;
    assert!(size_of::<Info>() == if wide { 128 } else { 100 });
    assert!(offset_of!(Info, child) == if wide { 40 } else { 32 });
    assert!(offset_of!(Info, id) == if wide { 72 } else { 52 });
    assert!(offset_of!(Info, chevron) == if wide { 108 } else { 80 });
};

#[derive(Default, Copy, Clone)]
struct Band {
    child: Handle,
    style: u32,
    id: u32,
    min_width: u32,
    min_height: u32,
    width: u32,
    ideal: u32,
    data: isize,
    header: u32,
    rect: Rect,
    row: usize,
}
const MAX: usize = 32;
struct Bar {
    bands: [Band; MAX],
    len: usize,
    back: u32,
    text: u32,
    height: i32,
    rows: usize,
}

unsafe fn transfer(info: *mut Info, band: &mut Band, read: bool) -> bool {
    if info.is_null() {
        return false;
    }
    unsafe {
        let size = (*info).size as usize;
        let mask = (*info).mask;
        if size < offset_of!(Info, height)
            || mask & !0xf71 != 0
            || (mask & 0xe00 != 0 && size < offset_of!(Info, chevron))
        {
            SetLastError(50);
            return false;
        }
        macro_rules! field {
            ($flag:expr,$name:ident) => {
                if mask & $flag != 0 {
                    if read {
                        band.$name = (*info).$name
                    } else {
                        (*info).$name = band.$name
                    }
                }
            };
        }
        field!(1, style);
        field!(16, child);
        field!(32, min_width);
        field!(32, min_height);
        field!(64, width);
        field!(256, id);
        field!(512, ideal);
        field!(1024, data);
        field!(2048, header);
        true
    }
}
impl Bar {
    fn arrange(&mut self, width: i32) {
        self.rows = 0;
        self.height = 0;
        let mut x = 0i32;
        let mut start = 0;
        let mut bottom = 0;
        for i in 0..self.len {
            let b = self.bands[i];
            if b.style & 8 != 0 {
                self.bands[i].rect = Rect::default();
                continue;
            }
            let w = b
                .width
                .max(b.min_width.saturating_add(b.header))
                .min(width as u32) as i32;
            if self.rows == 0 || x > 0 && (b.style & 1 != 0 || w > width - x) {
                self.rows += 1;
                self.height = bottom;
                start = i;
                x = 0;
            }
            bottom = bottom.max(self.height.saturating_add(b.min_height.min(32767) as i32));
            self.bands[i].rect = Rect {
                left: x,
                top: self.height,
                right: x + w,
                bottom,
            };
            self.bands[i].row = self.rows - 1;
            for prev in &mut self.bands[start..i] {
                if prev.style & 8 == 0 {
                    prev.rect.bottom = bottom
                }
            }
            x += w;
        }
        self.height = bottom;
    }
}

unsafe fn layout(window: Handle, p: *mut Bar) {
    unsafe {
        let mut client = Rect::default();
        if GetClientRect(window, &mut client) == 0 {
            return;
        }
        let Some(record) = window_record(window) else { return };
        let mut width = client.right.max(0);
        let old_height = (*p).height;
        let mut parent = Rect::default();
        let align = record.style & (0x4 | 0x8) == 0
            && GetClientRect(record.parent, &mut parent) != 0;
        let border = i32::from(record.style & 0x800000 != 0) * 2;
        if align {
            width = (parent.right - border).max(0);
        }
        (*p).arrange(width);
        let height = (*p).height;
        if align && (client.right != width || client.bottom != height) && height > 0 {
            SetWindowPos(window, 0, 0, 0, width + border, height + border, 0x1c);
            if GetWindowLongPtrW(window, 0) != p as isize {
                return;
            }
        }
        if height != old_height {
            let note = deados_bindings::comctl32::NotifyHeader {
                window: window as deados_bindings::Handle,
                id: record.control_id,
                code: 0u32.wrapping_sub(831),
            };
            SendMessageW(record.parent, 0x4e, record.control_id, (&raw const note) as isize);
            if GetWindowLongPtrW(window, 0) != p as isize {
                return;
            }
        }
        // Sizing can call back into the parent and destroy the control.
        let bands = (*p).bands;
        let count = (*p).len;
        for b in &bands[..count] {
            if b.child == 0 || b.style & 8 != 0 {
                continue;
            }
            let r = b.rect;
            let left = r
                .left
                .saturating_add(b.header.min(i32::MAX as u32) as i32)
                .min(r.right);
            if GetParent(b.child) == window {
                SetWindowPos(
                    b.child,
                    0,
                    left,
                    r.top,
                    r.right - left,
                    r.bottom - r.top,
                    0x1c,
                );
                InvalidateRect(b.child, core::ptr::null(), 1);
                if GetWindowLongPtrW(window, 0) != p as isize {
                    return;
                }
            }
        }
        InvalidateRect(window, core::ptr::null(), 1);
    }
}

pub(crate) unsafe extern "system" fn procedure(h: Handle, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        if msg == 0x81 {
            let p = HeapAlloc(GetProcessHeap(), 8, size_of::<Bar>()).cast::<Bar>();
            if p.is_null() {
                return 0;
            }
            (*p).back = u32::MAX;
            SetWindowLongPtrW(h, 0, p as isize);
            if GetWindowLongPtrW(h, 0) != p as isize {
                HeapFree(GetProcessHeap(), 0, p.cast());
                return 0;
            }
            return 1;
        }
        let p = GetWindowLongPtrW(h, 0) as *mut Bar;
        if p.is_null() {
            return DefWindowProcW(h, msg, w, l);
        }
        if msg == 0x82 {
            SetWindowLongPtrW(h, 0, 0);
            HeapFree(GetProcessHeap(), 0, p.cast());
            return DefWindowProcW(h, msg, w, l);
        }
        if let Some(result) = controls::control_font(h, msg, w, l) {
            return result;
        }
        let bar = &mut *p;
        let insertion = msg == 0x40a;
        let index = if insertion && w as i32 == -1 {
            bar.len
        } else {
            w
        };
        match msg {
            5 => {
                layout(h, p);
                return 0;
            }
            0x40a | 0x40b | 0x41c => {
                if index > bar.len
                    || (index == bar.len && !insertion)
                    || (insertion && bar.len == MAX)
                {
                    return 0;
                }
                let mut b = if insertion {
                    Band::default()
                } else {
                    bar.bands[index]
                };
                if !transfer(l as *mut Info, &mut b, msg != 0x41c) {
                    return 0;
                }
                if msg == 0x41c {
                    return 1;
                }
                if insertion {
                    bar.bands.copy_within(index..bar.len, index + 1);
                    bar.len += 1;
                }
                bar.bands[index] = b;
                if insertion && b.child != 0 && GetParent(b.child) == h {
                    ShowWindow(b.child, if b.style & 8 == 0 { 5 } else { 0 });
                    if GetWindowLongPtrW(h, 0) != p as isize {
                        return 0;
                    }
                }
            }
            0x402 if index < bar.len => {
                bar.bands.copy_within(index + 1..bar.len, index);
                bar.len -= 1;
            }
            0x409 if index < bar.len && l != 0 => {
                (l as *mut Rect).write(bar.bands[index].rect);
                return 1;
            }
            0x40c => return bar.len as isize,
            0x40d => return bar.rows as isize,
            0x40e => {
                return bar.bands[..bar.len]
                    .iter()
                    .find(|b| b.style & 8 == 0 && b.row == w)
                    .map_or(0, |b| (b.rect.bottom - b.rect.top) as isize);
            }
            0x410 => {
                return bar.bands[..bar.len]
                    .iter()
                    .position(|b| b.id == w as u32)
                    .map_or(-1, |i| i as isize);
            }
            0x413 | 0x415 => {
                let slot = if msg == 0x413 {
                    &mut bar.back
                } else {
                    &mut bar.text
                };
                let old = core::mem::replace(slot, l as u32);
                InvalidateRect(h, core::ptr::null(), 1);
                return old as isize;
            }
            0x414 => return bar.back as isize,
            0x416 => return bar.text as isize,
            0x41b => return bar.height as isize,
            0x423 if index < bar.len => {
                let b = &mut bar.bands[index];
                if l != 0 {
                    b.style &= !8
                } else {
                    b.style |= 8
                }
                let child = b.child;
                if child != 0 && GetParent(child) == h {
                    ShowWindow(child, if l == 0 { 0 } else { 5 });
                    if GetWindowLongPtrW(h, 0) != p as isize {
                        return 0;
                    }
                }
            }
            0x427 if index < bar.len && (l as usize) < bar.len => {
                let to = l as usize;
                if index < to {
                    bar.bands[index..=to].rotate_left(1)
                } else {
                    bar.bands[to..=index].rotate_right(1)
                }
            }
            WM_PAINT => {
                let color = bar.back;
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(h, &mut ps);
                if dc != 0 {
                    let brush = if color == u32::MAX {
                        GetSysColorBrush(if geometry::modern() { 30 } else { 15 })
                    } else {
                        CreateSolidBrush(color)
                    };
                    let mut r = Rect::default();
                    GetClientRect(h, &mut r);
                    if brush != 0 {
                        FillRect(dc, &r, brush);
                        if color != u32::MAX {
                            DeleteObject(brush);
                        }
                    }
                    EndPaint(h, &ps);
                }
                return 0;
            }
            _ => return DefWindowProcW(h, msg, w, l),
        }
        layout(h, p);
        1
    }
}
