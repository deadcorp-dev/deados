//! Client-area scrolling with overlapping copies and exposed region tracking.
use crate::*;
const CHILDREN: u32 = 1;
const INVALIDATE: u32 = 2;
const ERASE: u32 = 4;
fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let r = Rect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}
struct Motion {
    parent: Handle,
    area: Rect,
    x: i32,
    y: i32,
}
unsafe extern "system" fn move_child(child: Handle, param: isize) -> i32 {
    let m = unsafe { &*(param as *const Motion) };
    let mut bounds = Rect::default();
    unsafe {
        if GetParent(child) != m.parent {
            return 1;
        }
        if GetWindowRect(child, &mut bounds) == 0 {
            return 0;
        }
        MapWindowPoints(0, m.parent, (&raw mut bounds).cast(), 2);
        if intersection(m.area, bounds).is_none() {
            return 1;
        }
        SetWindowPos(
            child,
            0,
            bounds.left.saturating_add(m.x),
            bounds.top.saturating_add(m.y),
            0,
            0,
            0x15,
        )
    }
}
unsafe fn scroll(
    window: Handle,
    supplied_dc: Handle,
    dx: i32,
    dy: i32,
    source: *const Rect,
    clip: *const Rect,
    region: Handle,
    output: *mut Rect,
    flags: u32,
) -> Result<i32, u32> {
    if flags & !7 != 0 {
        return Err(50);
    }
    let mut client = Rect::default();
    if supplied_dc != 0 {
        if unsafe { GetClipBox(supplied_dc, &mut client) } == 0 {
            return Err(6);
        }
    } else if window == 0 || unsafe { GetClientRect(window, &mut client) } == 0 {
        return Err(1400);
    }
    let source = unsafe { source.as_ref().copied() }.unwrap_or(client);
    let clip = unsafe { clip.as_ref().copied() }.unwrap_or(client);
    let area = intersection(client, source).and_then(|r| intersection(r, clip));
    let mut damage = alloc::vec::Vec::new();
    if let Some(r) = area
        && (dx != 0 || dy != 0)
    {
        let shifted = Rect {
            left: r.left.saturating_add(dx),
            right: r.right.saturating_add(dx),
            top: r.top.saturating_add(dy),
            bottom: r.bottom.saturating_add(dy),
        };
        let dest = intersection(r, shifted);
        damage = regions::combine(&[r], dest.as_slice(), 4)?;
        if region != 0 {
            unsafe { regions::assign(region, &damage) }?;
        }
        if let Some(d) = dest {
            unsafe {
                let dc = if supplied_dc == 0 {
                    GetDC(window)
                } else {
                    supplied_dc
                };
                if dc == 0 {
                    return Err(6);
                }
                let copied = BitBlt(
                    dc,
                    d.left,
                    d.top,
                    d.right - d.left,
                    d.bottom - d.top,
                    dc,
                    d.left - dx,
                    d.top - dy,
                    0xcc0020,
                );
                let err = GetLastError();
                if supplied_dc == 0 {
                    ReleaseDC(window, dc);
                }
                if copied == 0 {
                    return Err(err);
                }
            }
        }
        if flags & CHILDREN != 0 {
            let motion = Motion {
                parent: window,
                area: source,
                x: dx,
                y: dy,
            };
            if unsafe { EnumChildWindows(window, Some(move_child), (&raw const motion) as isize) }
                == 0
            {
                return Err(unsafe { GetLastError() });
            }
        }
        if flags & (INVALIDATE | ERASE) != 0 {
            for rect in &damage {
                if unsafe { InvalidateRect(window, rect, i32::from(flags & ERASE != 0)) } == 0 {
                    return Err(unsafe { GetLastError() });
                }
            }
        }
    } else if region != 0 {
        unsafe { regions::assign(region, &[]) }?;
    }
    if !output.is_null() {
        unsafe { output.write(regions::bounds(&damage)) }
    }
    Ok(regions::kind(&damage))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScrollWindowEx(
    window: Handle,
    dx: i32,
    dy: i32,
    source: *const Rect,
    clip: *const Rect,
    region: Handle,
    output: *mut Rect,
    flags: u32,
) -> i32 {
    match unsafe { scroll(window, 0, dx, dy, source, clip, region, output, flags) } {
        Ok(kind) => kind,
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScrollWindow(
    window: Handle,
    dx: i32,
    dy: i32,
    source: *const Rect,
    clip: *const Rect,
) -> i32 {
    let flags = INVALIDATE | ERASE | if source.is_null() { CHILDREN } else { 0 };
    i32::from(
        unsafe {
            ScrollWindowEx(
                window,
                dx,
                dy,
                source,
                clip,
                0,
                core::ptr::null_mut(),
                flags,
            )
        } != 0,
    )
}

#[derive(Copy, Clone)]
pub(super) struct Bar {
    min: i32,
    max: i32,
    page: u32,
    pos: i32,
    pub(super) shown: Option<bool>,
    pub(super) disabled: u32,
}
impl Bar {
    pub(super) const NEW: Self = Self {
        min: 0,
        max: 100,
        page: 0,
        pos: 0,
        shown: None,
        disabled: 0,
    };
    fn apply(&mut self, info: &Info) {
        if info.mask & 1 != 0 {
            self.min = info.min;
            self.max = info.max.max(info.min);
        }
        if info.mask & 2 != 0 {
            self.page = info.page;
        }
        if info.mask & 4 != 0 {
            self.pos = info.pos;
        }
        let span = i64::from(self.max) - i64::from(self.min) + 1;
        self.page = i64::from(self.page).min(span) as u32;
        let last = i64::from(self.max) - i64::from(self.page.saturating_sub(1));
        self.pos = self.pos.clamp(self.min, last as i32);
    }
}
#[repr(C)]
#[derive(Default)]
pub struct Info {
    size: u32,
    mask: u32,
    min: i32,
    max: i32,
    page: u32,
    pos: i32,
    track: i32,
}
const _: () = assert!(size_of::<Info>() == 28 && core::mem::offset_of!(Info, pos) == 20);
fn failure(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetScrollInfo(h: Handle, bar: i32, info: *mut Info) -> i32 {
    if bar == 2 {
        return unsafe { SendMessageW(h, 0xea, 0, info as isize) } as i32;
    }
    let Some(s) = (unsafe { info.as_mut() }) else {
        return failure(87);
    };
    if s.size != 28 || bar as u32 > 1 || s.mask & !0x1f != 0 {
        return failure(87);
    }
    let Some(record) = (unsafe { window_record(h) }) else {
        return failure(1400);
    };
    let b = record.bars[bar as usize];
    if s.mask & 1 != 0 {
        s.min = b.min;
        s.max = b.max;
    }
    if s.mask & 2 != 0 {
        s.page = b.page;
    }
    if s.mask & 4 != 0 {
        s.pos = b.pos;
    }
    if s.mask & 16 != 0 {
        s.track = b.pos;
    }
    1
}
unsafe fn update(h: Handle, bar: i32, s: &Info, redraw: i32, previous: bool) -> i32 {
    if s.size != 28 || bar as u32 > 1 || s.mask & !0x1f != 0 {
        return failure(87);
    }
    let mut result = 0;
    if !unsafe {
        change_window(h, |record| {
            let b = &mut record.bars[bar as usize];
            let old = b.pos;
            b.apply(s);
            result = if previous { old } else { b.pos };
        })
    } {
        return failure(1400);
    }
    if redraw != 0 {
        unsafe {
            InvalidateRect(h, core::ptr::null(), 0);
        }
    }
    result
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetScrollInfo(
    h: Handle,
    bar: i32,
    info: *const Info,
    redraw: i32,
) -> i32 {
    if bar == 2 {
        return unsafe { SendMessageW(h, 0xe9, redraw as usize, info as isize) } as i32;
    }
    let Some(s) = (unsafe { info.as_ref() }) else {
        return failure(87);
    };
    unsafe { update(h, bar, s, redraw, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetScrollPos(h: Handle, bar: i32, pos: i32, redraw: i32) -> i32 {
    if bar == 2 {
        return unsafe { SendMessageW(h, 0xe0, pos as usize, redraw as isize) } as i32;
    }
    let info = Info {
        size: 28,
        mask: 4,
        pos,
        min: 0,
        max: 0,
        page: 0,
        track: 0,
    };
    unsafe { update(h, bar, &info, redraw, true) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScrollDC(
    dc: Handle,
    dx: i32,
    dy: i32,
    source: *const Rect,
    clip: *const Rect,
    region: Handle,
    output: *mut Rect,
) -> i32 {
    if dc == 0 {
        return failure(6);
    }
    unsafe { scroll(0, dc, dx, dy, source, clip, region, output, 0) }.map_or_else(failure, |_| 1)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetScrollPos(window: Handle, bar: i32) -> i32 {
    let mut info = Info {
        size: 28,
        mask: 4,
        ..Default::default()
    };
    if unsafe { GetScrollInfo(window, bar, &mut info) } == 0 {
        return 0;
    }
    info.pos
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetScrollRange(
    window: Handle,
    bar: i32,
    min: *mut i32,
    max: *mut i32,
) -> i32 {
    if min.is_null() || max.is_null() {
        return failure(87);
    }
    let mut info = Info {
        size: 28,
        mask: 1,
        ..Default::default()
    };
    unsafe {
        if GetScrollInfo(window, bar, &mut info) == 0 {
            return 0;
        }
        min.write(info.min);
        max.write(info.max);
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetScrollRange(
    window: Handle,
    bar: i32,
    min: i32,
    max: i32,
    redraw: i32,
) -> i32 {
    if i64::from(max) - i64::from(min) > i64::from(i32::MAX) {
        return failure(87);
    }
    let mut info = Info {
        size: 28,
        mask: 1,
        min,
        max,
        ..Default::default()
    };
    unsafe {
        if bar == 2 {
            if IsWindow(window) == 0 {
                return failure(1400);
            }
            SendMessageW(window, 0xe9, redraw as usize, (&raw mut info) as isize);
            return GetScrollInfo(window, bar, &mut info);
        }
        if bar as u32 > 1 {
            return failure(87);
        }
        if !change_window(window, |r| r.bars[bar as usize].apply(&info)) {
            return failure(1400);
        }
        if redraw != 0 {
            InvalidateRect(window, core::ptr::null(), 0);
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShowScrollBar(h: Handle, bar: i32, show: i32) -> i32 {
    if !(0..=3).contains(&bar) {
        return failure(87);
    }
    unsafe {
        if bar == 2 {
            if IsWindow(h) == 0 {
                return failure(1400);
            }
            ShowWindow(h, if show != 0 { 5 } else { 0 });
            return 1;
        }
        if !change_window(h, |record| {
            for i in 0..2 {
                if bar == 3 || bar == i {
                    record.bars[i as usize].shown = Some(show != 0);
                    let flag = 0x100000 << i;
                    if show != 0 {
                        record.style |= flag
                    } else {
                        record.style &= !flag
                    }
                }
            }
        }) {
            return failure(1400);
        }
        InvalidateRect(h, core::ptr::null(), 1);
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnableScrollBar(h: Handle, bar: u32, arrows: u32) -> i32 {
    if bar > 3 || arrows > 3 {
        return failure(87);
    }
    unsafe {
        if bar == 2 {
            if IsWindow(h) == 0 {
                return failure(1400);
            }
            if arrows == 1 || arrows == 2 {
                return failure(50);
            }
            let enable = i32::from(arrows == 0);
            if IsWindowEnabled(h) == enable {
                return 0;
            }
            EnableWindow(h, enable);
            return 1;
        }
        let mut changed = false;
        if !change_window(h, |record| {
            for i in 0..2 {
                if bar == 3 || bar == i {
                    let b = &mut record.bars[i as usize];
                    changed |= b.disabled != arrows;
                    b.disabled = arrows;
                }
            }
        }) {
            return failure(1400);
        }
        if changed {
            InvalidateRect(h, core::ptr::null(), 0);
        }
        i32::from(changed)
    }
}
