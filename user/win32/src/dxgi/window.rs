//! Common DXGI window geometry and opaque software presentation.
use super::{Guid, INVALID};
use crate::{Handle, guid};
const MEMORY: i32 = 0x8007000eu32 as i32;
use alloc::vec::Vec;

pub(super) const RGBA: u32 = 28;
pub(super) const SWAP: Guid = guid(0x310d36a0_d2e7_4c0a_aa04_6a9d23b8886a);
pub(super) const SUBOBJECT: Guid = guid(0x3d3e0379_f9de_4d58_bb6c_18d62992f1a6);

#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::dxgi) struct ChainDesc {
    pub width: u32,
    pub height: u32,
    pub refresh: [u32; 2],
    pub format: u32,
    pub scan: u32,
    pub scaling: u32,
    pub samples: u32,
    pub quality: u32,
    pub usage: u32,
    pub count: u32,
    pub window: Handle,
    pub windowed: i32,
    pub effect: u32,
    pub flags: u32,
}
const _: () = {
    let wide = size_of::<Handle>() == 8;
    assert!(size_of::<ChainDesc>() == if wide { 72 } else { 60 });
    assert!(core::mem::offset_of!(ChainDesc, window) == if wide { 48 } else { 44 });
    assert!(core::mem::offset_of!(ChainDesc, flags) == if wide { 64 } else { 56 });
};

#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct Desc1 {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub stereo: i32,
    pub samples: u32,
    pub quality: u32,
    pub usage: u32,
    pub count: u32,
    pub scaling: u32,
    pub effect: u32,
    pub alpha: u32,
    pub flags: u32,
}
#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct FullDesc {
    pub refresh: [u32; 2],
    pub scan: u32,
    pub scaling: u32,
    pub windowed: i32,
}
#[repr(C)]
pub(super) struct PresentParams {
    pub count: u32,
    pub dirty: *const crate::Rect,
    pub scroll: *const crate::Rect,
    pub offset: *const [i32; 2],
}
const _: () = {
    assert!(size_of::<Desc1>() == 48);
    assert!(core::mem::offset_of!(Desc1, count) == 28);
    assert!(size_of::<FullDesc>() == 20);
    assert!(core::mem::offset_of!(PresentParams, dirty) == size_of::<usize>());
    assert!(size_of::<PresentParams>() == 4 * size_of::<usize>());
};

pub(super) fn client(window: Handle) -> Option<(u32, u32)> {
    let mut r = crate::Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { crate::GetClientRect(window, &mut r) } == 0 {
        return None;
    }
    Some((
        r.right.saturating_sub(r.left).clamp(0, 8192) as u32,
        r.bottom.saturating_sub(r.top).clamp(0, 8192) as u32,
    ))
}

pub(super) fn present_pixels(
    window: Handle,
    (w, h): (u32, u32),
    (sw, sh): (u32, u32),
    format: u32,
    src: &[u32],
) -> i32 {
    let (w, h) = (w as usize, h as usize);
    let (sw, sh) = (sw as usize, sh as usize);
    // Bound each GDI transfer to 4 MiB. Windowed swaps ignore source alpha.
    let rows = h.min((4 << 20) / (4 * w));
    let mut band = Vec::new();
    if band.try_reserve_exact(rows * w).is_err() {
        return MEMORY;
    }
    band.resize(rows * w, 0u32);
    let dc = unsafe { crate::GetDC(window) };
    if dc == 0 {
        return INVALID;
    }
    let mut status = 0;
    for y in (0..h).step_by(rows) {
        let n = rows.min(h - y);
        for row in 0..n {
            let offset = ((y + row) * sh / h) * sw;
            for x in 0..w {
                let p = src[offset + x * sw / w];
                band[row * w + x] = if format == RGBA {
                    0xff000000 | (p & 0xff00) | ((p & 0xff) << 16) | ((p >> 16) & 0xff)
                } else {
                    p | 0xff000000
                };
            }
        }
        if unsafe { crate::dib(dc, 0, y as i32, w, n, &band) } == 0 {
            status = INVALID;
            break;
        }
    }
    unsafe {
        crate::ReleaseDC(window, dc);
    }
    status
}
