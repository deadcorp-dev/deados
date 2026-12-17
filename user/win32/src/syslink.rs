//! Common controls single-anchor SysLink. Navigation belongs to the parent.
use crate::*;
use deados_bindings::comctl32::NotifyHeader;

#[repr(C)]
struct Item {
    mask: u32,
    index: i32,
    state: u32,
    state_mask: u32,
    id: [u16; 48],
    url: [u16; 2084],
}
#[repr(C)]
struct Notification {
    header: NotifyHeader,
    item: Item,
}
const _: () = {
    assert!(size_of::<Item>() == 4280 && core::mem::offset_of!(Item, url) == 112);
    assert!(core::mem::offset_of!(Notification, item) == size_of::<NotifyHeader>());
    assert!(size_of::<Notification>() == if size_of::<Handle>() == 8 { 4304 } else { 4292 });
};
fn starts(text: &[u16], prefix: &[u8]) -> bool {
    text.len() >= prefix.len()
        && text
            .iter()
            .zip(prefix)
            .all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(b))
}
fn attribute(tag: &[u16], name: &[u8], out: &mut [u16]) {
    let Some(i) = tag.windows(name.len()).position(|v| starts(v, name)) else {
        return;
    };
    let rest = &tag[i + name.len()..];
    if !matches!(rest.first(), Some(34 | 39)) {
        return;
    }
    if let Some(len) = rest[1..].iter().position(|&c| c == rest[0])
        && len < out.len()
    {
        out[..len].copy_from_slice(&rest[1..1 + len]);
    }
}
fn anchor(record: &Window) -> Option<(&[u16], &[u16])> {
    let text = &record.text[..record.text_len];
    if !starts(text, b"<a") {
        return None;
    }
    let end = text.iter().position(|&c| c == 62)?;
    let label = &text[end + 1..];
    let close = label.windows(4).position(|v| starts(v, b"</a>"))?;
    if close + 4 != label.len() {
        return None;
    }
    Some((&text[..end], &label[..close]))
}
fn describe(r: &Window, tag: &[u16], item: &mut Item) {
    item.index = 0;
    if item.mask & 2 != 0 {
        item.state = r.state & item.state_mask;
    }
    if item.mask & 4 != 0 {
        item.id.fill(0);
        attribute(tag, b"id=", &mut item.id);
    }
    if item.mask & 8 != 0 {
        item.url.fill(0);
        attribute(tag, b"href=", &mut item.url);
    }
}
pub(crate) unsafe extern "system" fn procedure(h: Handle, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        if let Some(v) = controls::control_font(h, msg, w, l) {
            return v;
        }
        let Some(r) = window_record(h) else {
            return 0;
        };
        let link = anchor(&r);
        let label = link.map_or(&r.text[..r.text_len], |(_, s)| s);
        match msg {
            0x81 => {
                change_window(h, |r| {
                    r.state = if r.style & 0x8000000 == 0 { 2 } else { 0 }
                });
                1
            }
            0x87 => 0x80,
            7 | 8 | 10 => {
                let bit = if msg == 10 { 2 } else { 1 };
                change_window(h, |r| {
                    if msg == 7 || msg == 10 && w != 0 {
                        r.state |= bit
                    } else {
                        r.state &= !bit
                    }
                });
                InvalidateRect(h, core::ptr::null(), 1);
                0
            }
            0x701 => {
                let Some(dc) = controls::FontDc::new(h) else {
                    return 0;
                };
                let mut size = Size::default();
                if GetTextExtentPoint32W(dc.handle, label.as_ptr(), label.len() as i32, &mut size)
                    == 0
                {
                    return 0;
                }
                if l != 0 {
                    (l as *mut Size).write_unaligned(size);
                }
                size.height as isize
            }
            0x702 | 0x703 if l != 0 => {
                let Some((tag, _)) = link else {
                    return 0;
                };
                let item = &mut *(l as *mut Item);
                if item.index != 0 || item.mask & !15 != 0 {
                    return 0;
                }
                if msg == 0x703 {
                    describe(&r, tag, item);
                } else {
                    if item.mask & !3 != 0 {
                        return 0;
                    }
                    if item.mask & 2 != 0 {
                        change_window(h, |r| {
                            r.state = (r.state & !item.state_mask) | (item.state & item.state_mask)
                        });
                        InvalidateRect(h, core::ptr::null(), 1);
                    }
                }
                1
            }
            WM_PAINT => {
                let mut paint = PaintStruct::new();
                let dc = BeginPaint(h, &mut paint);
                if dc == 0 {
                    return 0;
                }
                let mut rect = Rect::default();
                GetClientRect(h, &mut rect);
                FillRect(dc, &rect, GetSysColorBrush(15));
                if r.font != 0 {
                    SelectObject(dc, r.font);
                }
                SetBkMode(dc, 1);
                SetTextColor(
                    dc,
                    if r.state & 2 == 0 {
                        GetSysColor(17)
                    } else if r.state & 4 != 0 {
                        0x800080
                    } else {
                        0xcc4400
                    },
                );
                DrawTextW(dc, label.as_ptr(), label.len() as i32, &mut rect, 0x824);
                if r.state & 1 != 0 {
                    native(abi::FOCUS_RECT, dc as u64, &raw const rect as u64, 0);
                }
                EndPaint(h, &paint);
                0
            }
            0x201 if r.state & 2 != 0 => {
                SetFocus(h);
                SetCapture(h);
                0
            }
            0x202 | 0x100 if r.state & 2 != 0 => {
                let Some((tag, _)) = link else {
                    return 0;
                };
                if msg == 0x202 {
                    if GetCapture() != h {
                        return 0;
                    }
                    ReleaseCapture();
                    let mut rect = Rect::default();
                    GetClientRect(h, &mut rect);
                    let x = l as i16 as i32;
                    let y = (l >> 16) as i16 as i32;
                    if x < 0 || x >= rect.right || y < 0 || y >= rect.bottom {
                        return 0;
                    }
                } else if w != 13 {
                    return DefWindowProcW(h, msg, w, l);
                }
                let mut n = Notification {
                    header: NotifyHeader {
                        window: h as deados_bindings::Handle,
                        id: r.control_id,
                        code: if msg == 0x202 {
                            (-2i32) as u32
                        } else {
                            (-4i32) as u32
                        },
                    },
                    item: Item {
                        mask: 15,
                        index: 0,
                        state: 0,
                        state_mask: 31,
                        id: [0; 48],
                        url: [0; 2084],
                    },
                };
                describe(&r, tag, &mut n.item);
                SendMessageW(r.parent, 0x4e, r.control_id, &raw const n as isize);
                0
            }
            _ => DefWindowProcW(h, msg, w, l),
        }
    }
}
