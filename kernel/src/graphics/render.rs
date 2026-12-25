//! BasicRender CPU commands. Rectangles are half-open. Clipping a stretched
//! destination never changes its sampling origin or scale.
#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;

use super::surface::{Error, Format, Layout, Rect, Surface};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RasterOp {
    Copy,
    And,
    Or,
    Xor,
    SourceOver { opacity: u8 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Blit {
    pub source: Rect,
    pub target: Rect,
    pub op: RasterOp,
}

impl Blit {
    /// Require the declared source rectangle to fit the allocation. Signed
    /// target coordinates can extend past either edge of the destination.
    pub fn validate(self, src: Layout, dst: Layout) -> Result<Option<Rect>, Error> {
        if self.source.clipped(src.dimensions()) != Some(self.source)
            || self.target.right <= self.target.left
            || self.target.bottom <= self.target.top
        {
            return Err(Error::Geometry);
        }
        Ok(self.target.clipped(dst.dimensions()))
    }

    pub(super) fn scaled(self) -> bool {
        self.source.right.abs_diff(self.source.left) != self.target.right.abs_diff(self.target.left)
            || self.source.bottom.abs_diff(self.source.top)
                != self.target.bottom.abs_diff(self.target.top)
    }
}

/// Byte ranges for a clipped, 1:1, same-format copy. Only created from
/// validated source and destination rectangles. Shared with the Gen6 encoder.
pub(super) struct DirectCopy {
    pub from: usize,
    pub to: usize,
    pub bytes: usize,
    pub rows: usize,
}
impl DirectCopy {
    pub fn plan(command: Blit, src: Layout, dst: Layout, clipped: Rect) -> Option<Self> {
        if command.op != RasterOp::Copy || command.scaled() || src.format() != dst.format() {
            return None;
        }
        let x = command.source.left as usize + clipped.left.abs_diff(command.target.left) as usize;
        let y = command.source.top as usize + clipped.top.abs_diff(command.target.top) as usize;
        Some(Self {
            from: src.at(x, y),
            to: dst.at(clipped.left as usize, clipped.top as usize),
            bytes: (clipped.right - clipped.left) as usize * 4,
            rows: (clipped.bottom - clipped.top) as usize,
        })
    }
}

fn opaque(format: Format, pixel: u32) -> u32 {
    if format == Format::Bgrx {
        pixel | 0xff00_0000
    } else {
        pixel
    }
}

#[inline]
fn scale_u8(v: u32, a: u32) -> u32 {
    let t = v * a + 128;
    (t + (t >> 8)) >> 8
}

#[inline]
fn scale_pair(pair: u32, a: u32) -> u32 {
    let t = pair * a + 0x0080_0080;
    ((t + ((t >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff
}

#[inline]
fn sat_add_pair(a: u32, b: u32) -> u32 {
    let sum = a + b;
    let carry = ((sum & 0x0100_0100) >> 8) * 255;
    (sum | carry) & 0x00ff_00ff
}

#[inline]
fn source_over(src: u32, dst: u32, opacity: u32) -> u32 {
    // Round each 8-bit product to nearest. Saturation prevents
    // malformed premultiplied input spilling into adjacent channels.
    let alpha = scale_u8(src >> 24, opacity);
    let inv = 255 - alpha;
    let s_rb = scale_pair(src & 0x00ff_00ff, opacity);
    let s_ga = scale_pair((src >> 8) & 0x00ff_00ff, opacity);
    let d_rb = scale_pair(dst & 0x00ff_00ff, inv);
    let d_ga = scale_pair((dst >> 8) & 0x00ff_00ff, inv);
    sat_add_pair(s_rb, d_rb) | (sat_add_pair(s_ga, d_ga) << 8)
}

#[inline]
fn combine(op: RasterOp, src: u32, dst: u32) -> u32 {
    match op {
        RasterOp::Copy => src,
        RasterOp::And => src & dst,
        RasterOp::Or => src | dst,
        RasterOp::Xor => src ^ dst,
        RasterOp::SourceOver { opacity } => source_over(src, dst, u32::from(opacity)),
    }
}

fn sample(position: i32, start: i32, end: i32, low: i32, high: i32) -> usize {
    // All possible signed destination coordinates fit the unsigned
    // difference. Multiplication is widened before applying the ratio.
    low as usize
        + (u64::from(position.abs_diff(start)) * u64::from(high.abs_diff(low))
            / u64::from(end.abs_diff(start))) as usize
}

#[inline]
fn fill_row(row: &mut [u8], pixel: [u8; 4]) {
    let (pixels, _) = row.as_chunks_mut::<4>();
    pixels.fill(pixel);
}

impl Surface<'_> {
    pub fn fill(&mut self, rect: Rect, color: u32) -> usize {
        let Some(r) = rect.clipped(self.layout.dimensions()) else {
            return 0;
        };
        let pixel = self.layout.encode(color);
        let width = (r.right - r.left) as usize * 4;
        if width == self.layout.pitch() {
            let start = self.layout.at(r.left as usize, r.top as usize);
            let total = width * (r.bottom - r.top) as usize;
            fill_row(&mut self.bytes[start..start + total], pixel);
        } else {
            for y in r.top..r.bottom {
                let at = self.layout.at(r.left as usize, y as usize);
                fill_row(&mut self.bytes[at..at + width], pixel);
            }
        }
        r.area()
    }

    pub fn blit(&mut self, src: &[u8], layout: Layout, command: Blit) -> Result<usize, Error> {
        if src.len() < layout.bytes() {
            return Err(Error::Storage);
        }
        let Some(r) = command.validate(layout, self.layout)? else {
            return Ok(0);
        };
        let (s, d) = (command.source, command.target);
        let effective_op = match command.op {
            RasterOp::SourceOver { opacity: 255 } if layout.format() == Format::Bgrx => {
                RasterOp::Copy
            }
            other => other,
        };
        let effective = Blit {
            op: effective_op,
            ..command
        };
        if let Some(copy) = DirectCopy::plan(effective, layout, self.layout, r) {
            if copy.bytes == layout.pitch() && copy.bytes == self.layout.pitch() {
                let bytes = copy.rows * copy.bytes;
                self.bytes[copy.to..copy.to + bytes]
                    .copy_from_slice(&src[copy.from..copy.from + bytes]);
            } else {
                for row in 0..copy.rows {
                    let from = copy.from + row * layout.pitch();
                    let to = copy.to + row * self.layout.pitch();
                    self.bytes[to..to + copy.bytes].copy_from_slice(&src[from..from + copy.bytes]);
                }
            }
            return Ok(r.area());
        }
        let src_or = if layout.format() == Format::Bgrx {
            0xff00_0000
        } else {
            0
        };
        let dst_or = if self.layout.format() == Format::Bgrx {
            0xff00_0000
        } else {
            0
        };
        let dst_mask = if self.layout.format() == Format::Bgrx {
            0x00ff_ffff
        } else {
            u32::MAX
        };
        let cols = (r.right - r.left) as usize;
        if !command.scaled() {
            let sx0 = s.left as usize + r.left.abs_diff(d.left) as usize;
            let sy0 = s.top as usize + r.top.abs_diff(d.top) as usize;
            let row_bytes = cols * 4;
            if matches!(effective_op, RasterOp::SourceOver { opacity: 0 })
                && self.layout.format() == Format::Bgra
            {
                return Ok(r.area());
            }
            for row in 0..(r.bottom - r.top) as usize {
                let s_off = layout.at(sx0, sy0 + row);
                let d_off = self.layout.at(r.left as usize, r.top as usize + row);
                let s_row = &src[s_off..s_off + row_bytes];
                let d_row = &mut self.bytes[d_off..d_off + row_bytes];
                let (d_px, _) = d_row.as_chunks_mut::<4>();
                let (s_px, _) = s_row.as_chunks::<4>();
                match effective_op {
                    RasterOp::Copy => {
                        for (dst, &sp) in d_px.iter_mut().zip(s_px) {
                            let v = (u32::from_le_bytes(sp) | src_or) & dst_mask;
                            *dst = v.to_le_bytes();
                        }
                    }
                    RasterOp::SourceOver { opacity: 255 } => {
                        // Opacity 255 leaves premultiplied source components unchanged;
                        // skip the three redundant `* 255 / 255` scales branchlessly.
                        for (dst, &sp) in d_px.iter_mut().zip(s_px) {
                            let sv = u32::from_le_bytes(sp);
                            let dv = u32::from_le_bytes(*dst) | dst_or;
                            let inv = 255 - (sv >> 24);
                            let d_rb = scale_pair(dv & 0x00ff_00ff, inv);
                            let d_ga = scale_pair((dv >> 8) & 0x00ff_00ff, inv);
                            let v = (sat_add_pair(sv & 0x00ff_00ff, d_rb)
                                | (sat_add_pair((sv >> 8) & 0x00ff_00ff, d_ga) << 8))
                                & dst_mask;
                            *dst = v.to_le_bytes();
                        }
                    }
                    RasterOp::SourceOver { opacity } => {
                        let op = u32::from(opacity);
                        for (dst, &sp) in d_px.iter_mut().zip(s_px) {
                            let sv = u32::from_le_bytes(sp) | src_or;
                            let dv = u32::from_le_bytes(*dst) | dst_or;
                            let v = source_over(sv, dv, op) & dst_mask;
                            *dst = v.to_le_bytes();
                        }
                    }
                    other => {
                        for (dst, &sp) in d_px.iter_mut().zip(s_px) {
                            let sv = u32::from_le_bytes(sp) | src_or;
                            let dv = u32::from_le_bytes(*dst) | dst_or;
                            let v = combine(other, sv, dv) & dst_mask;
                            *dst = v.to_le_bytes();
                        }
                    }
                }
            }
            return Ok(r.area());
        }
        // Scaled path: replace per-pixel 64-bit divisions with exact integer DDA stepping.
        let dx_den = u64::from(d.right.abs_diff(d.left));
        let sx_span = u64::from(s.right.abs_diff(s.left));
        let sx_num0 = u64::from(r.left.abs_diff(d.left)) * sx_span;
        let sx_init_q = s.left as usize + (sx_num0 / dx_den) as usize;
        let sx_init_rem = sx_num0 % dx_den;
        let sx_step_q = (sx_span / dx_den) as usize;
        let sx_step_rem = sx_span % dx_den;

        let dy_den = u64::from(d.bottom.abs_diff(d.top));
        let sy_span = u64::from(s.bottom.abs_diff(s.top));
        let sy_num0 = u64::from(r.top.abs_diff(d.top)) * sy_span;
        let mut sy = s.top as usize + (sy_num0 / dy_den) as usize;
        let mut sy_rem = sy_num0 % dy_den;
        let sy_step_q = (sy_span / dy_den) as usize;
        let sy_step_rem = sy_span % dy_den;

        let row_bytes = cols * 4;
        for y in r.top..r.bottom {
            let s_row_base = sy * layout.pitch();
            let d_off = self.layout.at(r.left as usize, y as usize);
            let d_row = &mut self.bytes[d_off..d_off + row_bytes];
            let mut sx = sx_init_q;
            let mut sx_rem = sx_init_rem;
            if command.op == RasterOp::Copy && src_or == 0 && dst_mask == u32::MAX {
                for dst in d_row.chunks_exact_mut(4) {
                    let from = s_row_base + sx * 4;
                    dst.copy_from_slice(&src[from..from + 4]);
                    sx += sx_step_q;
                    sx_rem += sx_step_rem;
                    if sx_rem >= dx_den {
                        sx_rem -= dx_den;
                        sx += 1;
                    }
                }
            } else if command.op == RasterOp::Copy {
                for dst in d_row.chunks_exact_mut(4) {
                    let from = s_row_base + sx * 4;
                    let v = (u32::from_le_bytes(src[from..from + 4].try_into().unwrap()) | src_or)
                        & dst_mask;
                    dst.copy_from_slice(&v.to_le_bytes());
                    sx += sx_step_q;
                    sx_rem += sx_step_rem;
                    if sx_rem >= dx_den {
                        sx_rem -= dx_den;
                        sx += 1;
                    }
                }
            } else {
                for dst in d_row.chunks_exact_mut(4) {
                    let from = s_row_base + sx * 4;
                    let sv = u32::from_le_bytes(src[from..from + 4].try_into().unwrap()) | src_or;
                    let dv = u32::from_le_bytes(dst.try_into().unwrap()) | dst_or;
                    let v = combine(command.op, sv, dv) & dst_mask;
                    dst.copy_from_slice(&v.to_le_bytes());
                    sx += sx_step_q;
                    sx_rem += sx_step_rem;
                    if sx_rem >= dx_den {
                        sx_rem -= dx_den;
                        sx += 1;
                    }
                }
            }
            sy += sy_step_q;
            sy_rem += sy_step_rem;
            if sy_rem >= dy_den {
                sy_rem -= dy_den;
                sy += 1;
            }
        }
        Ok(r.area())
    }

    fn merge_pixel(&mut self, x: i32, y: i32, source: u32, op: RasterOp) {
        let at = self.layout.at(x as usize, y as usize);
        let dst = &mut self.bytes[at..at + 4];
        let value = if op == RasterOp::Copy {
            source
        } else {
            let old = u32::from_le_bytes(dst[..].try_into().unwrap());
            combine(op, source, opaque(self.layout.format(), old))
        };
        dst.copy_from_slice(&self.layout.encode(value));
    }

    /// Same-allocation copies use memmove order. A scaled in-place operation
    /// requires snapshot storage. Reject insufficient scratch before writing.
    pub fn blit_within(&mut self, command: Blit, scratch: &mut [u8]) -> Result<usize, Error> {
        let Some(r) = command.validate(self.layout, self.layout)? else {
            return Ok(0);
        };
        let (s, d) = (command.source, command.target);
        if command.scaled() {
            let count = s.area() * 4;
            let snapshot = scratch.get_mut(..count).ok_or(Error::Storage)?;
            let (w, h) = (s.right - s.left, s.bottom - s.top);
            let pitch = w as usize * 4;
            for (y, row) in snapshot.chunks_exact_mut(pitch).enumerate() {
                let at = self.layout.at(s.left as usize, s.top as usize + y);
                row.copy_from_slice(&self.bytes[at..at + pitch]);
            }
            let packed = Layout::new(w as u32, h as u32, pitch, self.layout.format())?;
            return self.blit(
                snapshot,
                packed,
                Blit {
                    source: Rect {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    },
                    ..command
                },
            );
        }
        let width = (r.right - r.left) as usize;
        let sx = sample(r.left, d.left, d.right, s.left, s.right);
        for i in 0..r.bottom - r.top {
            let y = if d.top > s.top {
                r.bottom - 1 - i
            } else {
                r.top + i
            };
            let sy = sample(y, d.top, d.bottom, s.top, s.bottom);
            let from = self.layout.at(sx, sy);
            let to = self.layout.at(r.left as usize, y as usize);
            if command.op == RasterOp::Copy {
                self.bytes.copy_within(from..from + width * 4, to);
            } else {
                for j in 0..width {
                    let k = if to > from { width - 1 - j } else { j };
                    let at = from + k * 4;
                    let pixel = u32::from_le_bytes(self.bytes[at..at + 4].try_into().unwrap());
                    self.merge_pixel(
                        r.left + k as i32,
                        y,
                        opaque(self.layout.format(), pixel),
                        command.op,
                    );
                }
            }
        }
        Ok(r.area())
    }
}
