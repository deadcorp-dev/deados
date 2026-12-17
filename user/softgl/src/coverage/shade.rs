//! Lower opaque RGB or texture coordinates to exact Q16 planes.
//! A shaded draw owns all its tiles until the last readback succeeds.
use super::{CoverageSource, Paint, outside};
use alloc::vec::Vec;

mod pixel;
pub use pixel::{PixelColors, PixelExpr, PixelOp};

#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Linear,
    Srgb,
    Depth(crate::texture::DepthView),
}

pub struct Shaded {
    origin: [usize; 2],
    cols: usize,
    pixels: Vec<u32>,
    encoding: Encoding,
    next: Option<(Vec<u32>, f32)>,
    rows: Vec<u64>,
}

/// Per-triangle point samples for the first two independent shader reads.
/// Keep the instruction identity even when both use the same texture.
/// Other reads and uncovered helper lanes still use the ordinary sampler.
pub struct SampleTiles {
    first: (usize, Shaded),
    second: Option<(usize, Shaded)>,
}

impl SampleTiles {
    /// Wrap a single completed lookup. Color-only draws have no explicit
    /// coverage mask and cannot be inputs to a sampled expression.
    pub fn single(pc: usize, tile: Shaded) -> Option<Self> {
        if tile.rows.is_empty() {
            return None;
        }
        Some(Self {
            first: (pc, tile),
            second: None,
        })
    }

    pub fn contains(&self, x: usize, y: usize) -> bool {
        self.first.1.index(x, y).is_some()
    }

    pub fn color(&self, pc: usize, x: usize, y: usize) -> Option<[f32; 4]> {
        self.lookup(pc)?.color(x, y)
    }
}

impl CoverageSource {
    /// Stage a bounded set before committing depth, color or query state.
    /// Two readbacks may use different windows, mips and encodings but
    /// must cover exactly the same samples.
    pub fn sample_inputs<T>(
        &mut self,
        mut inputs: impl Iterator<Item = (usize, T)>,
        mut draw: impl FnMut(&mut Self, T) -> Option<Shaded>,
    ) -> Option<SampleTiles> {
        if self.sample.is_none() && self.project.is_none() && self.mip[0].is_none() {
            if let Some(report) = self.report_multi
                && inputs.nth(1).is_some()
            {
                report(false);
            }
            return None;
        }
        let (pc, input) = inputs.next()?;
        let second = inputs.next();
        let multi = second.is_some();
        let result = (|| {
            let mut tiles = SampleTiles::single(pc, draw(self, input)?)?;
            if let Some((other, input)) = second {
                let tile = draw(self, input)?;
                if other == pc || !tiles.first.1.same_coverage(&tile) {
                    return None;
                }
                tiles.second = Some((other, tile));
            }
            Some(tiles)
        })();
        // An inexact plane is a normal rejection, independent of whether
        // a working sampler is available for other triangles.
        if multi
            && (result.is_some() || self.sample.is_none())
            && let Some(report) = self.report_multi
        {
            report(result.is_some());
        }
        result
    }
}

impl Shaded {
    fn same_coverage(&self, other: &Self) -> bool {
        self.origin == other.origin
            && self.cols == other.cols
            && self.pixels.len() == other.pixels.len()
            && self.rows == other.rows
    }

    /// Point samples retain the encoded bytes on the device. Decode each
    /// readback before combining mip levels or applying the output merger.
    pub fn srgb(mut self) -> Self {
        self.encoding = Encoding::Srgb;
        self
    }

    /// The point sampler returns all four bytes and a separate coverage
    /// mask. Decode the exact binary32 depth before any mip interpolation.
    pub(crate) fn depth(mut self, view: crate::texture::DepthView) -> Self {
        self.encoding = Encoding::Depth(view);
        self
    }

    /// Textures use a separate coverage bitmap. Affine gradients
    /// retain the original zero tag for covered, opaque samples.
    fn index(&self, x: usize, y: usize) -> Option<usize> {
        let x = x.checked_sub(self.origin[0])?;
        let y = y.checked_sub(self.origin[1])?;
        if x / 64 >= self.cols || y / 64 >= self.pixels.len() / 4096 / self.cols {
            return None;
        }
        let i = (y / 64 * self.cols + x / 64) * 4096 + (y % 64) * 64 + x % 64;
        let covered = if self.rows.is_empty() {
            self.pixels[i] >> 24 == 0
        } else {
            self.rows[i / 64] & (1 << (i % 64)) != 0
        };
        covered.then_some(i)
    }

    pub fn color(&self, x: usize, y: usize) -> Option<[f32; 4]> {
        let i = self.index(x, y)?;
        Some(self.unpack(i))
    }

    fn unpack(&self, i: usize) -> [f32; 4] {
        let unpack = |word: u32| {
            let [tag, r, g, b] = word.to_be_bytes();
            let alpha = if self.rows.is_empty() { 255 } else { tag };
            match self.encoding {
                Encoding::Depth(view) => view.expand(f32::from_bits(word)),
                Encoding::Srgb => crate::srgb::rgba([r, g, b, alpha]),
                Encoding::Linear => [r, g, b, alpha].map(|v| f32::from(v) / 255.),
            }
        };
        let first = unpack(self.pixels[i]);
        let Some((next, fraction)) = &self.next else {
            return first;
        };
        let second = unpack(next[i]);
        core::array::from_fn(|i| first[i] + (second[i] - first[i]) * fraction)
    }

    /// Interpolate two point samples before quantization. No pixel from
    /// either draw may escape if the device disagreed on coverage.
    pub fn between(mut self, next: Self, fraction: f32) -> Option<Self> {
        if self.rows.is_empty()
            || self.next.is_some()
            || next.next.is_some()
            || self.encoding != next.encoding
            || !self.same_coverage(&next)
            || !(0.0..1.0).contains(&fraction)
        {
            return None;
        }
        self.next = Some((next.pixels, fraction));
        Some(self)
    }
}

fn planes(points: [[i32; 2]; 3], colors: [[f32; 4]; 3]) -> Option<[[i32; 3]; 3]> {
    if colors.iter().any(|c| c[3] != 1.) || colors[0] == colors[1] && colors[1] == colors[2] {
        return None;
    }
    let mut result = [[0; 3]; 3];
    for (i, dst) in result.iter_mut().enumerate() {
        let values = colors.map(|color| color[i]);
        if values.iter().any(|v| !(0.0..=1.0).contains(v)) {
            return None;
        }
        *dst = plane(points, values)?;
    }
    Some(result)
}

// Positions have eight fractional bits. The two slopes describe whole
// pixel steps. Require exact Q16 values, including at the first center.
fn plane(points: [[i32; 2]; 3], values: [f32; 3]) -> Option<[i32; 3]> {
    let [a, dx, dy] = slopes(points, values)?;
    if dx.abs() > 65536 || dy.abs() > 65536 {
        return None;
    }
    let [x, y] = points[0].map(i64::from);
    let intercept = a * 256 + dx * (128 - x) + dy * (128 - y);
    if intercept % 256 != 0 {
        return None;
    }
    Some([dx as i32, dy as i32, i32::try_from(intercept / 256).ok()?])
}

// The base level can have steeper slopes than the uploaded mip.
fn slopes(points: [[i32; 2]; 3], values: [f32; 3]) -> Option<[i64; 3]> {
    let [[x, y], [u, v], [p, q]] = points.map(|xy| xy.map(i64::from));
    let area = (u - x) * (q - y) - (v - y) * (p - x);
    let mut channel = [0; 3];
    for (c, value) in values.into_iter().zip(&mut channel) {
        let f = c * 65536.;
        if !(-1073741824.0..=1073741824.0).contains(&f) || f != f as i32 as f32 {
            return None;
        }
        *value = f as i64;
    }
    let [a, b, c] = channel;
    // Coordinate differences are at most 2^20, value differences 2^31.
    let slope = |n: i64| {
        let numerator = n * 256;
        let value = numerator / area;
        (numerator % area == 0).then_some(value)
    };
    let dx = slope((b - a) * (q - y) - (c - a) * (v - y))?;
    let dy = slope((u - x) * (c - a) - (p - x) * (b - a))?;
    Some([a, dx, dy])
}

// Translate an addressed window in homogeneous coordinates. For q>0,
// each ratio has its extrema at the corners. The device always shades a
// full tile, including the pixels discarded when a piece is smaller.
fn project_window(
    local_points: [[i32; 2]; 3],
    coords: [[i32; 3]; 2],
    denominator: [i32; 3],
    x: usize,
    y: usize,
    step: usize,
    linear: bool,
    truncate: bool,
) -> Option<([[i32; 3]; 3], [i32; 2])> {
    let local = |[a, b, c]: [i32; 3]| {
        let [a, b, c] = [a, b, c].map(i64::from);
        [a, b, c + x as i64 * a + y as i64 * b]
    };
    // Only covered samples reach readback. Some lie beyond the piece
    // consumed by the application, so check the full rasterized tile.
    let covered = |x: i64, y: i64| {
        let (x, y) = (x * 256 + 128, y * 256 + 128);
        (0..3).all(|i| {
            let [a, b] = local_points[i].map(i64::from);
            let [c, d] = local_points[(i + 1) % 3].map(i64::from);
            let edge = (c - a) * (y - b) - (d - b) * (x - a);
            edge > 0 || edge == 0 && (d < b || d == b && c > a)
        })
    };
    let q = local(denominator);
    let at = |[a, b, c]: [i64; 3], i: i64, j: i64| a * i + b * j + c;
    let [a, b, c] = q;
    if c + 63 * (a.min(0) + b.min(0)) < 256 || c + 63 * (a.max(0) + b.max(0)) > 1 << 22 {
        return None;
    }
    let mut planes = [[0; 3]; 3];
    planes[2] = q.map(|v| v as i32);
    let mut start = [0; 2];
    for (axis, n) in coords.map(local).into_iter().enumerate() {
        let last = step as i64 - 1;
        let corners = [[0, 0], [last, 0], [0, last], [last, last]].map(|[i, j]| {
            let (u, w) = (at(n, i, j), at(q, i, j));
            // The lower bilinear tap is floor(u/w - 0.5). Leave
            // space for the upper tap on both axes at every seam.
            if linear {
                (2 * u - w).div_euclid(2 * w)
            } else {
                u.div_euclid(w)
            }
        });
        let first = *corners.iter().min()?;
        if !(-16384..=16384).contains(&first)
            || *corners.iter().max()? > first + if linear { 14 } else { 15 }
        {
            return None;
        }
        start[axis] = first as i32;
        for k in 0..3 {
            let v = n[k] - first * q[k];
            if v.abs() > if k == 2 { 1 << 22 } else { 65536 } {
                return None;
            }
            planes[axis][k] = v as i32;
        }
        // A rounded reciprocal and multiply can move a coordinate over
        // a sampler boundary. Include unused lanes checked on readback.
        // For linear filtering the boundary is at an integral or half
        // Q8 step. Reject values within 1/262144 texel of that boundary.
        let relative = planes[axis].map(i64::from);
        for j in 0..64 {
            for i in 0..64 {
                let numerator = at(relative, i, j);
                let divisor = at(q, i, j);
                if linear {
                    if 2 * numerator > divisor && 2 * numerator <= 31 * divisor {
                        let shift = if truncate { 0 } else { divisor };
                        let r = (512 * numerator + shift).rem_euclid(2 * divisor);
                        if r.min(2 * divisor - r) * 512 <= divisor && covered(i, j) {
                            return None;
                        }
                    }
                } else if numerator > 0 && numerator <= 15 * divisor {
                    let r = numerator % divisor;
                    if r.min(divisor - r) * 65536 <= divisor && covered(i, j) {
                        return None;
                    }
                }
            }
        }
    }
    Some((planes, start))
}

impl CoverageSource {
    pub fn with_projective(mut self, submit: super::Sample) -> Self {
        self.project = Some(submit);
        self
    }

    pub fn with_projective_linear(mut self, submit: super::Sample, truncate: bool) -> Self {
        self.project_linear = Some(submit);
        self.truncate = truncate;
        self
    }

    pub fn with_sampler(mut self, submit: super::Sample) -> Self {
        self.sample = Some(submit);
        self
    }

    pub fn with_linear(mut self, submit: super::Sample) -> Self {
        self.linear = Some(submit);
        self
    }

    pub fn with_mip_samplers(mut self, point: super::Sample, linear: super::Sample) -> Self {
        self.mip = [Some(point), Some(linear)];
        self
    }

    /// Larger squared base-texel gradient. A constant LOD is valid only
    /// for affine UVs. Perspective needs per-fragment derivatives.
    pub fn footprint(
        &self,
        tri: [[f32; 2]; 3],
        uv: [[f32; 2]; 3],
        inverse: [f32; 3],
    ) -> Option<f32> {
        if self.mip.iter().all(Option::is_none) && self.sample.is_none() && self.linear.is_none()
            || inverse != [inverse[0]; 3]
            || !inverse[0].is_finite()
            || inverse[0] <= 0.
        {
            return None;
        }
        let (points, _, _) = Self::grid(tri)?;
        let [_, ux, uy] = slopes(points, uv.map(|v| v[0]))?;
        let [_, vx, vy] = slopes(points, uv.map(|v| v[1]))?;
        let squared = |v: i64| {
            let f = v as f32 / 65536.;
            f * f
        };
        Some((squared(ux) + squared(vx)).max(squared(uy) + squared(vy)))
    }

    /// Nearest sampling in texel units. The provider owns wrap modes and
    /// image lifetime. Each callback supplies one addressed BGRA8 texel.
    pub fn sample(
        &mut self,
        tri: [[f32; 2]; 3],
        uv: [[f32; 2]; 3],
        texel: impl Fn(i32, i32) -> u32,
    ) -> Option<Shaded> {
        self.filtered(tri, uv, false, texel)
    }

    pub fn filtered(
        &mut self,
        tri: [[f32; 2]; 3],
        uv: [[f32; 2]; 3],
        linear: bool,
        texel: impl Fn(i32, i32) -> u32,
    ) -> Option<Shaded> {
        self.mapped(tri, uv, [1.; 3], linear, texel)
    }

    /// Texel-space UV with reciprocal clip W per vertex.
    pub fn mapped(
        &mut self,
        tri: [[f32; 2]; 3],
        uv: [[f32; 2]; 3],
        inverse: [f32; 3],
        linear: bool,
        texel: impl Fn(i32, i32) -> u32,
    ) -> Option<Shaded> {
        self.mapped_level(tri, uv, inverse, linear, false, texel)
    }

    pub fn mapped_level(
        &mut self,
        tri: [[f32; 2]; 3],
        uv: [[f32; 2]; 3],
        inverse: [f32; 3],
        linear: bool,
        reduced: bool,
        texel: impl Fn(i32, i32) -> u32,
    ) -> Option<Shaded> {
        let projected = inverse[0] != inverse[1] || inverse[0] != inverse[2];
        if inverse.iter().any(|&v| !v.is_finite() || v <= 0.) {
            return None;
        }
        let submit = if reduced {
            if projected {
                return None;
            }
            self.mip[linear as usize]?
        } else if projected && linear {
            self.project_linear?
        } else if projected {
            self.project?
        } else if linear {
            self.linear?
        } else {
            self.sample?
        };
        let (points, origin, [cols, rows]) = Self::grid(tri)?;
        let (uv, q) = if projected {
            let values = [0, 1, 2].map(|i| uv[i].map(|v| v * inverse[i]));
            (values, plane(points, inverse)?)
        } else {
            (uv, [0; 3])
        };
        let coords = [
            plane(points, uv.map(|v| v[0]))?,
            plane(points, uv.map(|v| v[1]))?,
        ];
        // Do not change the selected taps by rounding the input coordinates.
        if linear && !projected && coords.iter().flatten().any(|v| v & 255 != 0) {
            return None;
        }
        // Linear taps straddle the texel center and need one extra
        // source column and row, even across a destination tile seam.
        let span = if linear { 14 } else { 15 };
        let half = if linear { 32768 } else { 0 };
        // Pick the largest square whose addressed samples fit a 16x16
        // source window, including either sign of both derivatives.
        let mut step = 64;
        while coords
            .iter()
            .any(|&[a, b, _]| (a.abs() + b.abs()) * (step - 1) > span * 65536)
        {
            step /= 2;
        }
        let mut step = step as usize;
        let bound = |axis: usize| points.iter().map(|p| p[axis]).max().unwrap() as usize;
        let [width, height] = [bound(0), bound(1)].map(|v| v.div_ceil(256));
        if projected {
            // Preflight every piece before submitting. Shrinking a piece may
            // bring both axes back inside the 16x16 addressed texture.
            loop {
                if step < 8 || width.div_ceil(step) * height.div_ceil(step) > 4096 {
                    return None;
                }
                if (0..height).step_by(step).all(|y| {
                    (0..width).step_by(step).all(|x| {
                        let local = points.map(|[a, b]| [a - x as i32 * 256, b - y as i32 * 256]);
                        outside(local)
                            || project_window(local, coords, q, x, y, step, linear, self.truncate)
                                .is_some()
                    })
                }) {
                    break;
                }
                step /= 2;
            }
        }
        // Bound synchronous requests by the largest ordinary raster grid.
        if width.div_ceil(step) * height.div_ceil(step) > 4096 {
            return None;
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(cols * rows * 4096).ok()?;
        pixels.resize(cols * rows * 4096, u32::MAX);
        let mut mask = Vec::new();
        mask.try_reserve_exact(cols * rows * 64).ok()?;
        mask.resize(cols * rows * 64, 0u64);
        let bits = u64::MAX >> (64 - step);
        let mut tile = Vec::new();
        tile.try_reserve_exact(4096).ok()?;
        tile.resize(4096, u32::MAX);
        for y in (0..height).step_by(step) {
            for x in (0..width).step_by(step) {
                let local = points.map(|[a, b]| [a - x as i32 * 256, b - y as i32 * 256]);
                if outside(local) {
                    continue;
                }
                let (planes, start) = if projected {
                    project_window(local, coords, q, x, y, step, linear, self.truncate)?
                } else {
                    let mut planes = [[0; 3]; 3];
                    let mut start = [0; 2];
                    for (i, [a, b, c]) in coords.into_iter().enumerate() {
                        let k = c.checked_add(x as i32 * a)?.checked_add(y as i32 * b)?;
                        let first = k.checked_add((a.min(0) + b.min(0)) * (step as i32 - 1))?;
                        start[i] = first.checked_sub(half)?.div_euclid(65536);
                        planes[i] = [a, b, k - start[i] * 65536];
                    }
                    (planes, start)
                };
                let mut source = [0; 256];
                for (i, word) in source.iter_mut().enumerate() {
                    *word = texel(start[0] + (i % 16) as i32, start[1] + (i / 16) as i32);
                }
                tile.fill(u32::MAX);
                let Some(coverage) = submit(local, planes, &source, &mut tile) else {
                    if reduced {
                        self.mip[linear as usize] = None;
                    } else if projected && linear {
                        self.project_linear = None;
                    } else if projected {
                        self.project = None;
                    } else if linear {
                        self.linear = None;
                    } else {
                        self.sample = None;
                    }
                    return None;
                };
                self.complete(coverage.sequence)?;
                // Step divides 64, so each piece lies within a single
                // destination tile. Ignore clamped samples beyond it.
                let at = (y / 64 * cols + x / 64) * 4096 + (y % 64) * 64 + x % 64;
                for line in 0..step {
                    let dst = at + line * 64;
                    mask[dst / 64] |= (coverage.rows[line] & bits) << (dst % 64);
                    pixels[dst..dst + step].copy_from_slice(&tile[line * 64..line * 64 + step]);
                }
            }
        }
        Some(Shaded {
            origin,
            cols,
            pixels,
            encoding: Encoding::Linear,
            next: None,
            rows: mask,
        })
    }

    pub fn with_shader(mut self, submit: Paint) -> Self {
        self.paint = Some(submit);
        self
    }

    pub fn shade(&mut self, tri: [[f32; 2]; 3], colors: [[f32; 4]; 3]) -> Option<Shaded> {
        let submit = self.paint?;
        let (points, origin, [cols, rows]) = Self::grid(tri)?;
        let program = planes(points, colors)?;
        let translated = |x: i32, y: i32| program.map(|[dx, dy, k]| [dx, dy, k + x * dx + y * dy]);
        // Linear extrema occur at the corners. Validate every possible
        // translated intercept before submitting the first tile.
        for x in [0, (cols as i32 - 1) * 64] {
            for y in [0, (rows as i32 - 1) * 64] {
                if translated(x, y)
                    .iter()
                    .any(|c| c[2].unsigned_abs() > 1 << 22)
                {
                    return None;
                }
            }
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(cols * rows * 4096).ok()?;
        pixels.resize(cols * rows * 4096, u32::MAX);
        for (i, tile) in pixels.chunks_exact_mut(4096).enumerate() {
            let x = (i % cols) as i32 * 64;
            let y = (i / cols) as i32 * 64;
            let local = points.map(|[a, b]| [a - x * 256, b - y * 256]);
            if outside(local) {
                continue;
            }
            let Some(sequence) = submit(local, translated(x, y), tile) else {
                self.paint = None;
                return None;
            };
            self.complete(sequence)?;
        }
        Some(Shaded {
            origin,
            cols,
            pixels,
            encoding: Encoding::Linear,
            next: None,
            rows: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RGB: [[f32; 4]; 3] = [[1., 0., 0., 1.], [0., 1., 0., 1.], [0., 0., 1., 1.]];
    #[test]
    fn sampled_instructions_require_matching_complete_readbacks() {
        let mut source = CoverageSource::default().with_sampler(|_, _, _, _| unreachable!());
        let level = |pixel| Shaded {
            origin: [4, 8],
            cols: 1,
            pixels: alloc::vec![pixel;4096],
            encoding: Encoding::Linear,
            next: None,
            rows: alloc::vec![1;64],
        };
        let pair = [(7, 0x80ff0000), (3, 0xff008000)];
        let single = super::SampleTiles::single(7, level(pair[0].1)).unwrap();
        assert_eq!(single.color(7, 4, 8), Some([1., 0., 0., 128. / 255.]));
        assert_eq!(single.color(3, 4, 8), None);
        let mut unmasked = level(pair[0].1);
        unmasked.rows.clear();
        assert!(super::SampleTiles::single(7, unmasked).is_none());
        let tiles = source
            .sample_inputs(pair.into_iter(), |_, pixel| {
                let tile = level(pixel);
                Some(if pixel == pair[1].1 {
                    tile.srgb()
                } else {
                    tile
                })
            })
            .unwrap();
        assert!(tiles.contains(4, 8));
        assert_eq!(tiles.color(7, 4, 8), Some([1., 0., 0., 128. / 255.]));
        assert_eq!(
            tiles.color(3, 4, 8),
            Some(crate::srgb::rgba([0, 128, 0, 255]))
        );
        assert_eq!(tiles.color(2, 4, 8), None);
        assert_eq!(tiles.color(3, 5, 8), None);
        assert!(!tiles.contains(3, 8));
        for failure in 0..3 {
            assert!(
                source
                    .sample_inputs(pair.into_iter(), |_, pixel| {
                        let mut tile = level(pixel);
                        if pixel == pair[1].1 {
                            match failure {
                                0 => return None,
                                1 => tile.rows[63] ^= 2,
                                _ => tile.origin[0] += 1,
                            }
                        }
                        Some(tile)
                    })
                    .is_none()
            );
        }
        assert!(
            source
                .sample_inputs([pair[0]; 2].into_iter(), |_, pixel| Some(level(pixel)))
                .is_none()
        );
    }

    #[test]
    fn stale_second_read_retires_device_before_the_next_triangle() {
        let tri = [[0., 0.], [8., 0.], [0., 8.]];
        let mut source = CoverageSource::default()
            .with_sampler(|_, _, _, _| {
                Some(crate::Coverage {
                    sequence: 42,
                    rows: [1; 64],
                })
            })
            .with_multi_report(|ok| assert!(!ok));
        let reads = [(4, ()), (7, ())];
        assert!(
            source
                .sample_inputs(reads.into_iter(), |provider, ()| {
                    provider.sample(tri, [[0.; 2]; 3], |_, _| 0)
                })
                .is_none()
        );
        assert_eq!(source.stats(), (1, 42));
        assert!(
            source
                .sample_inputs(reads.into_iter(), |_, _| panic!("retired"))
                .is_none()
        );
    }

    #[test]
    fn point_mips_decode_each_level_before_interpolation() {
        let level = |pixel| Shaded {
            origin: [0; 2],
            cols: 1,
            pixels: alloc::vec![pixel;4096],
            encoding: Encoding::Linear,
            next: None,
            rows: alloc::vec![1;64],
        };
        let a = level(0x404080ff).srgb();
        assert!(a.between(level(0), 0.5).is_none());
        let a = level(0x404080ff).srgb();
        let b = level(0xc0ff4000).srgb();
        let first = crate::srgb::rgba([64, 128, 255, 64]);
        let second = crate::srgb::rgba([255, 64, 0, 192]);
        let tile = a.between(b, 0.25).unwrap();
        assert_eq!(
            tile.color(0, 0),
            Some(core::array::from_fn(
                |i| first[i] + (second[i] - first[i]) * 0.25
            ))
        );
        assert_eq!(tile.color(1, 0), None);
    }

    #[test]
    fn mip_footprint_and_readbacks_must_describe_the_same_triangle() {
        let tri = [[0., 0.], [8., 0.], [0., 8.]];
        let uv = [[0., 0.], [32., 0.], [0., -16.]];
        let mut source = CoverageSource::new(None).with_mip_samplers(
            |_, _, _, _| {
                Some(crate::Coverage {
                    sequence: 1,
                    rows: [1; 64],
                })
            },
            |_, _, _, _| {
                Some(crate::Coverage {
                    sequence: 2,
                    rows: [2; 64],
                })
            },
        );
        assert_eq!(source.footprint(tri, uv, [1.; 3]), Some(16.));
        assert_eq!(source.footprint(tri, uv, [1., 0.5, 1.]), None);
        assert_eq!(source.footprint([[0.; 2]; 3], uv, [1.; 3]), None);
        assert_eq!(source.footprint(tri, [[f32::NAN; 2]; 3], [1.; 3]), None);
        let mut draw = |linear| source.mapped_level(tri, tri, [1.; 3], linear, true, |_, _| 0);
        let a = draw(false).unwrap();
        let b = draw(true).unwrap();
        assert!(a.between(b, 0.5).is_none());
        // A stale sequence retires both mip samplers.
        assert!(draw(false).is_none());
        assert!(source.mip.iter().all(Option::is_none));
    }

    #[test]
    fn projected_windows_preserve_addressing_and_fail_closed() {
        let tri = [[0., 0.], [64., 0.], [0., 64.]];
        let uv = [[-32., 0.], [0., 0.], [-32., 0.]];
        let inv = [1., 0.5, 1.];
        let mut source = CoverageSource::new(None).with_projective(|_, planes, src, _| {
            // The first piece begins at texel -32 and q decreases to the right.
            assert_eq!(src[0], 0);
            assert_eq!(src[15], 15);
            assert_eq!(planes[2], [-512, 0, 65280]);
            assert_eq!(planes[0], [16384, 0, 8192]);
            None
        });
        for bad in [
            [1., 0., 1.],
            [1., f32::NAN, 1.],
            [1., -1., 1.],
            [1., 0.5, 0.25],
        ] {
            assert!(
                source
                    .mapped(tri, uv, bad, false, |_, _| panic!("invalid divisor"))
                    .is_none()
            );
        }
        assert!(
            source
                .mapped(tri, uv, inv, true, |_, _| panic!("filtered"))
                .is_none()
        );

        let texel = |x: i32, _: i32| (x + 32) as u32;
        assert!(source.mapped(tri, uv, inv, false, texel).is_none());
        assert!(source.project.is_none());
        assert!(
            source
                .mapped(tri, uv, inv, false, |_, _| panic!("retired"))
                .is_none()
        );
    }

    #[test]
    fn projected_filter_rejects_unstable_weights_before_upload() {
        let tri = [[0, 0], [32 * 256, 0], [0, 32 * 256]];
        let q = [0, -512, 65536];
        // At the first pixel these are exactly on the respective
        // nearest-weight and truncated-weight transition boundaries.
        for (u, truncate) in [(65664, false), (65792, true)] {
            let coords = [[0, 0, u], [0; 3]];
            assert!(super::project_window(tri, coords, q, 0, 0, 8, true, truncate).is_none());
        }
        let tri = [[0., 0.], [64., 0.], [0., 64.]];
        let inv = [1., 0.5, 1.];
        let uv = [[0., 0.], [4., 0.], [0., 0.]];
        let mut source = CoverageSource::new(None).with_projective_linear(
            |_, _, _, _| {
                Some(crate::Coverage {
                    sequence: 0,
                    rows: [0; 64],
                })
            },
            false,
        );
        assert!(source.mapped(tri, uv, inv, true, |_, _| 0).is_none());
        assert!(source.project_linear.is_none());
        assert_eq!(source.stats(), (0, 0));
    }

    #[test]
    fn bilinear_rejects_inexact_weights_before_upload() {
        let mut source =
            CoverageSource::new(None).with_linear(|_, _, _, _| panic!("unrepresentable"));
        let tri = [[0., 0.], [64., 0.], [0., 64.]];
        // Both planes are exact Q16. The intercept of the first and
        // slope of the second would change if rounded to Q8.
        for uv in [
            [[0., 0.], [0.25, 0.], [0., 64.]],
            [[0., 0.], [0.125, 0.], [0., 64.]],
        ] {
            assert!(
                source
                    .filtered(tri, uv, true, |_, _| panic!("no upload"))
                    .is_none()
            );
        }
    }

    #[test]
    fn texture_limits_and_stale_sequence() {
        let mut source =
            CoverageSource::new(None).with_sampler(|_, _, _, _| panic!("ineligible sampler"));
        let tri = [[0., 0.], [64., 0.], [0., 64.]];
        for v in [65., f32::NAN, 0.3, 1. / 65536.] {
            assert!(
                source
                    .sample(tri, [[0., 0.], [v, 0.], [0., 1.]], |_, _| 0)
                    .is_none()
            );
        }

        let big = [[0., 0.], [2048., 0.], [0., 2048.]];
        assert!(
            source
                .sample(big, big, |_, _| panic!("oversized grid"))
                .is_none()
        );
        let mut source = CoverageSource::new(None).with_sampler(|_, _, _, _| {
            Some(super::super::Coverage {
                sequence: 1,
                rows: [0; 64],
            })
        });
        assert!(source.sample(tri, tri, |_, _| 0).is_none());
        assert!(source.sample(tri, tri, |_, _| panic!("stale")).is_none());
    }

    #[test]
    fn inexact_or_translucent_planes_never_submit() {
        let mut source =
            CoverageSource::new(None).with_shader(|_, _, _| panic!("ineligible shader"));
        let tri = [[0., 0.], [64., 0.], [0., 64.]];
        for value in [-0.1, 0.3, f32::INFINITY, f32::NAN, 1.25, 1. / 65536.] {
            let mut colors = RGB;
            colors[0][0] = value;
            assert!(source.shade(tri, colors).is_none());
        }
        let mut colors = RGB;
        colors[1][3] = 0.5;
        assert!(source.shade(tri, colors).is_none());
        assert!(
            source
                .shade([[0., 0.], [65., 0.], [0., 65.]], RGB)
                .is_none()
        );
        assert!(
            source
                .shade([[0., 0.], [0.25, 0.], [0., 64.]], RGB)
                .is_none()
        );
        assert!(source.shade(tri, [[1.; 4]; 3]).is_none());
    }
}
