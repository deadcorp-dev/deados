//! Pixel rectangles in OpenGL window coordinates. Projected triangles
//! bypass vertex processing, face culling, polygon mode and the viewport.
use super::*;
use crate::rectangle::{PixelData, Rectangle};

struct Axis {
    origin: f64,
    zoom: f64,
    lower: f64,
    upper: f64,
    multi: bool,
}

impl Axis {
    fn new(pos: f32, scale: f32, lo: usize, hi: usize, multi: bool) -> Self {
        Self {
            origin: pos.into(),
            zoom: scale.into(),
            lower: lo as f64,
            upper: hi as f64,
            multi,
        }
    }

    fn edge(&self, n: usize) -> f32 {
        let v = (self.origin + n as f64 * self.zoom).clamp(self.lower, self.upper);
        if self.multi {
            return v as f32;
        }
        // The lower edge owns a center exactly on the boundary. Both
        // ends use ceil(edge - 0.5), even when zoom reverses the axis.
        let whole = v as usize;
        (whole + usize::from(v - whole as f64 > 0.5)) as f32
    }

    fn range(&self, start: usize, end: usize) -> [f32; 2] {
        let a = self.edge(start);
        let b = self.edge(end);
        [a.min(b), a.max(b)]
    }
}

impl Surface {
    pub(crate) fn pixels_rect(&mut self, c: &mut Context, image: &mut Rectangle) {
        use PixelData::*;
        let [x, y, _, w] = c.raster.vertex.p;
        let [zx, zy] = c.zoom;
        let [width, height] = image.size;
        let stencil = matches!(image.data, Stencil(_) | Packed(_));
        if stencil
            && (self.stencil.is_empty() || matches!(image.data, Packed(_)) && self.depth.is_empty())
        {
            return c.error(crate::INVALID_OPERATION);
        }
        if ![x, y, zx, zy].into_iter().all(f32::is_finite) || zx == 0. || zy == 0. {
            return;
        }
        let [l, t, r, b] = self.bounds(c);
        let multi = !stencil && self.samples != 0 && c.flags & MULTISAMPLE != 0;
        let xs = Axis::new(x, zx, l, r, multi);
        let ys = Axis::new(y, zy, self.height - b, self.height - t, multi);
        let [left, right] = xs.range(0, width);
        let [bottom, top] = ys.range(0, height);
        if left == right || bottom == top {
            return;
        }
        if let Color(data) = &image.data
            && self.device_pixels(c, image.size, data, &mut image.texture)
        {
            return;
        }
        let mut v = c.raster.vertex;
        v.p[3] = 1. / w;
        let rgb = v.rgb.map(|n| n.clamp(0., 1.));
        let alpha = v.alpha.clamp(0., 1.);
        let flags = c.flags;
        let scissor = c.state.scissor;
        let h = self.height as f32;
        // A stencil transfer only obeys ownership, scissor and write
        // masks. A bounded clear performs exactly those operations.
        if stencil {
            c.flags |= SCISSOR;
        }
        let same = |a: usize, b: usize| match &image.data {
            Color(d) => d[a] == d[b],
            Float(d) => d[a] == d[b],
            Depth(d) => d[a] == d[b],
            Stencil(d) => d[a] == d[b],
            Packed(d) => d[a] == d[b],
        };
        for j in 0..height {
            let [bottom, top] = ys.range(j, j + 1);
            if bottom == top {
                continue;
            }
            let mut i = 0;
            while i < width {
                let start = i;
                let k = j * width + i;
                i += 1;
                while i < width && same(k, j * width + i) {
                    i += 1;
                }
                let [left, right] = xs.range(start, i);
                if left == right {
                    continue;
                }
                let color = match &image.data {
                    Color(d) => d[k].map(|n| n as f32 / 255.),
                    Float(d) => d[k].map(|n| n.clamp(0., 1.)),
                    Depth(d) => {
                        v.p[2] = d[k].clamp(0., 1.);
                        [rgb[0], rgb[1], rgb[2], alpha]
                    }
                    Stencil(_) | Packed(_) => {
                        let (mask, depth, value) = match &image.data {
                            Stencil(d) => (0x400, 0., d[k]),
                            Packed(d) => (0x500, d[k].0.clamp(0., 1.), d[k].1),
                            _ => unreachable!(),
                        };
                        c.state.scissor = [
                            left as i32,
                            bottom as i32,
                            (right - left) as i32,
                            (top - bottom) as i32,
                        ];
                        self.clear(c, mask, None, [0.; 4], depth, value.into());
                        continue;
                    }
                };
                v.rgb = [color[0], color[1], color[2]];
                v.alpha = color[3];
                if c.flags & crate::legacy::FOG != 0 && c.programs.active().is_none() {
                    v.rgb = c.legacy.fog(v.rgb, c.raster.distance);
                }
                let at = |x, y| Vertex {
                    p: [x, h - y, v.p[2], v.p[3]],
                    ..v
                };
                self.pixel_quad(
                    c,
                    [
                        at(left, bottom),
                        at(right, bottom),
                        at(right, top),
                        at(left, top),
                    ],
                );
            }
        }
        c.flags = flags;
        c.state.scissor = scissor;
    }

    pub(super) fn pixel_quad(&mut self, c: &Context, [a, mut b, end, mut d]: [Vertex; 4]) {
        // Pixel operations use the front stencil state.
        if c.state.front != 0x901 {
            core::mem::swap(&mut b, &mut d);
        }
        self.triangle([a, b, end], c, a);
        self.triangle([a, end, d], c, a);
    }
}
