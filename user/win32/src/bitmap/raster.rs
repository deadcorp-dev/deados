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
        if b.depth == 32
            && x >= -(w as i32)
            && y >= -(rows as i32)
            && x < b.width as i32
            && y < b.height as i32
        {
            let sx0 = (-x).max(0) as usize;
            let sx1 = (b.width as i32 - x).min(w as i32) as usize;
            let sy0 = (-y).max(0) as usize;
            let sy1 = (b.height as i32 - y).min(rows as i32) as usize;
            if sx0 < sx1 && sy0 < sy1 {
                let cols = sx1 - sx0;
                let copy_rows = sy1 - sy0;
                let dx0 = x.max(0) as usize;
                let dy0 = y.max(0) as usize;
                let src_top_down = h.height < 0;
                let dst_ptr = b.pixel_ptr();
                if cols == w && cols == b.width && src_top_down == b.top_down {
                    let src_start = if src_top_down { sy0 } else { rows - sy1 };
                    let dst_start = if b.top_down { dy0 } else { b.height - (dy0 + copy_rows) };
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            bits.add(src_start * w * 4),
                            dst_ptr.add(dst_start * b.width).cast::<u8>(),
                            cols * copy_rows * 4,
                        );
                    }
                } else {
                    for j in sy0..sy1 {
                        let dy = (y + j as i32) as usize;
                        let line = if src_top_down { j } else { rows - 1 - j };
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                bits.add((line * w + sx0) * 4),
                                dst_ptr.add(b.row_words(dy) + dx0).cast::<u8>(),
                                cols * 4,
                            );
                        }
                    }
                }
            }
            return Ok(rows as i32);
        }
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

fn upload_window_raw(
    dc: Handle,
    x: i32,
    y: i32,
    width: usize,
    height: usize,
    bottom_up: u32,
    pixels: *const u32,
) -> i32 {
    if width > 8192 || height > 8192 {
        return 0;
    }
    let packet = abi::Blit {
        x,
        y,
        width: width as u32,
        height: height as u32,
        stride: width as u32 * 4,
        bottom_up,
        pixels: pixels as u64,
    };
    i32::try_from(native(abi::BLIT, dc as u64, (&raw const packet) as u64, 0)).unwrap_or(0)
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
    let (sxu, syu) = (sx as usize, sy as usize);
    access(|t| {
        let mode = if local(dest) {
            t.dc(dest)?.stretch
        } else {
            native(abi::STRETCH_MODE, dest as u64, 0, 0) as i32
        };
        if !matches!(mode, 1..=3) {
            return Err(50);
        }
        let src_idx = if let Source::Dc(dc) = source
            && local(dc)
        {
            let idx = t.surface_index(dc)?;
            let b = t.images[idx].as_ref().ok_or(6u32)?;
            // Windows 26100 clips an unscaled SRCCOPY to the source bitmap.
            // Leave the destination outside the intersection untouched.
            if (w, h) == (sw, sh) {
                w = w.min(b.width.saturating_sub(sxu));
                h = h.min(b.height.saturating_sub(syu));
                if w == 0 || h == 0 {
                    return Err(87);
                }
                (sw, sh) = (w, h);
            } else if sxu + sw > b.width || syu + sh > b.height {
                return Err(87);
            }
            Some(idx)
        } else {
            None
        };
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
        let single;
        let pieces;
        let rects: &[Rect] = match clip {
            None => core::slice::from_ref(&bounds),
            Some([]) => &[],
            Some(&[c]) => {
                single = Rect {
                    left: bounds.left.max(c.left),
                    top: bounds.top.max(c.top),
                    right: bounds.right.min(c.right),
                    bottom: bounds.bottom.min(c.bottom),
                };
                if single.left < single.right && single.top < single.bottom {
                    core::slice::from_ref(&single)
                } else {
                    &[]
                }
            }
            Some(clip) => {
                pieces = regions::combine(clip, &[bounds], 1)?;
                &pieces[..]
            }
        };

        // Fast zero-allocation paths for local -> local (distinct or self-blit 1:1 / DDA stretch).
        if let Some(s_idx) = src_idx
            && local(dest)
        {
            let d_idx = t.surface_index(dest)?;
            if (w, h) == (sw, sh) {
                if s_idx != d_idx {
                    let (src_img, dst_img) = if s_idx < d_idx {
                        let (lo, hi) = t.images.split_at_mut(d_idx);
                        (lo[s_idx].as_ref().ok_or(6u32)?, hi[0].as_mut().ok_or(6u32)?)
                    } else {
                        let (lo, hi) = t.images.split_at_mut(s_idx);
                        (hi[0].as_ref().ok_or(6u32)?, lo[d_idx].as_mut().ok_or(6u32)?)
                    };
                    if src_img.depth == 32 && dst_img.depth == 32 {
                        let s_ptr = src_img.pixels();
                        let d_ptr = dst_img.pixel_ptr();
                        let (s_w, s_h, s_td) = (src_img.width, src_img.height, src_img.top_down);
                        let (d_w, d_h, d_td) = (dst_img.width, dst_img.height, dst_img.top_down);
                        for r in rects {
                            let y0 = r.top.max(0);
                            let y1 = r.bottom.min(d_h as i32);
                            let x0 = r.left.max(0);
                            let x1 = r.right.min(d_w as i32);
                            if x0 >= x1 || y0 >= y1 {
                                continue;
                            }
                            let cols = (x1 - x0) as usize;
                            let rows = (y1 - y0) as usize;
                            let src_x0 = sxu + (x0 - x) as usize;
                            let src_y0 = syu + (y0 - y) as usize;
                            if cols == s_w && cols == d_w && s_td == d_td && src_x0 == 0 && x0 == 0
                            {
                                let s_off = if s_td {
                                    src_y0 * s_w
                                } else {
                                    (s_h - src_y0 - rows) * s_w
                                };
                                let d_off = if d_td {
                                    y0 as usize * d_w
                                } else {
                                    (d_h - y0 as usize - rows) * d_w
                                };
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        s_ptr.add(s_off),
                                        d_ptr.add(d_off),
                                        rows * cols,
                                    );
                                }
                            } else {
                                for row in 0..rows {
                                    let s_off = src_img.row_words(src_y0 + row) + src_x0;
                                    let d_off = dst_img.row_words(y0 as usize + row) + x0 as usize;
                                    unsafe {
                                        core::ptr::copy_nonoverlapping(
                                            s_ptr.add(s_off),
                                            d_ptr.add(d_off),
                                            cols,
                                        );
                                    }
                                }
                            }
                        }
                    } else {
                        for r in rects {
                            let y0 = r.top.max(0);
                            let y1 = r.bottom.min(dst_img.height as i32);
                            let x0 = r.left.max(0);
                            let x1 = r.right.min(dst_img.width as i32);
                            for dy in y0..y1 {
                                let sy_row = syu + (dy - y) as usize;
                                for dx in x0..x1 {
                                    let px = src_img.read(sxu + (dx - x) as usize, sy_row);
                                    dst_img.write(dx as usize, dy as usize, px);
                                }
                            }
                        }
                    }
                    return Ok(1);
                } else if rects.len() == 1 {
                    let img = t.images[d_idx].as_mut().ok_or(6u32)?;
                    if img.depth == 32 {
                        let r = rects[0];
                        let y0 = r.top.max(0);
                        let y1 = r.bottom.min(img.height as i32);
                        let x0 = r.left.max(0);
                        let x1 = r.right.min(img.width as i32);
                        if x0 < x1 && y0 < y1 {
                            let cols = (x1 - x0) as usize;
                            let rows = (y1 - y0) as usize;
                            let src_x0 = sxu + (x0 - x) as usize;
                            let src_y0 = syu + (y0 - y) as usize;
                            let ptr = img.pixel_ptr();
                            // Copy bottom-to-top when scrolling downward in logical coordinates
                            // so overlapping rows are read before being overwritten.
                            if y > sy {
                                for row in (0..rows).rev() {
                                    let s_off = img.row_words(src_y0 + row) + src_x0;
                                    let d_off = img.row_words(y0 as usize + row) + x0 as usize;
                                    unsafe {
                                        core::ptr::copy(ptr.add(s_off), ptr.add(d_off), cols);
                                    }
                                }
                            } else {
                                for row in 0..rows {
                                    let s_off = img.row_words(src_y0 + row) + src_x0;
                                    let d_off = img.row_words(y0 as usize + row) + x0 as usize;
                                    unsafe {
                                        core::ptr::copy(ptr.add(s_off), ptr.add(d_off), cols);
                                    }
                                }
                            }
                        }
                        return Ok(1);
                    }
                }
            } else if s_idx != d_idx {
                let (src_img, dst_img) = if s_idx < d_idx {
                    let (lo, hi) = t.images.split_at_mut(d_idx);
                    (lo[s_idx].as_ref().ok_or(6u32)?, hi[0].as_mut().ok_or(6u32)?)
                } else {
                    let (lo, hi) = t.images.split_at_mut(s_idx);
                    (hi[0].as_ref().ok_or(6u32)?, lo[d_idx].as_mut().ok_or(6u32)?)
                };
                if src_img.depth == 32 && dst_img.depth == 32 {
                    let s_ptr = src_img.pixels();
                    let d_ptr = dst_img.pixel_ptr();
                    let x_step_q = sw / w;
                    let x_step_r = sw % w;
                    let y_step_q = sh / h;
                    let y_step_r = sh % h;
                    let nearest = mode == 3 || (sw <= w && sh <= h);
                    for r in rects {
                        let y0 = r.top.max(0);
                        let y1 = r.bottom.min(dst_img.height as i32);
                        let x0 = r.left.max(0);
                        let x1 = r.right.min(dst_img.width as i32);
                        if x0 >= x1 || y0 >= y1 {
                            continue;
                        }
                        let cols = (x1 - x0) as usize;
                        let x_num0 = (x0 - x) as usize * sw;
                        let u_init = x_num0 / w;
                        let x_rem_init = x_num0 % w;
                        let y_num0 = (y0 - y) as usize * sh;
                        let mut top = y_num0 / h;
                        let mut y_rem = y_num0 % h;
                        let mut prev_span: Option<(usize, usize, usize)> = None;
                        for dy in y0..y1 {
                            let mut next_top = top + y_step_q;
                            let mut next_y_rem = y_rem + y_step_r;
                            if next_y_rem >= h {
                                next_y_rem -= h;
                                next_top += 1;
                            }
                            let bottom = if nearest { top + 1 } else { next_top.max(top + 1) };
                            let d_off = dst_img.row_words(dy as usize) + x0 as usize;
                            if let Some((p_top, p_bot, p_off)) = prev_span
                                && p_top == top
                                && p_bot == bottom
                            {
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        d_ptr.add(p_off),
                                        d_ptr.add(d_off),
                                        cols,
                                    );
                                }
                            } else if nearest {
                                let sp = unsafe { s_ptr.add(src_img.row_words(syu + top) + sxu) };
                                let dp = unsafe { d_ptr.add(d_off) };
                                let mut u = u_init;
                                let mut x_rem = x_rem_init;
                                for i in 0..cols {
                                    unsafe { dp.add(i).write(sp.add(u).read()) };
                                    u += x_step_q;
                                    x_rem += x_step_r;
                                    let carry = usize::from(x_rem >= w);
                                    u += carry;
                                    x_rem = x_rem.wrapping_sub(carry.wrapping_neg() & w);
                                }
                                prev_span = Some((top, bottom, d_off));
                            } else {
                                let dp = unsafe { d_ptr.add(d_off) };
                                let mut left = u_init;
                                let mut x_rem = x_rem_init;
                                for i in 0..cols {
                                    let mut next_left = left + x_step_q;
                                    let mut next_x_rem = x_rem + x_step_r;
                                    if next_x_rem >= w {
                                        next_x_rem -= w;
                                        next_left += 1;
                                    }
                                    let right = next_left.max(left + 1);
                                    let mut color = if mode == 1 { u32::MAX } else { 0 };
                                    for v in top..bottom {
                                        let sp =
                                            unsafe { s_ptr.add(src_img.row_words(syu + v) + sxu) };
                                        if mode == 1 {
                                            for u in left..right {
                                                color &= unsafe { sp.add(u).read() };
                                            }
                                        } else {
                                            for u in left..right {
                                                color |= unsafe { sp.add(u).read() };
                                            }
                                        }
                                    }
                                    unsafe { dp.add(i).write(color) };
                                    left = next_left;
                                    x_rem = next_x_rem;
                                }
                                prev_span = Some((top, bottom, d_off));
                            }
                            top = next_top;
                            y_rem = next_y_rem;
                        }
                    }
                    return Ok(1);
                }
            }
        }

        // Fast zero-allocation path for unscaled 32-bit local -> window DC:
        // a window DC lives in win32k so it cannot alias a user-mode bitmap.
        if let Some(s_idx) = src_idx
            && !local(dest)
            && (w, h) == (sw, sh)
        {
            let src_img = t.images[s_idx].as_ref().ok_or(6u32)?;
            if src_img.depth == 32 {
                let s_ptr = src_img.pixels();
                let s_w = src_img.width;
                let s_h = src_img.height;
                let bottom_up = u32::from(!src_img.top_down);
                let mut band_buf = Vec::new();
                for r in rects {
                    let cols = (r.right - r.left) as usize;
                    let total_rows = (r.bottom - r.top) as usize;
                    if cols == 0 || total_rows == 0 {
                        continue;
                    }
                    let src_x0 = sxu + (r.left - x) as usize;
                    let src_y0 = syu + (r.top - y) as usize;
                    let max_rows = (1024 * 1024 / cols).max(1);
                    if cols == s_w && src_x0 == 0 {
                        // Directly submit contiguous rows (both top-down and bottom-up)
                        // with zero heap allocation and zero user-mode pixel copy!
                        let mut done = 0;
                        while done < total_rows {
                            let lines = max_rows.min(total_rows - done);
                            let start_row = if src_img.top_down {
                                src_y0 + done
                            } else {
                                s_h - (src_y0 + done + lines)
                            };
                            let ptr = unsafe { s_ptr.add(start_row * s_w) };
                            if upload_window_raw(
                                dest,
                                r.left,
                                r.top + done as i32,
                                cols,
                                lines,
                                bottom_up,
                                ptr,
                            ) == 0
                            {
                                return Err(87);
                            }
                            done += lines;
                        }
                    } else {
                        // Pack a single bounded band via row copies instead of allocating the full image.
                        let band_rows = max_rows.min(total_rows);
                        if band_buf.len() < cols * band_rows {
                            band_buf.clear();
                            band_buf
                                .try_reserve_exact(cols * band_rows)
                                .map_err(|_| 8u32)?;
                            band_buf.resize(cols * band_rows, 0u32);
                        }
                        let mut done = 0;
                        while done < total_rows {
                            let lines = band_rows.min(total_rows - done);
                            for row in 0..lines {
                                let s_off = src_img.row_words(src_y0 + done + row) + src_x0;
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        s_ptr.add(s_off),
                                        band_buf.as_mut_ptr().add(row * cols),
                                        cols,
                                    );
                                }
                            }
                            if upload_window(dest, r.left, r.top + done as i32, cols, lines, &band_buf)
                                == 0
                            {
                                return Err(87);
                            }
                            done += lines;
                        }
                    }
                }
                return Ok(1);
            }
        }

        // Fast zero-allocation path for unscaled 32-bit Dib -> local DC when non-overlapping.
        if let Source::Dib {
            data,
            stride,
            height: dib_h,
        } = source
            && local(dest)
            && (w, h) == (sw, sh)
        {
            let dst_img = t.surface(dest)?;
            if dst_img.depth == 32 {
                let d_ptr = dst_img.pixel_ptr();
                let s_start = data.addr();
                let s_end = s_start.saturating_add(stride.saturating_mul(sh).saturating_mul(4));
                let d_start = d_ptr.addr();
                let d_end =
                    d_start.saturating_add(dst_img.width.saturating_mul(dst_img.height).saturating_mul(4));
                if s_end <= d_start || d_end <= s_start {
                    for r in rects {
                        let y0 = r.top.max(0);
                        let y1 = r.bottom.min(dst_img.height as i32);
                        let x0 = r.left.max(0);
                        let x1 = r.right.min(dst_img.width as i32);
                        if x0 >= x1 || y0 >= y1 {
                            continue;
                        }
                        let cols = (x1 - x0) as usize;
                        let u0 = (x0 - x) as usize;
                        for dy in y0..y1 {
                            let v = (dy - y) as usize;
                            let s_row = if dib_h < 0 { v } else { sh - 1 - v };
                            let d_off = dst_img.row_words(dy as usize) + x0 as usize;
                            unsafe {
                                core::ptr::copy_nonoverlapping(
                                    data.add(s_row * stride + u0).cast::<u8>(),
                                    d_ptr.add(d_off).cast::<u8>(),
                                    cols * 4,
                                );
                            }
                        }
                    }
                    return Ok(1);
                }
            }
        }

        let input = src_idx.and_then(|idx| t.images[idx].as_ref());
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
            let top = j * sh / h;
            let bottom = if mode == 3 {
                top + 1
            } else {
                ((j + 1) * sh / h).max(top + 1)
            };
            for i in 0..w {
                let left = i * sw / w;
                let right = if mode == 3 {
                    left + 1
                } else {
                    ((i + 1) * sw / w).max(left + 1)
                };
                let mut color = if mode == 1 { u32::MAX } else { 0 };
                for v in top..bottom {
                    for u in left..right {
                        let sample = if let Some(b) = input {
                            b.read(sxu + u, syu + v)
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
