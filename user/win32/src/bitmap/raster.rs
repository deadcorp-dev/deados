//! Snapshot SRCCOPY inputs before painting. This also handles overlapping
//! rectangles on a single bitmap and both DIB row orientations.
use super::bits::rgb;
use super::*;

pub(crate) fn draw_icon(dc: Handle, x: i32, y: i32, pixels: &abi::CaptionIcon) -> i32 {
    access(|t| {
        let selected = t.dc(dc)?.selected;
        let clip = t
            .styles
            .iter()
            .find(|s| s.dc == dc)
            .and_then(|s| s.clip.as_deref());
        let image = t
            .images
            .iter_mut()
            .flatten()
            .find(|b| b.handle == selected)
            .ok_or(6u32)?;
        for (i, &color) in pixels.iter().enumerate() {
            let dx = x.saturating_add((i % 16) as i32);
            let dy = y.saturating_add((i / 16) as i32);
            if dx as usize >= image.width
                || dy as usize >= image.height
                || clip.as_ref().is_some_and(|bands| {
                    !bands
                        .iter()
                        .any(|r| dx >= r.left && dx < r.right && dy >= r.top && dy < r.bottom)
                })
            {
                continue;
            }
            let (dx, dy) = (dx as usize, dy as usize);
            let base = if color & 0x80000000 != 0 {
                image.read(dx, dy)
            } else {
                0
            };
            image.write(dx, dy, base ^ (color & 0xffffff));
        }
        Ok(1)
    })
}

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
    let mut h = unsafe { info.read_unaligned() };
    // Windows 26100 also accepts sizeof(BITMAPINFO) for direct RGB.
    // The trailing RGBQUAD is not a palette for these 32-bit scans.
    if usage != 0
        || !matches!(h.size, 40 | 44)
        || h.planes != 1
        || h.bit_count != 32
        || h.compression != 0
    {
        return error(50);
    }
    // Complete scans only. Both DIB orientations have the same visible origin.
    if sx != 0 || sy != 0 || sw != h.width || sh <= 0 || sh as u32 != h.height.unsigned_abs() {
        return error(50);
    }
    // A window DC cannot alias the caller's pixel buffer. When no scaling,
    // clipping or batching is needed, let the upload service walk the
    // original rows directly, including bottom-up scans.
    if !local(dest)
        && op == 0xcc0020
        && width == sw
        && height == sh
        && (1..=8192).contains(&width)
        && height <= 8192
        && width * height <= 1024 * 1024
        && valid(dest)
        && access(|t| Ok(!t.styles.iter().any(|s| s.dc == dest && s.clip.is_some())))
    {
        h.size = 40;
        return unsafe {
            SetDIBitsToDevice(
                dest,
                x,
                y,
                width as u32,
                height as u32,
                0,
                0,
                0,
                height as u32,
                bits,
                &h,
                0,
            )
        };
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
    let (x, y) = mapping(dest).device(x, y);
    let (sx, sy) = match source {
        Source::Dc(dc) => mapping(dc).device(sx, sy),
        Source::Dib { .. } => (sx, sy),
    };
    if sx < 0
        || sy < 0
        || sx.checked_add(sw).is_none()
        || sy.checked_add(sh).is_none()
        || !valid(dest)
        || matches!(source, Source::Dc(dc) if !valid(dc))
    {
        return error(87);
    }
    let (mut w, mut h, mut sw, mut sh) =
        (width as usize, height as usize, sw as usize, sh as usize);
    access(|t| {
        let mode = if local(dest) {
            t.dc(dest)?.stretch
        } else {
            native(abi::STRETCH_MODE, dest as u64, 0, 0) as i32
        };
        if !matches!(mode, 1..=3) {
            return Err(50);
        }
        let input = if let Source::Dc(dc) = source
            && local(dc)
        {
            let b = t.surface(dc)?;
            // Windows 26100 clips an unscaled SRCCOPY to the source bitmap.
            // Leave the destination outside the intersection untouched.
            if (w, h) == (sw, sh) {
                w = w.min(b.width.saturating_sub(sx as usize));
                h = h.min(b.height.saturating_sub(sy as usize));
                if w == 0 || h == 0 {
                    return Err(87);
                }
                (sw, sh) = (w, h);
            } else if sx as usize + sw > b.width || sy as usize + sh > b.height {
                return Err(87);
            }
            Some(b)
        } else {
            None
        };
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(w * h).map_err(|_| 8u32)?;
        // Read an unscaled window source in bounded bands. A worker
        // rendering to a DIB can share its process's DC without taking
        // ownership of the window's input queue.
        if let Source::Dc(dc) = source
            && input.is_none()
            && (w, h) == (sw, sh)
        {
            pixels.resize(w * h, 0u32);
            let rows = 1024 * 1024 / w;
            for top in (0..h).step_by(rows) {
                let packet = abi::Blit {
                    x: sx,
                    y: sy + top as i32,
                    width: w as u32,
                    height: (h - top).min(rows) as u32,
                    stride: w as u32 * 4,
                    bottom_up: 0,
                    pixels: pixels[top * w..].as_mut_ptr() as u64,
                };
                if native(abi::READ_BLIT, dc as u64, (&raw const packet) as u64, 0) != 1 {
                    return Err(87);
                }
            }
            // Match GetPixel's RGB result even for a window with alpha.
            for pixel in &mut pixels {
                *pixel &= 0x00ff_ffff;
            }
        }
        let first_row = pixels.len() / w;
        for j in first_row..h {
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
                            let at = drawing::coordinates(sx + u as i32, sy + v as i32);
                            let c = native(abi::READ_PIXEL, dc as u64, at, 0) as u32;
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
            right: x.checked_add(w as i32).ok_or(87u32)?,
            bottom: y.checked_add(h as i32).ok_or(87u32)?,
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
                    if upload_window(dest, r.left, top, cols, lines, &pixels[start..]) == 0 {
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MaskBlt(
    dc: Handle,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    src: Handle,
    sx: i32,
    sy: i32,
    mask: Handle,
    mx: i32,
    my: i32,
    rop: u32,
) -> i32 {
    let (fg, bg) = ((rop >> 16) & 255, rop >> 24);
    if fg == bg {
        return unsafe { BitBlt(dc, x, y, w, h, src, sx, sy, rop & 0xffffff) };
    }
    if !matches!((fg, bg), (0xcc, 0xaa) | (0xaa, 0xcc)) || !local(src) || !local(dc) {
        return error(50);
    }
    let (x, y) = mapping(dc).device(x, y);
    let (sx, sy) = mapping(src).device(sx, sy);
    if w <= 0 || h <= 0 || [mx, my, sx, sy].iter().any(|&v| v < 0) {
        return error(87);
    }
    access(|t| {
        let mut pixels = Vec::new();
        let (w, h) = (w as usize, h as usize);
        let source = t.surface(src)?;
        if sx as usize + w > source.width || sy as usize + h > source.height {
            return Err(87);
        }
        pixels.try_reserve_exact(w * h).map_err(|_| 8u32)?;
        for j in 0..h {
            for i in 0..w {
                pixels.push(Some(source.read(sx as usize + i, sy as usize + j)))
            }
        }
        let m = t.image(mask)?;
        if m.depth != 1 || mx as usize + w > m.width || my as usize + h > m.height {
            return Err(87);
        }
        for (i, p) in pixels.iter_mut().enumerate() {
            if (m.read(mx as usize + i % w, my as usize + i / w) != 0) != (fg == 0xcc) {
                *p = None
            }
        }
        t.style(dc)?;
        for (i, p) in pixels.into_iter().enumerate() {
            let Some(pixel) = p else { continue };
            let a = x.saturating_add((i % w) as i32);
            let b = y.saturating_add((i / w) as i32);
            if !t.allowed(dc, a, b) {
                continue;
            }
            let out = t.surface(dc)?;
            if (a as usize) < out.width && (b as usize) < out.height {
                out.write(a as usize, b as usize, pixel)
            }
        }
        Ok(1)
    })
}
