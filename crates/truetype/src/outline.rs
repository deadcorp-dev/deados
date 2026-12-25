//! Glyph outlines (glyf), scaled to 24.8 fixed-point pixels.
use super::{
    Error, Face, i16_at,
    raster::{self, Placement, Point, Sink},
    u16_at,
};

/// Composite glyphs may nest this deep; real fonts use one or two levels.
const DEPTH: u8 = 6;
/// F2Dot14 one.
const ONE: i64 = 1 << 14;

/// One glyph of a face at a pixel size, ready to measure and render.
#[derive(Clone, Copy, Debug)]
pub struct Glyph<'f, 'a> {
    face: &'f Face<'a>,
    index: u16,
    ppem: u32,
    subpixel: i32,
    shear: i16,
}

impl<'f, 'a> Glyph<'f, 'a> {
    /// Glyph `index` of `face` at `ppem` pixels per em, its pen position
    /// `subpixel` 256ths of a pixel right of a whole pixel.
    ///
    /// # Errors
    /// Refuses a glyph index outside the face, a size outside 1..=1024
    /// pixels per em, and a sub-pixel offset outside 0..256.
    pub fn new(face: &'f Face<'a>, index: u16, ppem: u32, subpixel: i32) -> Result<Self, Error> {
        if index >= face.glyphs {
            return Err(Error::Glyph);
        }
        if !(1..=1024).contains(&ppem) || !(0..256).contains(&subpixel) {
            return Err(Error::Capacity);
        }
        Ok(Self {
            face,
            index,
            ppem,
            subpixel,
            shear: 0,
        })
    }

    /// Apply a horizontal shear in F2Dot14 font coordinates. Positive
    /// values move points above the baseline to the right. Transform
    /// the outline before measuring, including all composite components.
    #[must_use]
    pub const fn with_horizontal_shear(mut self, shear: i16) -> Self {
        self.shear = shear;
        self
    }

    /// The pixel box that holds every pixel the glyph can touch, relative to
    /// its pen position on the baseline; `None` for a glyph without ink.
    ///
    /// # Errors
    /// Refuses a malformed glyph record.
    pub fn placement(&self) -> Result<Option<Placement>, Error> {
        let mut bounds = raster::Bounds::default();
        self.walk(self.mapping([self.subpixel, 0]), &mut bounds)?;
        Ok(bounds.placement())
    }

    /// Render the glyph into `placement` (from [`Glyph::placement`]) and hand
    /// each touched pixel to `emit` as (x, y, coverage), with x and y relative
    /// to the pen position on the baseline and coverage 1..=255. `scratch`
    /// holds at least one row of `placement.width + 2` cells; a taller glyph is
    /// rendered in bands of as many rows as fit.
    ///
    /// # Errors
    /// Refuses a malformed glyph record or a scratch too small for one row.
    pub fn render(
        &self,
        placement: &Placement,
        scratch: &mut [i32],
        mut emit: impl FnMut(i32, i32, u8),
    ) -> Result<(), Error> {
        let mapping = self.mapping([self.subpixel - placement.left * 256, -placement.top * 256]);
        raster::render(
            placement,
            scratch,
            |accumulator| self.walk(mapping, accumulator),
            |x, y, coverage| emit(placement.left + x, placement.top + y, coverage),
        )
    }

    fn mapping(&self, origin: [i32; 2]) -> Mapping {
        let denominator = i64::from(self.face.metrics.units_per_em) * 64;
        let shift = if denominator > 0 && (denominator & (denominator - 1)) == 0 {
            denominator.trailing_zeros() as u8
        } else {
            0
        };
        Mapping {
            origin,
            numerator: i64::from(self.ppem),
            denominator,
            shift,
        }
    }

    fn walk(&self, mapping: Mapping, sink: &mut impl Sink) -> Result<(), Error> {
        let transform = Affine {
            yx: i64::from(self.shear),
            ..Affine::IDENTITY
        };
        walk(self.face, self.index, transform, mapping, 0, sink)
    }
}

/// From font units scaled by 2^14 to 24.8 pixels, y downward from `origin`.
#[derive(Clone, Copy, Debug)]
struct Mapping {
    origin: [i32; 2],
    numerator: i64,
    denominator: i64,
    shift: u8,
}

impl Mapping {
    #[cold]
    #[inline(never)]
    fn scale_div(&self, scaled: i64) -> i64 {
        let half = self.denominator / 2;
        if scaled >= 0 {
            (scaled + half) / self.denominator
        } else {
            (scaled - half) / self.denominator
        }
    }

    #[inline(always)]
    fn scale(&self, value: i64) -> i32 {
        let scaled = value * self.numerator;
        let quotient = if self.shift != 0 {
            let s = u32::from(self.shift);
            let half = 1_i64 << (s - 1);
            if scaled >= 0 {
                (scaled + half) >> s
            } else {
                -(((-scaled) + half) >> s)
            }
        } else {
            self.scale_div(scaled)
        };
        i32::try_from(quotient).unwrap_or(if scaled >= 0 {
            i32::MAX / 2
        } else {
            i32::MIN / 2
        })
    }

    #[inline(always)]
    fn point(&self, x: i64, y: i64) -> Point {
        Point {
            x: self.origin[0] + self.scale(x),
            y: self.origin[1] - self.scale(y),
        }
    }
}

/// A component transform: F2Dot14 matrix and offsets in font units * 2^14.
#[derive(Clone, Copy, Debug)]
struct Affine {
    xx: i64,
    xy: i64,
    yx: i64,
    yy: i64,
    dx: i64,
    dy: i64,
}

impl Affine {
    const IDENTITY: Self = Self {
        xx: ONE,
        xy: 0,
        yx: 0,
        yy: ONE,
        dx: 0,
        dy: 0,
    };

    const fn is_identity(&self) -> bool {
        self.xx == ONE
            && self.xy == 0
            && self.yx == 0
            && self.yy == ONE
            && self.dx == 0
            && self.dy == 0
    }

    /// Font units to font units * 2^14.
    #[inline(always)]
    const fn apply(&self, x: i64, y: i64) -> (i64, i64) {
        (
            self.xx * x + self.yx * y + self.dx,
            self.xy * x + self.yy * y + self.dy,
        )
    }

    /// `self` applied after `inner`.
    const fn then(&self, inner: &Self) -> Self {
        Self {
            xx: (self.xx * inner.xx + self.yx * inner.xy) >> 14,
            yx: (self.xx * inner.yx + self.yx * inner.yy) >> 14,
            xy: (self.xy * inner.xx + self.yy * inner.xy) >> 14,
            yy: (self.xy * inner.yx + self.yy * inner.yy) >> 14,
            dx: ((self.xx * inner.dx + self.yx * inner.dy) >> 14) + self.dx,
            dy: ((self.xy * inner.dx + self.yy * inner.dy) >> 14) + self.dy,
        }
    }
}

fn walk(
    face: &Face<'_>,
    glyph: u16,
    affine: Affine,
    mapping: Mapping,
    depth: u8,
    sink: &mut impl Sink,
) -> Result<(), Error> {
    let data = face.glyph_data(glyph)?;
    if data.is_empty() {
        return Ok(());
    }
    match i16_at(data, 0)? {
        contours @ 0.. => simple(data, contours.unsigned_abs().into(), affine, mapping, sink),
        _ if depth >= DEPTH => Err(Error::Composite),
        _ => composite(face, data, affine, mapping, depth, sink),
    }
}

fn simple(
    data: &[u8],
    contours: usize,
    affine: Affine,
    mapping: Mapping,
    sink: &mut impl Sink,
) -> Result<(), Error> {
    if contours == 0 {
        return Ok(());
    }
    let byte = |at: usize| data.get(at).copied().ok_or(Error::Truncated);
    let end_of = |contour: usize| u16_at(data, 10 + contour * 2).map(usize::from);
    let points = end_of(contours - 1)? + 1;
    let instructions = usize::from(u16_at(data, 10 + contours * 2)?);
    let flags_start = 12 + contours * 2 + instructions;

    // Find where the x and y coordinate arrays start.
    let (mut at, mut counted, mut x_bytes) = (flags_start, 0, 0);
    while counted < points {
        let flag = byte(at)?;
        at += 1;
        let repeat = if flag & 8 != 0 {
            at += 1;
            usize::from(byte(at - 1)?)
        } else {
            0
        };
        counted += repeat + 1;
        x_bytes += (repeat + 1)
            * if flag & 2 != 0 {
                1
            } else if flag & 16 != 0 {
                0
            } else {
                2
            };
    }
    if counted != points {
        return Err(Error::Glyph);
    }
    let (mut flag_at, mut x_at, mut y_at) = (flags_start, at, at + x_bytes);

    let identity = affine.is_identity();
    let (mut flag, mut repeat) = (0_u8, 0_u8);
    let (mut x, mut y) = (0_i64, 0_i64);
    let (mut contour, mut contour_end) = (0, end_of(0)?);
    let mut builder = Contour::default();
    for point in 0..points {
        if repeat > 0 {
            repeat -= 1;
        } else {
            flag = byte(flag_at)?;
            flag_at += 1;
            if flag & 8 != 0 {
                repeat = byte(flag_at)?;
                flag_at += 1;
            }
        }
        x += delta(data, &mut x_at, flag & 2 != 0, flag & 16 != 0)?;
        y += delta(data, &mut y_at, flag & 4 != 0, flag & 32 != 0)?;
        let (scaled_x, scaled_y) = if identity {
            (x << 14, y << 14)
        } else {
            affine.apply(x, y)
        };
        builder.push(mapping.point(scaled_x, scaled_y), flag & 1 != 0, sink);
        if point == contour_end {
            builder.close(sink);
            contour += 1;
            if contour < contours {
                let next = end_of(contour)?;
                if next <= contour_end {
                    return Err(Error::Glyph);
                }
                contour_end = next;
            }
        }
    }
    Ok(())
}

/// One coordinate delta: a byte whose sign `same` gives, or a word, or 0.
#[inline(always)]
fn delta(data: &[u8], at: &mut usize, short: bool, same: bool) -> Result<i64, Error> {
    if short {
        let value = i64::from(*data.get(*at).ok_or(Error::Truncated)?);
        *at += 1;
        Ok(if same { value } else { -value })
    } else if same {
        Ok(0)
    } else {
        let value = i16_at(data, *at)?;
        *at += 2;
        Ok(i64::from(value))
    }
}

fn composite(
    face: &Face<'_>,
    data: &[u8],
    affine: Affine,
    mapping: Mapping,
    depth: u8,
    sink: &mut impl Sink,
) -> Result<(), Error> {
    const WORDS: u16 = 0x1;
    const XY_VALUES: u16 = 0x2;
    const SCALE: u16 = 0x8;
    const MORE: u16 = 0x20;
    const XY_SCALE: u16 = 0x40;
    const TWO_BY_TWO: u16 = 0x80;
    const SCALED_OFFSET: u16 = 0x800;
    let mut at = 10;
    let word = |at: usize| i16_at(data, at).map(i64::from);
    loop {
        let flags = u16_at(data, at)?;
        let glyph = u16_at(data, at + 2)?;
        at += 4;
        let (dx, dy) = if flags & WORDS != 0 {
            at += 4;
            (word(at - 4)?, word(at - 2)?)
        } else {
            let pair = data.get(at..at + 2).ok_or(Error::Truncated)?;
            at += 2;
            (
                i64::from(pair[0].cast_signed()),
                i64::from(pair[1].cast_signed()),
            )
        };
        // Matching points of the parent and component is not supported.
        if flags & XY_VALUES == 0 {
            return Err(Error::Composite);
        }
        let mut component = Affine {
            dx: 0,
            dy: 0,
            ..Affine::IDENTITY
        };
        if flags & SCALE != 0 {
            component.xx = word(at)?;
            component.yy = component.xx;
            at += 2;
        } else if flags & XY_SCALE != 0 {
            (component.xx, component.yy) = (word(at)?, word(at + 2)?);
            at += 4;
        } else if flags & TWO_BY_TWO != 0 {
            (component.xx, component.xy, component.yx, component.yy) =
                (word(at)?, word(at + 2)?, word(at + 4)?, word(at + 6)?);
            at += 8;
        }
        (component.dx, component.dy) = if flags & SCALED_OFFSET != 0 {
            (
                component.xx * dx + component.yx * dy,
                component.xy * dx + component.yy * dy,
            )
        } else {
            (dx * ONE, dy * ONE)
        };
        walk(
            face,
            glyph,
            affine.then(&component),
            mapping,
            depth + 1,
            sink,
        )?;
        if flags & MORE == 0 {
            return Ok(());
        }
    }
}

/// Turns TrueType on- and off-curve points into lines and quadratic curves,
/// one contour at a time, without storing the contour.
#[derive(Debug, Default)]
struct Contour {
    start: Option<Point>,
    first_off: Option<Point>,
    pending: Option<Point>,
}

impl Contour {
    fn push(&mut self, point: Point, on: bool, sink: &mut impl Sink) {
        let Some(_) = self.start else {
            match (self.first_off, on) {
                (None, false) => self.first_off = Some(point),
                (None | Some(_), true) => {
                    self.start = Some(point);
                    sink.move_to(point);
                }
                (Some(first), false) => {
                    let middle = first.midpoint(point);
                    self.start = Some(middle);
                    sink.move_to(middle);
                    self.pending = Some(point);
                }
            }
            return;
        };
        if on {
            match self.pending.take() {
                Some(control) => sink.quad_to(control, point),
                None => sink.line_to(point),
            }
        } else {
            if let Some(control) = self.pending {
                sink.quad_to(control, control.midpoint(point));
            }
            self.pending = Some(point);
        }
    }

    fn close(&mut self, sink: &mut impl Sink) {
        if let Some(start) = self.start {
            match (self.first_off, self.pending) {
                (Some(first), Some(control)) => {
                    sink.quad_to(control, control.midpoint(first));
                    sink.quad_to(first, start);
                }
                (Some(control), None) | (None, Some(control)) => sink.quad_to(control, start),
                (None, None) => sink.line_to(start),
            }
            sink.close();
        }
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_shear_moves_the_top_of_a_stem_about_its_baseline() {
        let face = Face::parse(include_bytes!("../../../fonts/selawik/selawk.ttf")).unwrap();
        let stem = Glyph::new(&face, face.glyph_index('I' as u32), 48, 0).unwrap();
        let upright = stem.placement().unwrap().unwrap();
        for direction in [-1, 1] {
            let slanted = stem.with_horizontal_shear(direction * 4096);
            let area = slanted.placement().unwrap().unwrap();
            assert_eq!((area.top, area.height), (upright.top, upright.height));
            assert!(area.width > upright.width);
            let mut rows = [(0i64, 0i64); 2];
            slanted
                .render(&area, &mut [0; 512], |x, y, alpha| {
                    let row = &mut rows[usize::from(y < area.top / 2)];
                    row.0 += i64::from(x) * i64::from(alpha);
                    row.1 += i64::from(alpha);
                })
                .unwrap();
            let [(low, a), (high, b)] = rows;
            assert!(a > 0 && b > 0);
            assert!((high * a - low * b) * i64::from(direction) > 0);
        }
    }
}
