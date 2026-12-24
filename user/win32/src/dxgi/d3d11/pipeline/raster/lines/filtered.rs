//! Wide line coverage uses a rectangle perpendicular to the segment.
//! Alpha-antialiased lines instead use the pixel center and modulate
//! source alpha before blending, even on a multisampled target.
use super::*;

fn length(squared: f32) -> f32 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};
    // SAFETY: SSE is part of both Windows target baselines.
    unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(squared))) }
}

impl Raster<'_> {
    pub(super) fn filtered_line(
        &mut self,
        v: [&Registers; 2],
        [p, q]: [Screen; 2],
        major: usize,
        front: bool,
        bias: f32,
    ) {
        let [a, b] = [p.xy, q.xy];
        let d = [b[0] - a[0], b[1] - a[1]];
        // The caller already discarded zero-length segments.
        let squared = (d[0] * d[0] + d[1] * d[1]) as f32;
        let len = length(squared);
        let smooth = self.rules.multisample == 0;
        // The D3D quadrilateral is 1.4 pixels wide. For alpha lines use
        // the wider footprint observed on WARP, including zero-alpha RGB.
        let scale = if smooth { 512. } else { 0.7 * 256. } / len;
        let [nx, ny] = [-d[1], d[0]].map(|x| {
            let value = x as f32 * scale;
            (value + 0.5f32.copysign(value)) as i64
        });
        let corners = [
            [a[0] - nx, a[1] - ny],
            [b[0] - nx, b[1] - ny],
            [b[0] + nx, b[1] + ny],
            [a[0] + nx, a[1] + ny],
        ];
        let edges = [0, 1, 2, 3].map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            (a, b, i64::from(!inclusive(a, b)))
        });
        let along = |xy: Point| ((xy[0] - a[0]) * d[0] + (xy[1] - a[1]) * d[1]) as f32 / squared;
        let r = self.scissor;
        let lo = [i64::from(r.left), i64::from(r.top)];
        let hi = [i64::from(r.right), i64::from(r.bottom)];
        let minor = 1 - major;
        let first = ((a[major].min(b[major]) >> 8) - 2).max(lo[major]) & !1;
        let end = ((a[major].max(b[major]) >> 8) + 3).min(hi[major]);
        // Walk aligned quads in a narrow band. The minor-axis slope
        // is at most one, and the widest half-band is 2*sqrt(2) pixels.
        for u in (first..end).step_by(2) {
            let mid = (a[minor] + ((u + 1) * 256 - a[major]) * d[minor] / d[major]) >> 8;
            let start = (mid - 4).max(lo[minor]) & !1;
            for w in (start..(mid + 5).min(hi[minor])).step_by(2) {
                let [x, y] = if major == 0 { [u, w] } else { [w, u] };
                let pixels = [[x, y], [x + 1, y], [x, y + 1], [x + 1, y + 1]];
                let centers = pixels.map(|xy| xy.map(|v| v * 256 + 128));
                let mut covered = [None; 4];
                let mut coverage = [0; 4];
                for i in 0..4 {
                    let center = centers[i];
                    let alpha = if smooth {
                        let distance = edge(a, b, center).abs() as f32 / (256. * len);
                        (1.5 - distance).max(0.) * 0.45
                    } else {
                        1.
                    };
                    (covered[i], coverage[i]) = self.cover(pixels[i], front, alpha, |[sx, sy]| {
                        let xy = if smooth {
                            center
                        } else {
                            [center[0] + sx * 16, center[1] + sy * 16]
                        };
                        if edges.iter().any(|&(a, b, min)| edge(a, b, xy) < min) {
                            return None;
                        }
                        Some(p.depth + along(xy) * (q.depth - p.depth) + bias)
                    });
                }
                if let Some(ps) = self.ps
                    && covered.iter().any(Option::is_some)
                {
                    let centroids = if smooth {
                        [[0; 2]; 4]
                    } else {
                        self.centroids(ps, coverage)
                    };
                    let at = |i: usize, [sx, sy]: Point| {
                        let xy = centers[i];
                        along([xy[0] + sx * 16, xy[1] + sy * 16])
                    };
                    let inputs = |sample: Point| {
                        let mut quad = core::array::from_fn(|i| {
                            let t = along(centers[i]);
                            let centroid = if ps.centroid_varyings == 0 {
                                t
                            } else {
                                at(i, centroids[i])
                            };
                            line_inputs(ps, v, [p, q], t, centroid, at(i, sample))
                        });
                        set_positions(ps, &mut quad, [x, y], centroids, sample, |i, offset| {
                            line_planes([p, q], at(i, offset), bias)
                        });
                        quad
                    };
                    self.shade(ps, front, covered, inputs, |_, _| None);
                }
            }
        }
    }
}
