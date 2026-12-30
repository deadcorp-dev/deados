//! Single-row Unicode toolbar. The caller retains ownership of image lists.
use crate::*;
use core::{mem::offset_of, ptr};
const LIMIT: usize = 64;
#[repr(C)]
#[derive(Clone, Copy)]
struct Button {
    image: i32,
    command: i32,
    state: u8,
    style: u8,
    reserved: [u8; size_of::<usize>() - 2],
    data: usize,
    string: isize,
}
#[repr(C)]
struct Info {
    size: u32,
    mask: u32,
    command: i32,
    image: i32,
    state: u8,
    style: u8,
    width: u16,
    data: usize,
    text: *const u16,
    chars: i32,
}
const _: () = {
    let wide = size_of::<Handle>() == 8;
    assert!(size_of::<Button>() == if wide { 32 } else { 20 });
    assert!(offset_of!(Button, data) == if wide { 16 } else { 12 });
    assert!(size_of::<Info>() == if wide { 48 } else { 32 });
    assert!(offset_of!(Info, text) == if wide { 32 } else { 24 });
};
#[derive(Clone, Copy)]
struct Item {
    raw: Button,
    width: u16,
    text: [u16; 128],
    len: usize,
}
impl Item {
    unsafe fn label(&mut self, text: *const u16) -> bool {
        if text.is_null() {
            self.len = 0;
            return true;
        }
        let Some(s) = (unsafe { process::units(text, self.text.len() - 1) }) else {
            return false;
        };
        self.text[..s.len()].copy_from_slice(s);
        self.text[s.len()] = 0;
        self.len = s.len();
        true
    }
}
struct Bar {
    items: [Item; LIMIT],
    len: usize,
    images: Handle,
    width: i32,
    height: i32,
    bitmap: [i32; 2],
    down: usize,
}
impl Bar {
    fn index(&self, command: usize) -> Option<usize> {
        self.items[..self.len]
            .iter()
            .position(|v| v.raw.command == command as i32)
    }
    fn rect(&self, index: usize) -> Rect {
        let mut x = 0;
        for (i, item) in self.items[..self.len].iter().enumerate() {
            let width = if item.raw.state & 8 != 0 {
                0
            } else if item.width != 0 {
                item.width as i32
            } else if item.raw.style & 1 != 0 {
                if item.raw.image > 0 {
                    item.raw.image.min(32767)
                } else {
                    8
                }
            } else {
                self.width.max(item.len as i32 * 8 + 8)
            };
            let r = Rect {
                left: x,
                top: 0,
                right: x + width,
                bottom: self.height,
            };
            if i == index {
                return r;
            }
            x += width;
        }
        Rect {
            left: x,
            right: x,
            top: 0,
            bottom: self.height,
        }
    }
    fn hit(&self, l: isize) -> Option<usize> {
        let x = l as i16 as i32;
        let y = (l >> 16) as i16 as i32;
        (0..self.len).find(|&i| {
            let r = self.rect(i);
            let a = self.items[i].raw;
            a.state & 4 != 0
                && a.style & 1 == 0
                && x >= r.left
                && x < r.right
                && y >= 0
                && y < r.bottom
        })
    }
    unsafe fn add(&mut self, count: usize, src: *const Button) -> bool {
        if count > LIMIT - self.len || src.is_null() {
            return false;
        }
        for i in 0..count {
            let item = &mut self.items[self.len + i];
            item.raw = unsafe { src.add(i).read_unaligned() };
            item.width = 0;
            item.len = 0;
            let string = item.raw.string;
            if string > 65535 || string < -1 {
                if !unsafe { item.label(string as *const u16) } {
                    return false;
                }
                item.raw.string = -1;
            }
        }
        self.len += count;
        true
    }
    unsafe fn update(&mut self, id: usize, q: &Info) -> bool {
        if q.size as usize != size_of::<Info>() || q.mask & !0x8000007f != 0 {
            return false;
        }
        let Some(i) = (if q.mask >> 31 != 0 {
            Some(id)
        } else {
            self.index(id)
        }) else {
            return false;
        };
        if i >= self.len {
            return false;
        }
        let item = &mut self.items[i];
        if q.mask & 2 != 0 {
            if !unsafe { item.label(q.text) } {
                return false;
            }
            item.raw.string = -1;
        }
        if q.mask & 1 != 0 {
            item.raw.image = q.image;
        }
        if q.mask & 4 != 0 {
            item.raw.state = q.state;
        }
        if q.mask & 8 != 0 {
            item.raw.style = q.style;
        }
        if q.mask & 16 != 0 {
            item.raw.data = q.data;
        }
        if q.mask & 32 != 0 {
            item.raw.command = q.command;
        }
        if q.mask & 64 != 0 {
            item.width = q.width;
        }
        true
    }
    unsafe fn paint(&self, h: Handle) {
        unsafe {
            let mut ps = PaintStruct::new();
            let dc = BeginPaint(h, &mut ps);
            if dc == 0 {
                return;
            }
            let mut r = Rect::default();
            GetClientRect(h, &mut r);
            FillRect(dc, &r, GetSysColorBrush(if geometry::modern() { 30 } else { 15 }));
            SetBkMode(dc, 1);
            for i in 0..self.len {
                let item = &self.items[i];
                let mut r = self.rect(i);
                if r.left == r.right {
                    continue;
                }
                if item.raw.style & 1 != 0 {
                    r.left += (r.right - r.left) / 2;
                    r.right = r.left + 1;
                    FillRect(dc, &r, GetSysColorBrush(16));
                    continue;
                }
                if self.down == i + 1 || item.raw.state & 3 != 0 {
                    FillRect(dc, &r, GetSysColorBrush(16));
                }
                if item.len != 0 {
                    SetTextColor(
                        dc,
                        GetSysColor(if item.raw.state & 4 != 0 { 18 } else { 17 }),
                    );
                    DrawTextW(dc, item.text.as_ptr(), item.len as i32, &mut r, 0x25);
                } else if self.images != 0 && item.raw.image >= 0 {
                    imagelist::ImageList_Draw(
                        self.images,
                        item.raw.image,
                        dc,
                        (r.left + r.right - self.bitmap[0]) / 2,
                        (r.bottom - self.bitmap[1]) / 2,
                        1,
                    );
                }
            }
            EndPaint(h, &ps);
        }
    }
}
pub(crate) unsafe extern "system" fn procedure(h: Handle, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        if msg == 0x81 {
            let p = HeapAlloc(GetProcessHeap(), 8, size_of::<Bar>()).cast::<Bar>();
            if p.is_null() {
                return 0;
            }
            (*p).width = 24;
            (*p).height = 22;
            (*p).bitmap = [16, 16];
            SetWindowLongPtrW(h, 0, p as isize);
            if GetWindowLongPtrW(h, 0) != p as isize {
                HeapFree(GetProcessHeap(), 0, p.cast());
                return 0;
            }
            return 1;
        }
        if let Some(result) = controls::control_font(h, msg, w, l) {
            return result;
        }
        let p = GetWindowLongPtrW(h, 0) as *mut Bar;
        if p.is_null() {
            return DefWindowProcW(h, msg, w, l);
        }
        if msg == 0x82 {
            SetWindowLongPtrW(h, 0, 0);
            HeapFree(GetProcessHeap(), 0, p.cast());
            return 0;
        }
        let bar = &mut *p;
        let result = match msg {
            0x41e => return 0,
            0x444 => bar.add(w, l as *const Button) as isize,
            0x440 if l != 0 => bar.update(w, &*(l as *const Info)) as isize,
            0x416 if w < bar.len => {
                bar.items.copy_within(w + 1..bar.len, w);
                bar.len -= 1;
                bar.down = 0;
                1
            }
            0x417 if w < bar.len && l != 0 => {
                let item = &bar.items[w];
                let mut b = item.raw;
                if item.len != 0 {
                    b.string = item.text.as_ptr() as isize;
                }
                (l as *mut Button).write_unaligned(b);
                return 1;
            }
            0x418 => return bar.len as isize,
            0x419 => return bar.index(w).map_or(-1, |i| i as isize),
            0x41d if w < bar.len && l != 0 => {
                let r = bar.rect(w);
                if r.left == r.right {
                    return 0;
                }
                (l as *mut Rect).write_unaligned(r);
                return 1;
            }
            0x41f | 0x420 => {
                let width = l as u16 as i32;
                let height = (l >> 16) as u16 as i32;
                if msg == 0x420 {
                    bar.bitmap = [width, height];
                    bar.width = width + 8;
                    bar.height = height + 6;
                } else {
                    bar.width = width.max(1);
                    bar.height = height.max(1);
                }
                1
            }
            0x430 if w == 0 => core::mem::replace(&mut bar.images, l as Handle) as isize,
            0x431 if w == 0 => return bar.images as isize,
            0x43a => return (bar.width | (bar.height << 16)) as isize,
            0x453 if l != 0 => {
                let r = bar.rect(bar.len);
                (l as *mut [i32; 2]).write_unaligned([r.right, r.bottom]);
                return 1;
            }
            0x401..=0x405 | 0x411 | 0x412 => {
                let Some(i) = bar.index(w) else {
                    return if msg == 0x412 { -1 } else { 0 };
                };
                let state = &mut bar.items[i].raw.state;
                if msg == 0x412 {
                    return *state as isize;
                }
                if msg == 0x411 {
                    *state = l as u8;
                } else {
                    let bit = [4, 1, 2, 8, 16][(msg - 0x401) as usize];
                    if l as u16 == 0 {
                        *state &= !bit;
                    } else {
                        *state |= bit;
                    }
                }
                1
            }
            0x201 => {
                if let Some(i) = bar.hit(l) {
                    bar.down = i + 1;
                    SetCapture(h);
                }
                0
            }
            0x202 => {
                let down = core::mem::take(&mut bar.down);
                let command = bar
                    .hit(l)
                    .filter(|i| i + 1 == down)
                    .map(|i| bar.items[i].raw.command);
                if GetCapture() == h {
                    ReleaseCapture();
                }
                if let Some(id) = command {
                    SendMessageW(GetParent(h), 0x111, id as u16 as usize, h as isize);
                }
                0
            }
            0x215 => {
                bar.down = 0;
                0
            }
            WM_PAINT => {
                bar.paint(h);
                return 0;
            }
            _ => return DefWindowProcW(h, msg, w, l),
        };
        InvalidateRect(h, ptr::null(), 0);
        result
    }
}
