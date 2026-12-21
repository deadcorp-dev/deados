//! Point squares and line segments, including wireframe edges.
mod filtered;
use super::*;

// A diamond centered at a half-pixel has radius 128 in snapped units.
// Its lower slopes and bottom tip are closed. Only Y-major lines also
// include the right tip. See the D3D11 line rasterization rules.
fn diamond(p: Point, center: Point, major: usize) -> bool {
    let x = p[0] - center[0];
    let y = p[1] - center[1];
    let distance = x.abs() + y.abs();
    distance < 128 || distance == 128 && (y > 0 || major == 1 && x == 128)
}

fn line_planes([p, q]: [Screen; 2], t: f32, bias: f32) -> (f32, f32) {
    (
        p.depth + t * (q.depth - p.depth) + bias,
        p.inverse + t * (q.inverse - p.inverse),
    )
}

fn line_inputs(
    ps: &Program,
    v: [&Registers; 2],
    [p, q]: [Screen; 2],
    center: f32,
    centroid: f32,
    sample: f32,
) -> Registers {
    let perspective = |t: f32| {
        let w = t * q.inverse;
        w / ((1. - t) * p.inverse + w)
    };
    interpolate(v[0], v[1], ps.varyings, ps.inputs.flat, |i| {
        let t = ps.interpolation_point(i, center, centroid, sample);
        if ps.screen_linear & (1 << i) != 0 {
            t
        } else {
            perspective(t)
        }
    })
}

impl Raster<'_> {
    pub(super) fn point(&mut self, vertex: Registers) {
        let pos = vertex[self.position];
        let planes = if self.rules.depth_clip != 0 { 6 } else { 4 };
        if pos.iter().any(|v| !v.is_finite()) || (0..planes).any(|p| distance(pos, p) < 0.) {
            return;
        }
        let Some(point) = self.project(&vertex) else {
            return;
        };
        // A unit square centered on this vertex includes its top and
        // left sides, so an integral coordinate selects the previous pixel.
        let multisample = self.rules.multisample != 0 && self.desc.samples > 1;
        let range = |v: i64| {
            if multisample {
                ((v - 128) >> 8)..=((v + 127) >> 8)
            } else {
                let single = (v - 1) >> 8;
                single..=single
            }
        };
        // A multisampled point can reach several pixels of one quad.
        // Keep their individual centroids for position derivatives.
        let [xs, ys] = point.xy.map(range);
        for y in ((*ys.start() & !1)..=*ys.end()).step_by(2) {
            for x in ((*xs.start() & !1)..=*xs.end()).step_by(2) {
                let mut covered = [None; 4];
                let mut coverage = [0; 4];
                for lane in 0..4 {
                    let pixel = [x + (lane & 1) as i64, y + (lane >> 1) as i64];
                    if !xs.contains(&pixel[0]) || !ys.contains(&pixel[1]) {
                        continue;
                    }
                    (covered[lane], coverage[lane]) = self.cover(pixel, true, 1., |offset| {
                        for i in 0..2 {
                            let delta = pixel[i] * 256 + 128 - point.xy[i];
                            if multisample && !(-128..128).contains(&(delta + offset[i] * 16)) {
                                return None;
                            }
                        }
                        Some(point.depth)
                    });
                }
                if let Some(ps) = self.ps
                    && covered.iter().any(Option::is_some)
                {
                    let centroids = self.centroids(ps, coverage);
                    let inputs = |sample| {
                        let mut quad = [vertex; 4];
                        set_positions(ps, &mut quad, [x, y], centroids, sample, |_, _| {
                            (point.depth, point.inverse)
                        });
                        quad
                    };
                    self.shade(ps, true, covered, inputs, |_, _| None);
                }
            }
        }
    }

    pub(super) fn line(&mut self, mut a: Registers, mut b: Registers) {
        let pos = self.position;
        if a[pos].iter().chain(&b[pos]).any(|v| !v.is_finite()) {
            return;
        }
        let planes = if self.rules.depth_clip != 0 { 6 } else { 4 };
        for plane in 0..planes {
            let da = distance(a[pos], plane);
            let db = distance(b[pos], plane);
            if da < 0. && db < 0. {
                return;
            }
            if (da < 0.) != (db < 0.) {
                let v = self.clip_vertex(&a, &b, da / (da - db));
                if da < 0. {
                    a = v;
                } else {
                    b = v;
                }
            }
        }
        if let (Some(p), Some(q)) = (self.project(&a), self.project(&b)) {
            self.segment([&a, &b], [p, q], true, 0.);
        }
    }

    pub(super) fn wire(
        &mut self,
        v: &[Registers; 3],
        points: [Screen; 3],
        edges: [bool; 3],
        front: bool,
        area: i64,
    ) {
        // Wireframe lines inherit facing and the triangle's depth bias.
        let bias = self.depth.as_ref().map_or(0., |(format, _)| {
            let [a, b, c] = points.map(|p| p.xy);
            let pairs = [(b, c), (c, a), (a, b)];
            let ex = pairs.map(|(p, q)| (p[1] - q[1]) * 256);
            let ey = pairs.map(|(p, q)| (q[0] - p[0]) * 256);
            self.rules
                .depth_bias(*format, points.map(|p| p.depth), area, ex, ey)
        });
        for i in 0..3 {
            if edges[i] {
                let j = (i + 1) % 3;
                self.segment([&v[i], &v[j]], [points[i], points[j]], front, bias);
            }
        }
    }

    fn segment(&mut self, v: [&Registers; 2], [p, q]: [Screen; 2], front: bool, bias: f32) {
        let [a, b] = [p.xy, q.xy];
        let major = usize::from((b[1] - a[1]).abs() > (b[0] - a[0]).abs());
        let minor = 1 - major;
        let delta = b[major] - a[major];
        if delta == 0 {
            return;
        }
        if !self.rules.aliased_lines() {
            return self.filtered_line(v, [p, q], major, front, bias);
        }
        let sign = delta.signum();
        let r = self.scissor;
        let (lo, hi) = if major == 0 {
            (r.left, r.right)
        } else {
            (r.top, r.bottom)
        };
        // A start on a diamond's closed bottom tip can immediately exit
        // the row just above an integral Y coordinate.
        let first = ((a[major].min(b[major]) - 1) >> 8).max(i64::from(lo));
        let end = ((a[major].max(b[major]) >> 8) + 1).min(i64::from(hi));
        let mut quad = [0; 2];
        let mut covered = [None; 4];
        let shade = |raster: &mut Self, xy: Point, covered| {
            let Some(ps) = raster.ps else { return };
            // Extrapolate both major-axis centers of the aligned quad
            // for texture gradients, even when only one sample survived.
            let along = [0, 1].map(|i| {
                let offset = (xy[major] + i as i64) * 256 + 128 - a[major];
                offset as f32 / delta as f32
            });
            let pair = along.map(|t| line_inputs(ps, v, [p, q], t, t, t));
            let mut input = core::array::from_fn(|i| pair[(i >> major) & 1]);
            set_positions(ps, &mut input, xy, [[0; 2]; 4], [0; 2], |i, _| {
                line_planes([p, q], along[(i >> major) & 1], bias)
            });
            raster.shade(ps, front, covered, |_| input, |_, _| None);
        };
        // At most one diamond per major-axis column can be crossed.
        // Intersect its center line using integers. Exact minor-axis
        // boundaries belong to the preceding pixel on both axes.
        for i in first..end {
            let offset = i * 256 + 128 - a[major];
            let numerator = a[minor] * delta + offset * (b[minor] - a[minor]);
            let mut pixel = [0; 2];
            pixel[major] = i;
            pixel[minor] = (numerator * sign - 1).div_euclid(delta.abs() * 256);
            let center = pixel.map(|c| c * 256 + 128);
            // The directed segment must exit the diamond. In particular,
            // a shared endpoint inside it belongs to the following line.
            if (offset * sign <= 0 && !diamond(a, center, major))
                || (delta - offset) * sign <= 0
                || diamond(b, center, major)
            {
                continue;
            }
            let t = offset as f32 / delta as f32;
            let z = p.depth + t * (q.depth - p.depth) + bias;
            // Finish pending depth/stencil tests before reusing a quad lane.
            let next = pixel.map(|v| v & !1);
            if quad != next {
                if covered.iter().any(Option::is_some) {
                    shade(self, quad, covered);
                    covered = [None; 4];
                }
                quad = next;
            }
            (covered[lane(pixel)], _) = self.cover(pixel, front, 1., |_| Some(z));
        }
        if covered.iter().any(Option::is_some) {
            shade(self, quad, covered);
        }
    }
}

pub(super) fn lane([x, y]: Point) -> usize {
    ((x & 1) | ((y & 1) << 1)) as usize
}
