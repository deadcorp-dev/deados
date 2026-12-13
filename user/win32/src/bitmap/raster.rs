//! Snapshot SRCCOPY inputs before painting. This also handles overlapping
//! rectangles on a single bitmap and both DIB row orientations.
use super::bits::rgb;
use super::*;

pub(crate) fn pixel(dc: Handle, x: i32, y: i32, value: Option<u32>) -> u32 {
    access(|t| {
        let b = t.surface(dc)?;
        let (x, y) = (x as usize, y as usize);
        if x >= b.width || y >= b.height {
            return Ok(u32::MAX);
        }
        if let Some(color) = value {
            b.write(x, y, rgb(color));
        }
        Ok(rgb(b.read(x, y)))
    })
}

pub(crate) unsafe fn upload(
    dc: Handle,
    x: i32,
    y: i32,
    h: &BitmapInfoHeader,
    bits: *const u8,
) -> i32 {
    let (w, rows) = (h.width as usize, h.height.unsigned_abs() as usize);
    if w == 0 || rows == 0 || rows > 8192 || w * rows > MAX_PIXELS {
        return error(87);
    }
    access(|t| {
        let b = t.surface(dc)?;
        for j in 0..rows {
            let dy = y.wrapping_add(j as i32) as usize;
            if dy >= b.height {
                continue;
            }
            let line = if h.height < 0 { j } else { rows - 1 - j };
            for i in 0..w {
                let dx = x.wrapping_add(i as i32) as usize;
                if dx < b.width {
                    b.write(dx, dy, unsafe {
                        bits.cast::<u32>().add(line * w + i).read_unaligned()
                    });
                }
            }
        }
        Ok(rows as i32)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BitBlt(
    dest: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: Handle,
    sx: i32,
    sy: i32,
    op: u32,
) -> i32 {
    unsafe { StretchBlt(dest, x, y, width, height, source, sx, sy, width, height, op) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StretchBlt(
    dest: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: Handle,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    op: u32,
) -> i32 {
    stretch(
        dest,
        x,
        y,
        width,
        height,
        Source::Dc(source),
        sx,
        sy,
        sw,
        sh,
        op,
    )
}

enum Source {
    Dc(Handle),
    // A validated BI_RGB input with tightly packed DWORD pixels.
    Dib {
        data: *const u32,
        stride: usize,
        height: i32,
    },
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StretchDIBits(
    dest: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    bits: *const c_void,
    info: *const BitmapInfoHeader,
    usage: u32,
    op: u32,
) -> i32 {
    if bits.is_null() || info.is_null() {
        return error(87);
    }
    let h = unsafe { info.read_unaligned() };
    if usage != 0 || h.size != 40 || h.planes != 1 || h.bit_count != 32 || h.compression != 0 {
        return error(50);
    }
    // Complete scans only. Both DIB orientations have the same visible origin.
    if sx != 0 || sy != 0 || sw != h.width || sh <= 0 || sh as u32 != h.height.unsigned_abs() {
        return error(50);
    }
    let source = Source::Dib {
        data: bits.cast(),
        stride: sw as usize,
        height: h.height,
    };
    if stretch(dest, x, y, width, height, source, sx, sy, sw, sh, op) == 0 {
        0
    } else {
        sh
    }
}

fn stretch(
    dest: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: Source,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    op: u32,
) -> i32 {
    if op != 0xcc0020
        || ![sw, sh, width, height]
            .iter()
            .all(|n| (1..=8192).contains(n))
        || width.max(sw) as usize * height.max(sh) as usize > MAX_PIXELS
    {
        return error(50);
    }
    if sx < 0
        || sy < 0
        || sx.checked_add(sw).is_none()
        || sy.checked_add(sh).is_none()
        || !valid(dest)
        || matches!(source, Source::Dc(dc) if !valid(dc))
    {
        return error(87);
    }
    let (w, h, sw, sh) = (width as usize, height as usize, sw as usize, sh as usize);
    access(|t| {
        let mode = if local(dest) {
            t.dc(dest)?.stretch
        } else {
            native(abi::STRETCH_MODE, dest as u64, 0, 0) as i32
        };
        if !matches!(mode, 1..=3) {
            return Err(50);
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(w * h).map_err(|_| 8u32)?;
        let input = if let Source::Dc(dc) = source
            && local(dc)
        {
            let b = t.surface(dc)?;
            if sx as usize + sw > b.width || sy as usize + sh > b.height {
                return Err(87);
            }
            Some(b)
        } else {
            None
        };
        for j in 0..h {
            for i in 0..w {
                let left = i * sw / w;
                let top = j * sh / h;
                let right = if mode == 3 {
                    left + 1
                } else {
                    ((i + 1) * sw / w).max(left + 1)
                };
                let bottom = if mode == 3 {
                    top + 1
                } else {
                    ((j + 1) * sh / h).max(top + 1)
                };
                let mut color = if mode == 1 { u32::MAX } else { 0 };
                for v in top..bottom {
                    for u in left..right {
                        let sample = if let Some(b) = input.as_ref() {
                            b.read(sx as usize + u, sy as usize + v)
                        } else if let Source::Dib {
                            data,
                            stride,
                            height,
                        } = source
                        {
                            let row = if height < 0 { v } else { sh - 1 - v };
                            // The caller supplies all scans, bounded by the validated source size.
                            unsafe { data.add(row * stride + u).read_unaligned() }
                        } else {
                            let Source::Dc(dc) = source else {
                                unreachable!()
                            };
                            let c = unsafe { GetPixel(dc, sx + u as i32, sy + v as i32) };
                            if c == u32::MAX {
                                return Err(87);
                            }
                            rgb(c)
                        };
                        if mode == 1 {
                            color &= sample;
                        } else {
                            color |= sample;
                        }
                    }
                }
                pixels.push(color);
            }
        }
        let bounds = Rect {
            left: x,
            top: y,
            right: x.checked_add(width).ok_or(87u32)?,
            bottom: y.checked_add(height).ok_or(87u32)?,
        };
        let clip = t
            .styles
            .iter()
            .find(|s| s.dc == dest)
            .and_then(|s| s.clip.as_deref());
        let pieces = if let Some(clip) = clip {
            regions::combine(clip, &[bounds], 1)?
        } else {
            Vec::new()
        };
        let rects = if clip.is_some() {
            &pieces[..]
        } else {
            core::slice::from_ref(&bounds)
        };
        if local(dest) {
            let b = t.surface(dest)?;
            for r in rects {
                for dy in r.top.max(0)..r.bottom.min(b.height as i32) {
                    for dx in r.left.max(0)..r.right.min(b.width as i32) {
                        b.write(
                            dx as usize,
                            dy as usize,
                            pixels[(dy - y) as usize * w + (dx - x) as usize],
                        );
                    }
                }
            }
        } else {
            for r in rects {
                // The window upload service accepts only packed rows up to 4 MiB.
                let cols = (r.right - r.left) as usize;
                let batch = if cols == w { 1024 * 1024 / w } else { 1 };
                let mut top = r.top;
                while top < r.bottom {
                    let lines = batch.min((r.bottom - top) as usize);
                    let start = (top - y) as usize * w + (r.left - x) as usize;
                    if unsafe { dib(dest, r.left, top, cols, lines, &pixels[start..]) } == 0 {
                        return Err(87);
                    }
                    top += lines as i32;
                }
            }
        }
        Ok(1)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateIconIndirect(info: *const deados_bindings::IconInfo) -> Handle {
    let Some(info) = (unsafe { info.as_ref() }) else {
        return error(87);
    };
    if info.color.is_null() {
        return error(50);
    }
    let mut pixels = [0u32; 256];
    let captured: bool = access(|t| {
        let color = t.image(info.color as Handle)?;
        if (color.width, color.height, color.depth) != (16, 16, 32) {
            return Err(50);
        }
        for (i, p) in pixels.iter_mut().enumerate() {
            *p = color.read(i % 16, i / 16);
        }
        let mask = t.image(info.mask as Handle)?;
        if (mask.width, mask.height, mask.depth) != (16, 16, 1) {
            return Err(50);
        }
        let alpha = pixels.iter().any(|p| p >> 24 != 0);
        for (i, p) in pixels.iter_mut().enumerate() {
            *p = if alpha {
                match *p >> 24 {
                    0 => 0x80000000,
                    255 => *p & 0xffffff,
                    _ => return Err(50),
                }
            } else if mask.read(i % 16, i / 16) != 0 {
                *p | 0x80000000
            } else {
                *p
            };
        }
        Ok(true)
    });
    if !captured {
        return 0;
    }
    if info.icon == 0 {
        return unsafe { pointer::create(info.x_hotspot, info.y_hotspot, &pixels) };
    }
    unsafe { icon::insert(pixels) }
}
