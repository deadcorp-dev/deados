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

fn combine(op: RasterOp, src: u32, dst: u32) -> u32 {
    match op {
        RasterOp::Copy => src,
        RasterOp::And => src & dst,
        RasterOp::Or => src | dst,
        RasterOp::Xor => src ^ dst,
        RasterOp::SourceOver { opacity } => {
            // Round each 8-bit product to nearest. Saturation prevents
            // malformed premultiplied input spilling into adjacent channels.
            let scale = |v: u32, a: u32| (v * a + 127) / 255;
            let alpha = scale(src >> 24, u32::from(opacity));
            let mut out = 0;
            for shift in [0, 8, 16, 24] {
                let s = scale((src >> shift) & 255, u32::from(opacity));
                let d = scale((dst >> shift) & 255, 255 - alpha);
                out |= (s + d).min(255) << shift;
            }
            out
        }
    }
}

fn sample(position: i32, start: i32, end: i32, low: i32, high: i32) -> usize {
    // All possible signed destination coordinates fit the unsigned
    // difference. Multiplication is widened before applying the ratio.
    low as usize
        + (u64::from(position.abs_diff(start)) * u64::from(high.abs_diff(low))
            / u64::from(end.abs_diff(start))) as usize
}

impl Surface<'_> {
    pub fn fill(&mut self, rect: Rect, color: u32) -> usize {
        let Some(r) = rect.clipped(self.layout.dimensions()) else {
            return 0;
        };
        let pixel = self.layout.encode(color);
        let width = (r.right - r.left) as usize * 4;
        for y in r.top..r.bottom {
            let at = self.layout.at(r.left as usize, y as usize);
            for dst in self.bytes[at..at + width].chunks_exact_mut(4) {
                dst.copy_from_slice(&pixel);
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
        if let Some(copy) = DirectCopy::plan(command, layout, self.layout, r) {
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
        for y in r.top..r.bottom {
            let sy = sample(y, d.top, d.bottom, s.top, s.bottom);
            for x in r.left..r.right {
                let sx = sample(x, d.left, d.right, s.left, s.right);
                let from = layout.at(sx, sy);
                let source = u32::from_le_bytes(src[from..from + 4].try_into().unwrap());
                self.merge_pixel(x, y, opaque(layout.format(), source), command.op);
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
