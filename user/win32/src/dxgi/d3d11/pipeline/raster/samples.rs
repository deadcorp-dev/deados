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

impl Raster<'_> {
    // Shading runs once per pixel. Depth, stencil and occlusion count each
    // enabled sample independently, even when their positions coincide.
    pub(super) fn cover(
        &mut self,
        [x, y]: Point,
        front: bool,
        alpha: f32,
        depth_at: impl Fn(Point) -> Option<f32>,
    ) -> Option<Hit> {
        let r = self.scissor;
        if x < i64::from(r.left)
            || x >= i64::from(r.right)
            || y < i64::from(r.top)
            || y >= i64::from(r.bottom)
        {
            return None;
        }
        let base = (y as usize * self.desc.width as usize + x as usize) * self.pattern.len();
        let mut mask = 0u32;
        for (i, &offset) in self.pattern.iter().enumerate() {
            if self.output.mask & (1 << i) == 0 {
                continue;
            }
            let Some(z) = depth_at(offset) else { continue };
            if let Some((format, depth)) = &mut self.depth
                && !fragment::depth_test(
                    self.output,
                    *format,
                    &mut depth[base + i],
                    z.clamp(0., 1.),
                    front,
                )
            {
                continue;
            }
            mask |= 1 << i;
        }
        *self.samples = self.samples.wrapping_add(u64::from(mask.count_ones()));
        (mask != 0).then_some(Hit { base, mask, alpha })
    }
}
