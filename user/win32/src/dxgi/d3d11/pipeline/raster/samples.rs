//! Sample locations and output-merger coverage shared by all primitives.
use super::*;

// D3D standard positions, in sixteenths of a pixel relative to its center.
// The array order is also the bit order of the output sample mask.
pub(super) fn pattern(t: TextureDesc, center: bool) -> &'static [Point] {
    if center || t.quality == CENTER_PATTERN {
        return &[[0; 2]; 16][..t.samples as usize];
    }
    match t.samples {
        1 => &[[0, 0]],
        2 => &[[4, 4], [-4, -4]],
        4 => &[[-2, -6], [6, -2], [-6, 2], [2, 6]],
        8 => &[
            [1, -3],
            [-1, 3],
            [5, 1],
            [-3, -5],
            [-5, 5],
            [-7, -1],
            [3, 7],
            [7, -7],
        ],
        16 => &[
            [1, 1],
            [-1, -3],
            [-3, 2],
            [4, -1],
            [-5, -2],
            [2, 5],
            [5, 3],
            [3, -5],
            [-2, 6],
            [0, -7],
            [-4, -6],
            [-6, 4],
            [-8, 0],
            [7, -4],
            [6, 7],
            [-7, -8],
        ],
        _ => unreachable!("validated texture sample count"),
    }
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub(super) base: usize,
    pub(super) mask: u32,
    pub(super) alpha: f32,
}

// Preserve rasterizer samples until the shader supplies depth or coverage.
#[derive(Default)]
pub(super) struct Pending {
    z: [f32; 16],
    front: bool,
    threshold: f32,
}

// D3D allows spatial dithering. These Bayer thresholds reproduce the
// transitions measured on Windows WARP, in render-target coordinates.
fn threshold([x, y]: Point) -> f32 {
    const ORDER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let rank = ORDER[(y & 3) as usize][(x & 3) as usize];
    (67. + 24. * f32::from(rank)) / 512.
}

impl Raster<'_> {
    // Choose once per pixel, before splitting a quad by sample index.
    // Uncovered helpers use the first enabled location for a sparse
    // state mask and the center for a full mask (D3D11.3 section 3.5.5).
    pub(super) fn centroids(&self, ps: &Program, coverage: [u32; 4]) -> [Point; 4] {
        if ps.centroid_varyings == 0 || self.pattern.len() == 1 {
            return [[0; 2]; 4];
        }
        let full = (1 << self.pattern.len()) - 1;
        let enabled = self.output.mask & full;
        coverage.map(|bits| {
            let mask = if bits == 0 { enabled } else { bits };
            if mask == full || mask == 0 {
                [0; 2]
            } else {
                self.pattern[mask.trailing_zeros() as usize]
            }
        })
    }

    pub(super) fn shade(
        &mut self,
        ps: &Program,
        front: bool,
        covered: [Option<Hit>; 4],
        inputs: impl Fn(Point) -> [Registers; 4],
        sampled: impl Fn(usize, usize) -> Option<Vector>,
    ) {
        if !ps.sample_frequency() {
            return self.shade_quad(ps, front, &mut inputs([0; 2]), covered, sampled);
        }
        // Derivatives compare neighboring pixels at the same sample index.
        // Run all four lanes, but only commit the current bit in live lanes.
        let mut mask = covered.iter().flatten().fold(0, |m, hit| m | hit.mask);
        let mut input = if ps.sample_varyings == 0 {
            inputs([0; 2])
        } else {
            [ZERO; 4]
        };
        while mask != 0 {
            let index = mask.trailing_zeros();
            let bit = 1 << index;
            mask &= mask - 1;
            let hits = covered.map(|hit| {
                hit.filter(|h| h.mask & bit != 0)
                    .map(|h| Hit { mask: bit, ..h })
            });
            if ps.sample_varyings != 0 {
                input = inputs(self.pattern[index as usize]);
            }
            if let Some(channel) = ps.inputs.sample {
                channel.broadcast(&mut input, index);
            }
            self.shade_quad(ps, front, &mut input, hits, |_, _| None);
        }
    }

    pub(super) fn finish_coverage(
        &mut self,
        lane: usize,
        hit: &mut Hit,
        alpha: Option<f32>,
        shader_mask: Option<u32>,
        shader_depth: Option<f32>,
    ) {
        let Some(pending) = &self.pending else { return };
        let pixel = &pending[lane];
        // An explicit oMask disables alpha-to-coverage. Neither can
        // restore a sample rejected by geometry or the state sample mask.
        if let Some(mask) = shader_mask {
            hit.mask &= mask;
        } else if let Some(alpha) = alpha
            && self.output.blend.alpha_to_coverage()
        {
            // max(0) also maps NaN to zero. Preserve alpha for blending.
            let scaled = (alpha * hit.alpha).max(0.).min(1.) * self.desc.samples as f32;
            let whole = scaled as u32;
            let count = whole + u32::from(scaled - whole as f32 > pixel.threshold);
            hit.mask &= (1 << count) - 1;
        }
        if let Some((format, depth)) = &mut self.depth {
            // oDepth is already in viewport space. The same value applies
            // to every covered sample of this invocation. Max maps NaN to
            // MinDepth before conversion to the depth buffer's precision.
            let z = shader_depth.map(|z| z.max(self.viewport.min).min(self.viewport.max));
            let mut mask = hit.mask;
            while mask != 0 {
                let i = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if !fragment::depth_test(
                    self.output,
                    *format,
                    depth,
                    hit.base + i,
                    z.unwrap_or(pixel.z[i]),
                    pixel.front,
                ) {
                    hit.mask &= !(1 << i);
                }
            }
        }
        *self.samples = self.samples.wrapping_add(u64::from(hit.mask.count_ones()));
    }

    // Keep primitive coverage after the state mask alongside the samples
    // that passed depth/stencil. Even a rejected lane can supply a gradient.
    pub(super) fn cover(
        &mut self,
        [x, y]: Point,
        front: bool,
        alpha: f32,
        depth_at: impl Fn(Point) -> Option<f32>,
    ) -> (Option<Hit>, u32) {
        let r = self.scissor;
        if x < i64::from(r.left)
            || x >= i64::from(r.right)
            || y < i64::from(r.top)
            || y >= i64::from(r.bottom)
        {
            return (None, 0);
        }
        let base = (y as usize * self.desc.width as usize + x as usize) * self.pattern.len();
        let mut pending = self
            .pending
            .as_mut()
            .map(|quad| &mut quad[lines::lane([x, y])]);
        let mut mask = 0u32;
        let mut coverage = 0u32;
        for (i, &offset) in self.pattern.iter().enumerate() {
            if self.output.mask & (1 << i) == 0 {
                continue;
            }
            let Some(z) = depth_at(offset) else { continue };
            coverage |= 1 << i;
            if let Some(pixel) = pending.as_mut() {
                pixel.z[i] = z.clamp(0., 1.);
            } else if let Some((format, depth)) = &mut self.depth
                && !fragment::depth_test(
                    self.output,
                    *format,
                    depth,
                    base + i,
                    z.clamp(0., 1.),
                    front,
                )
            {
                continue;
            }
            mask |= 1 << i;
        }
        if let Some(pixel) = pending {
            pixel.front = front;
            pixel.threshold = threshold([x, y]);
        } else {
            *self.samples = self.samples.wrapping_add(u64::from(mask.count_ones()));
        }
        ((mask != 0).then_some(Hit { base, mask, alpha }), coverage)
    }
}
