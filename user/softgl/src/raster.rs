//! Homogeneous clipping, window coordinates and single-sample RGB/depth.
use crate::framebuffer::COLORS;
use crate::{CULL, Context, DEPTH, state::*, texture::Rgba};
use alloc::vec::Vec;

use crate::CoverageSource;
use crate::texture::SampleUse;

#[derive(Default)]
pub struct Surface {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
    attachment: Option<Attachment>,
    depth: Vec<f32>,
    stencil: Vec<u8>,
    stencil_stride: usize,
    pub(super) coverage: CoverageSource,
}

// Texture and renderbuffer rows start at the lower left, whereas
// the window DIB and the rasterizer's linear indices start at the top.
struct Attachment {
    colors: [Plane; COLORS],
    depth_stride: usize,
    depth_bits: u32,
}

struct Plane {
    pixels: Vec<[u8; 4]>,
    color_stride: usize,
    alpha: bool,
    // Both the attachment format and FRAMEBUFFER_SRGB enable conversion.
    srgb: bool,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Vertex {
    pub p: [f32; 4],
    pub rgb: [f32; 3],
    pub alpha: f32,
    pub uv: [f32; 4],
    pub plane: f32,
    pub vary: [[f32; 4]; crate::shader::VARYINGS],
}

impl Vertex {
    fn distance(self, plane: usize) -> f32 {
        if plane == 6 {
            return self.plane;
        }
        let d = self.p[plane / 2];
        self.p[3] + if plane % 2 == 0 { d } else { -d }
    }
    fn lerp(self, b: Self, t: f32) -> Self {
        Self {
            vary: core::array::from_fn(|i| {
                core::array::from_fn(|j| self.vary[i][j] + (b.vary[i][j] - self.vary[i][j]) * t)
            }),
            alpha: self.alpha + (b.alpha - self.alpha) * t,
            uv: core::array::from_fn(|i| self.uv[i] + (b.uv[i] - self.uv[i]) * t),
            plane: self.plane + (b.plane - self.plane) * t,
            p: core::array::from_fn(|i| self.p[i] + (b.p[i] - self.p[i]) * t),
            rgb: core::array::from_fn(|i| self.rgb[i] + (b.rgb[i] - self.rgb[i]) * t),
        }
    }
}

pub(super) fn pack(rgb: [f32; 3]) -> u32 {
    let [r, g, b] = rgb.map(|c| (c.clamp(0., 1.) * 255. + 0.5) as u32);
    r << 16 | g << 8 | b
}

pub(super) fn pack_rgba([r, g, b, a]: [f32; 4]) -> u32 {
    pack([r, g, b]) | (((a.clamp(0., 1.) * 255. + 0.5) as u32) << 24)
}

fn color_bytes(color: Rgba, srgb: bool) -> [u8; 4] {
    core::array::from_fn(|i| {
        if i < 3 && srgb {
            crate::srgb::encode(color[i])
        } else {
            (color[i].clamp(0., 1.) * 255. + 0.5) as u8
        }
    })
}

pub(super) fn quantize_depth(z: f32, bits: u32) -> f32 {
    let scale = match bits {
        16 => 65535.,
        24 => 16777215.,
        _ => return z,
    };
    ((z.clamp(0., 1.) as f64 * scale + 0.5) as u32 as f64 / scale) as f32
}

impl Surface {
    pub(super) fn attachment(
        [width, height]: [usize; 2],
        colors: [([usize; 2], bool, bool); COLORS],
        depth: [usize; 2],
        depth_bits: u32,
        stencil_stride: usize,
    ) -> Self {
        // A complete FBO still has drawable bounds for occlusion queries
        // when no color or depth plane is selected for writing.
        for [w, h] in colors.iter().map(|p| p.0).chain(core::iter::once(depth)) {
            debug_assert!(w == 0 || (width <= w && height <= h));
        }
        Self {
            width,
            height,
            stencil_stride,
            attachment: Some(Attachment {
                colors: colors.map(|(size, alpha, srgb)| Plane {
                    srgb,
                    pixels: Vec::new(),
                    color_stride: size[0],
                    alpha,
                }),
                depth_stride: depth[0],
                depth_bits,
            }),
            ..Default::default()
        }
    }

    pub(super) fn store_blit(
        &mut self,
        x: usize,
        y: usize,
        color: Option<[f64; 4]>,
        depth: Option<f32>,
        stencil: Option<u8>,
    ) {
        debug_assert!(x < self.width && y < self.height);
        let at = (self.height - 1 - y) * self.width + x;
        if let Some(value) = color {
            let bytes = value.map(|v| (v + 0.5) as u8);
            if let Some(image) = &mut self.attachment {
                for plane in &mut image.colors {
                    if plane.color_stride != 0 {
                        let mut p = bytes;
                        if plane.srgb {
                            for i in 0..3 {
                                p[i] = crate::srgb::encode((value[i] / 255.) as f32);
                            }
                        }
                        if !plane.alpha {
                            p[3] = 255;
                        }
                        plane.pixels[y * plane.color_stride + x] = p;
                    }
                }
            } else {
                let [r, g, b, _] = bytes;
                self.pixels[at] = u32::from_be_bytes([0, r, g, b]);
            }
        }
        if let Some(value) = stencil {
            self.stencil[y * self.stencil_stride + x] = value;
        }
        if let Some(value) = depth {
            let i = self.depth_index(at);
            self.depth[i] = value;
        }
    }

    pub(super) fn with_window_coverage(
        &mut self,
        window: &mut Surface,
        op: impl FnOnce(&mut Surface),
    ) {
        // Keep completion ordering and retirement on the drawable across
        // changes of offscreen target. Attachments never own a device.
        core::mem::swap(&mut self.coverage, &mut window.coverage);
        op(self);
        core::mem::swap(&mut self.coverage, &mut window.coverage);
    }

    pub(super) fn offscreen(&self) -> bool {
        self.attachment.is_some()
    }

    pub(super) fn swap_color(&mut self, index: usize, pixels: &mut Vec<[u8; 4]>) {
        core::mem::swap(
            &mut self.attachment.as_mut().unwrap().colors[index].pixels,
            pixels,
        );
    }

    pub(super) fn swap_stencil(&mut self, stencil: &mut Vec<u8>) {
        core::mem::swap(&mut self.stencil, stencil);
    }

    pub fn stencil_at(&self, x: i32, y: i32) -> u8 {
        if x as usize >= self.width || y as usize >= self.height || self.stencil.is_empty() {
            return 0;
        }
        self.stencil[y as usize * self.stencil_stride + x as usize]
    }

    pub(super) fn swap_depth(&mut self, depth: &mut Vec<f32>) {
        core::mem::swap(&mut self.depth, depth);
    }

    fn image_index(&self, at: usize, stride: usize) -> usize {
        (self.height - 1 - at / self.width) * stride + at % self.width
    }

    fn depth_index(&self, at: usize) -> usize {
        self.attachment
            .as_ref()
            .map_or(at, |a| self.image_index(at, a.depth_stride))
    }

    fn depth_value(&self, z: f32) -> f32 {
        quantize_depth(z, self.attachment.as_ref().map_or(32, |a| a.depth_bits))
    }

    /// Opt in per drawable. The synchronous callback receives positive
    /// eighth-pixel positions relative to a 32 by 32 or 64 by 64 target.
    pub fn set_coverage_source(
        &mut self,
        source: Option<fn([[u16; 2]; 3]) -> Option<crate::Coverage>>,
    ) {
        self.coverage = CoverageSource::new(source);
    }

    pub fn set_coverage_provider(&mut self, provider: CoverageSource) {
        self.coverage = provider;
    }

    pub fn coverage_stats(&self) -> (u64, u32) {
        self.coverage.stats()
    }

    pub fn resize(&mut self, w: usize, h: usize) -> bool {
        if (w, h) == (self.width, self.height) {
            return true;
        }
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return false;
        }
        let n = w * h;
        if self
            .pixels
            .try_reserve_exact(n.saturating_sub(self.pixels.len()))
            .is_err()
            || self
                .depth
                .try_reserve_exact(n.saturating_sub(self.depth.len()))
                .is_err()
        {
            return false;
        }
        self.pixels.resize(n, 0);
        self.depth.resize(n, 1.);
        self.width = w;
        self.height = h;
        true
    }
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub fn depth_at(&self, x: i32, y: i32) -> f32 {
        if x as usize >= self.width || y as usize >= self.height || self.depth.is_empty() {
            return 0.;
        }
        let at = (self.height - 1 - y as usize) * self.width + x as usize;
        self.depth[self.depth_index(at)]
    }

    pub fn rgba(&self, x: i32, y: i32) -> [u8; 4] {
        if x as usize >= self.width || y as usize >= self.height {
            return [0; 4];
        }
        if let Some(a) = &self.attachment {
            let a = &a.colors[0];
            if a.color_stride == 0 {
                return [0; 4];
            }
            let mut color = a.pixels[y as usize * a.color_stride + x as usize];
            if !a.alpha {
                color[3] = 255;
            }
            return color;
        }
        let c = self.pixels[(self.height - 1 - y as usize) * self.width + x as usize];
        let [_, r, g, b] = c.to_be_bytes();
        [r, g, b, 255]
    }
    fn bounds(&self, c: &Context) -> [usize; 4] {
        if c.flags & SCISSOR == 0 {
            return [0, 0, self.width, self.height];
        }
        let [x, y, w, h] = c.state.scissor;
        let xclip = |v: i32| v.clamp(0, self.width as i32) as usize;
        let yclip = |v: i32| self.height - v.clamp(0, self.height as i32) as usize;
        [
            xclip(x),
            yclip(y.saturating_add(h)),
            xclip(x.saturating_add(w)),
            yclip(y),
        ]
    }
    pub(super) fn clear(
        &mut self,
        c: &Context,
        mask: u32,
        only: Option<usize>,
        color: Rgba,
        depth: f32,
        stencil: i32,
    ) {
        if c.flags & DISCARD != 0 {
            return;
        }
        let [l, t, r, b] = self.bounds(c);
        if self.offscreen() {
            let z = self.depth_value(depth);
            let a = self.attachment.as_mut().unwrap();
            if mask & 0x4000 != 0 {
                for (i, plane) in a.colors.iter_mut().enumerate() {
                    let write = c.state.color_mask[i];
                    if plane.color_stride == 0 || only.is_some_and(|slot| slot != i) {
                        continue;
                    }
                    let channels = [
                        write & 0xff0000 != 0,
                        write & 0xff00 != 0,
                        write & 255 != 0,
                        plane.alpha && write & 0xff000000 != 0,
                    ];
                    let rgba = color_bytes(color, plane.srgb);
                    for y in self.height - b..self.height - t {
                        let row = y * plane.color_stride;
                        for p in &mut plane.pixels[row + l..row + r] {
                            for i in 0..4 {
                                if channels[i] {
                                    p[i] = rgba[i];
                                }
                            }
                        }
                    }
                }
            }
            if mask & 0x400 != 0 && self.stencil_stride != 0 {
                let write = c.state.stencil[0].mask as u8;
                let v = stencil as u8 & write;
                for y in self.height - b..self.height - t {
                    let row = y * self.stencil_stride;
                    let slice = &mut self.stencil[row + l..row + r];
                    if write == 255 {
                        slice.fill(v)
                    } else {
                        for value in slice {
                            *value = (*value & !write) | v;
                        }
                    }
                }
            }
            if mask & 0x100 != 0 && c.state.depth_mask && a.depth_stride != 0 {
                for y in self.height - b..self.height - t {
                    let row = y * a.depth_stride;
                    self.depth[row + l..row + r].fill(z);
                }
            }
            return;
        }
        let color = pack_rgba(color);
        let write = c
            .state
            .draw
            .iter()
            .position(|&mode| mode != 0)
            .filter(|&i| only.is_none_or(|slot| slot == i))
            .map_or(0, |i| c.state.color_mask[i] & 0xffffff);
        for row in t..b {
            let range = row * self.width + l..row * self.width + r;
            if mask & 0x4000 != 0 && write != 0 {
                let pixels = &mut self.pixels[range.clone()];
                if write == 0xffffff {
                    pixels.fill(color & 0xffffff)
                } else {
                    for p in pixels {
                        *p = (*p & !write) | (color & write)
                    }
                }
            }
            if mask & 0x100 != 0 && c.state.depth_mask {
                self.depth[range].fill(depth)
            }
        }
    }
    fn project(&self, v: &mut Vertex, c: &Context) -> bool {
        let [x, y, w, h] = c.viewport.map(|i| i as f32);
        let [u, t, z, q] = v.p;
        if q <= 0. || !q.is_finite() {
            return false;
        }
        let [near, far] = c.state.range;
        v.p = [
            x + (u / q + 1.) * w * 0.5,
            self.height as f32 - y - (t / q + 1.) * h * 0.5,
            near + (far - near) * (z / q + 1.) * 0.5,
            1. / q,
        ];
        true
    }
    pub(super) fn segment(&mut self, c: &Context, mut a: Vertex, mut b: Vertex) {
        for plane in 0..if c.flags & CLIP == 0 { 6 } else { 7 } {
            let (d, e) = (a.distance(plane), b.distance(plane));
            if d < 0. && e < 0. {
                return;
            }
            if d < 0. {
                a = a.lerp(b, d / (d - e))
            } else if e < 0. {
                b = a.lerp(b, d / (d - e))
            }
        }
        if self.project(&mut a, c) && self.project(&mut b, c) {
            self.line(c, a, b)
        }
    }
    fn line(&mut self, c: &Context, a: Vertex, b: Vertex) {
        let [l, top, r, bottom] = self.bounds(c);
        let dx = b.p[0] - a.p[0];
        let dy = b.p[1] - a.p[1];
        let major = dx.abs().max(dy.abs());
        let steps = (major as usize).clamp(1, 8192);
        let width = (c.state.line + 0.5).clamp(1., 16.) as i32;
        let texture = if c.flags & TEXTURE != 0 {
            c.textures.sampler()
        } else {
            None
        };
        let program = c.programs.active();
        let late = program.is_some_and(|p| p.writes_depth());
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            let v = a.lerp(b, t);
            let attr = a.lerp(b, t * b.p[3] / v.p[3]);
            let f = if c.flat { b } else { attr };
            let mut color = [f.rgb[0], f.rgb[1], f.rgb[2], f.alpha];
            if let Some(tex) = &texture {
                let [u, v, r, q] = attr.uv;
                if q == 0. {
                    continue;
                }
                color = tex.apply([u / q, v / q], 0., color, r / q);
            }
            for j in 0..width {
                let shift = (j - width / 2) as f32;
                let x = v.p[0] + if dy.abs() > dx.abs() { shift } else { 0. };
                let y = v.p[1] + if dy.abs() > dx.abs() { 0. } else { shift };
                if x < l as f32 || x >= r as f32 || y < top as f32 || y >= bottom as f32 {
                    continue;
                }
                let at = y as usize * self.width + x as usize;
                let mut depth = v.p[2];
                if !late && !self.early_pass(c, at, depth) {
                    continue;
                }
                if let Some(exe) = program {
                    let coord = [
                        x as usize as f32 + 0.5,
                        self.height as f32 - y as usize as f32 - 0.5,
                        v.p[2],
                        v.p[3],
                    ];
                    let Some((src, z)) = exe.fragment(&c.textures, coord, true, None, |k| {
                        (attr.vary[k], [0.; 4], [0.; 4])
                    }) else {
                        continue;
                    };
                    if late && !self.early_pass(c, at, z) {
                        continue;
                    }
                    color = src;
                    depth = z;
                }
                self.write(c, at, depth, color, true);
            }
        }
    }
    pub(super) fn polygon(&mut self, input: &[Vertex], ctx: &Context, source: Vertex) {
        // A convex quad gains at most one vertex for each clipping plane.
        let mut a = [Vertex::default(); 11];
        let mut b = a;
        let mut n = input.len();
        a[..n].copy_from_slice(input);
        for plane in 0..if ctx.flags & CLIP == 0 { 6 } else { 7 } {
            if a[..n].iter().all(|v| v.distance(plane) >= 0.) {
                continue;
            }
            let mut k = 0;
            let mut last = a[n - 1];
            let mut dl = last.distance(plane);
            for &v in &a[..n] {
                let d = v.distance(plane);
                if (d >= 0.) != (dl >= 0.) {
                    if k == b.len() {
                        return;
                    }
                    b[k] = last.lerp(v, dl / (dl - d));
                    k += 1;
                }
                if d >= 0. {
                    if k == b.len() {
                        return;
                    }
                    b[k] = v;
                    k += 1;
                }
                last = v;
                dl = d;
            }
            if k < 3 {
                return;
            }
            n = k;
            core::mem::swap(&mut a, &mut b);
        }

        for v in &mut a[..n] {
            if !self.project(v, ctx) {
                return;
            }
        }
        let area = (a[1].p[0] - a[0].p[0]) * (a[2].p[1] - a[0].p[1])
            - (a[1].p[1] - a[0].p[1]) * (a[2].p[0] - a[0].p[0]);
        let back = (area > 0.) == (ctx.state.front == 0x901);
        if ctx.flags & CULL != 0
            && (ctx.state.cull == 0x408 || ctx.state.cull == 0x404 + u32::from(back))
        {
            return;
        }
        match ctx.state.polygon[back as usize] {
            0x1b00 => {
                for &v in &a[..n] {
                    self.line(ctx, v, v)
                }
            }
            0x1b01 => {
                for i in 0..n {
                    self.line(ctx, a[i], a[(i + 1) % n])
                }
            }
            _ => {
                for i in 2..n {
                    self.triangle([a[0], a[i - 1], a[i]], ctx, source)
                }
            }
        }
    }

    fn triangle(&mut self, mut tri: [Vertex; 3], ctx: &Context, source: Vertex) {
        // RGB storage is top down, reversing the sign of front faces.
        let cross = |a: Vertex, b: Vertex, c: Vertex| {
            (b.p[0] - a.p[0]) * (c.p[1] - a.p[1]) - (b.p[1] - a.p[1]) * (c.p[0] - a.p[0])
        };
        let area = cross(tri[0], tri[1], tri[2]);
        if !area.is_finite() || area == 0. {
            return;
        }
        if area < 0. {
            tri.swap(1, 2)
        }
        let front = (area < 0.) == (ctx.state.front == 0x901);
        let inv = 1. / area.abs();
        let [a, b, c] = tri;
        let bounds = |i: usize, limit: usize| {
            let lo = a.p[i].min(b.p[i]).min(c.p[i]);
            let hi = a.p[i].max(b.p[i]).max(c.p[i]);
            (lo as usize)..((hi + 1.) as usize).min(limit)
        };
        let [left, top, right, bottom] = self.bounds(ctx);
        let mut xs = bounds(0, right);
        xs.start = xs.start.max(left);
        if xs.is_empty() {
            return;
        }
        let mut ys = bounds(1, bottom);
        ys.start = ys.start.max(top);
        let edges = [(b, c), (c, a), (a, b)];
        let dx = edges.map(|(l, r)| l.p[1] - r.p[1]);
        let dy = edges.map(|(l, r)| r.p[0] - l.p[0]);
        if ys.is_empty() {
            return;
        }
        let screen = tri.map(|v| [v.p[0], v.p[1]]);
        // The device path returns final UNORM8 colors. Any operation
        // that needs an unquantized source stays on the regular path.
        let precise = ctx.flags & ALPHA != 0
            || ctx.state.blend_enabled.iter().any(|&v| v)
            || self
                .attachment
                .as_ref()
                .is_some_and(|a| a.colors.iter().any(|plane| plane.srgb));
        let affine = a.p[3] == b.p[3] && a.p[3] == c.p[3];
        if ctx.flags & OFFSET == 0
            && let Some(shaded) = match ctx.programs.active() {
                Some(exe) => {
                    if let Some((unit, k)) = exe.texture_varying() {
                        ctx.textures.sampler_at(unit).and_then(|s| {
                            s.device_tile(
                                &mut self.coverage,
                                screen,
                                tri.map(|v| [v.vary[k][0], v.vary[k][1]]),
                                tri.map(|v| v.p[3]),
                                SampleUse::Texture,
                                precise,
                            )
                        })
                    } else if precise || !affine {
                        None
                    } else {
                        exe.affine_colors(|i| tri.map(|v| v.vary[i]))
                            .and_then(|colors| self.coverage.shade(screen, colors))
                    }
                }
                None if ctx.flags & TEXTURE != 0 => ctx.textures.sampler().and_then(|s| {
                    if !tri.iter().all(|v| v.uv[3] == 1.) {
                        return None;
                    }
                    let primary = if ctx.flat {
                        source
                    } else {
                        if !tri.iter().all(|v| v.rgb == a.rgb && v.alpha == a.alpha) {
                            return None;
                        }
                        a
                    };
                    let [r, g, b] = primary.rgb;
                    let color = [r, g, b, primary.alpha];
                    s.device_tile(
                        &mut self.coverage,
                        screen,
                        tri.map(|v| [v.uv[0], v.uv[1]]),
                        tri.map(|v| v.p[3]),
                        SampleUse::Fixed(color),
                        precise,
                    )
                }),
                None if affine && !ctx.flat && !precise => self
                    .coverage
                    .shade(screen, tri.map(|v| [v.rgb[0], v.rgb[1], v.rgb[2], v.alpha])),
                _ => None,
            }
        {
            for y in ys {
                for x in xs.clone() {
                    let Some(color) = shaded.color(x, y) else {
                        continue;
                    };
                    let edge = |i: usize| {
                        let p = edges[i].0.p;
                        dx[i] * (x as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
                    };
                    let z = ((edge(0) * a.p[2] + edge(1) * b.p[2] + edge(2) * c.p[2]) * inv)
                        .clamp(0., 1.);
                    let at = y * self.width + x;
                    if self.early_pass(ctx, at, z) {
                        self.write(ctx, at, z, color, front);
                    }
                }
            }
            return;
        }
        let exe = ctx.programs.active();
        let samples = exe.and_then(|program| {
            if program.texture_varying().is_some() {
                return None;
            }
            self.coverage
                .sample_inputs(program.sample_inputs(), |coverage, (unit, k, usage)| {
                    // For a projected read the sampler denominator is
                    // interpolated q/w. Keep r/q in the fragment stage.
                    let q = if matches!(usage, SampleUse::Shadow { projected: true }) {
                        tri.map(|v| v.vary[k][3])
                    } else {
                        [1.; 3]
                    };
                    if q.iter().any(|&v| !v.is_finite() || v <= 0.) {
                        return None;
                    }
                    ctx.textures.sampler_at(unit)?.device_tile(
                        coverage,
                        screen,
                        [0, 1, 2].map(|i| [tri[i].vary[k][0] / q[i], tri[i].vary[k][1] / q[i]]),
                        [0, 1, 2].map(|i| tri[i].p[3] * q[i]),
                        usage,
                        true,
                    )
                })
        });
        let colors = self
            .coverage
            .pixel_colors(samples.as_ref(), || exe?.pixel_expression());
        let coverage = if samples.is_none() {
            self.coverage.tile(screen)
        } else {
            None
        };
        if ctx.flat
            && ctx.flags & (TEXTURE | OFFSET) == 0
            && ctx.programs.active().is_none()
            && let Some(mask) = &coverage
        {
            // The coverage mask replaces edge testing only. Interpolate depth
            // at covered samples and share the usual fragment operations.
            let color = [source.rgb[0], source.rgb[1], source.rgb[2], source.alpha];
            for y in ys {
                for (ox, mut bits) in mask.words(y) {
                    while bits != 0 {
                        let x = ox + bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        if !xs.contains(&x) {
                            continue;
                        }
                        let edge = |i: usize| {
                            let p = edges[i].0.p;
                            dx[i] * (x as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
                        };
                        let z = ((edge(0) * a.p[2] + edge(1) * b.p[2] + edge(2) * c.p[2]) * inv)
                            .clamp(0., 1.);
                        let at = y * self.width + x;
                        if self.early_pass(ctx, at, z) {
                            self.write(ctx, at, z, color, front);
                        }
                    }
                }
            }
            return;
        }
        let include: [bool; 3] =
            core::array::from_fn(|i| dx[i] > 0. || (dx[i] == 0. && dy[i] > 0.));
        let tex = if ctx.flags & TEXTURE != 0 {
            ctx.textures.sampler()
        } else {
            None
        };
        let gradient = |d: [f32; 3], v: [f32; 3]| (d[0] * v[0] + d[1] * v[1] + d[2] * v[2]) * inv;
        let z = tri.map(|v| v.p[2]);
        let bias = if ctx.flags & OFFSET != 0 {
            ctx.state.offset[0] * gradient(dx, z).abs().max(gradient(dy, z).abs())
                + ctx.state.offset[1] * f32::EPSILON
        } else {
            0.
        };
        // Numerators and denominator are linear in screen space. Differentiate
        // their ratio per fragment to choose a mip footprint under perspective.
        let derivatives =
            |d| -> [f32; 3] { [0, 1, 3].map(|i| gradient(d, tri.map(|v| v.uv[i] * v.p[3]))) };
        let (du, dv) = (derivatives(dx), derivatives(dy));
        use crate::shader::batch::{LANES, Packet, Triangle};
        let late = exe.is_some_and(|p| p.writes_depth());
        let mut runner = exe.filter(|_| samples.is_none()).and_then(|e| e.runner());
        let geometry = Triangle {
            tri: &tri,
            dx,
            dy,
            front,
        };
        let mut packet = Packet::default();
        for y in ys {
            let mut e: [f32; 3] = core::array::from_fn(|i| {
                let p = edges[i].0.p;
                dx[i] * (xs.start as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
            });
            for x in xs.clone() {
                let [u, v, w] = e;
                let inside = match (&coverage, &samples) {
                    (Some(mask), _) => mask.contains(x, y),
                    (_, Some(tiles)) => tiles.contains(x, y),
                    _ => (0..3).all(|i| e[i] > 0. || (e[i] == 0. && include[i])),
                };
                for i in 0..3 {
                    e[i] += dx[i]
                }
                if !inside {
                    continue;
                }
                let at = y * self.width + x;

                let depth = ((u * a.p[2] + v * b.p[2] + w * c.p[2]) * inv + bias).clamp(0., 1.);
                // Only reject early when the shader cannot replace Z.
                // Discard and alpha testing still precede the write.
                if !late && !self.early_pass(ctx, at, depth) {
                    continue;
                }
                if let Some(src) = colors.as_ref().and_then(|result| result.color(x, y)) {
                    self.write(ctx, at, depth, src, front);
                    continue;
                }
                let (u, v, w) = (u * a.p[3], v * b.p[3], w * c.p[3]);
                let scale = 1. / (u + v + w);
                if let Some(program) = exe {
                    let coord = [
                        x as f32 + 0.5,
                        (self.height - y) as f32 - 0.5,
                        depth,
                        (u + v + w) * inv,
                    ];
                    if let Some(run) = &mut runner {
                        packet.push(at, coord, [u, v, w], scale);
                        if packet.count == LANES {
                            run.shade(&ctx.textures, &geometry, &mut packet, |at, z, color| {
                                self.write(ctx, at, z, color, front)
                            });
                        }
                        continue;
                    }
                    let interp = |i: usize| {
                        let (l, m, n) = (a.vary[i], b.vary[i], c.vary[i]);
                        let val: [f32; 4] =
                            core::array::from_fn(|j| (u * l[j] + v * m[j] + w * n[j]) * scale);
                        let deriv = |d: [f32; 3], sign: f32| {
                            core::array::from_fn(|j| {
                                let delta = d[0] * a.p[3] * (l[j] - val[j])
                                    + d[1] * b.p[3] * (m[j] - val[j])
                                    + d[2] * c.p[3] * (n[j] - val[j]);
                                delta * scale * sign
                            })
                        };
                        (val, deriv(dx, 1.), deriv(dy, -1.))
                    };
                    if let Some((color, z)) = program.fragment(
                        &ctx.textures,
                        coord,
                        front,
                        samples.as_ref().map(|t| (t, x, y)),
                        interp,
                    ) && (!late || self.early_pass(ctx, at, z))
                    {
                        self.write(ctx, at, z, color, front)
                    }
                    continue;
                }
                let mut color = if ctx.flat {
                    [source.rgb[0], source.rgb[1], source.rgb[2], source.alpha]
                } else {
                    let interp = |x, y, z| (u * x + v * y + w * z) * scale;
                    [
                        interp(a.rgb[0], b.rgb[0], c.rgb[0]),
                        interp(a.rgb[1], b.rgb[1], c.rgb[1]),
                        interp(a.rgb[2], b.rgb[2], c.rgb[2]),
                        interp(a.alpha, b.alpha, c.alpha),
                    ]
                };
                if let Some(t) = &tex {
                    let uvq = |i: usize| u * a.uv[i] + v * b.uv[i] + w * c.uv[i];
                    let den = uvq(3);
                    if den == 0. {
                        continue;
                    }
                    let uv = [uvq(0) / den, uvq(1) / den];
                    let [tw, th] = t.size();
                    let footprint = |d: [f32; 3]| {
                        let x = (d[0] - uv[0] * d[2]) * tw / (den * inv);
                        let y = (d[1] - uv[1] * d[2]) * th / (den * inv);
                        x * x + y * y
                    };
                    color = t.apply(uv, footprint(du).max(footprint(dv)), color, uvq(2) / den);
                }
                self.write(ctx, at, depth, color, front);
            }
        }
        // Each covered sample of this triangle occurs only once, so deferred
        // writes cannot affect the depth test of another lane. Flush before
        // processing the next primitive to preserve blending and depth order.
        if let Some(run) = &mut runner {
            run.shade(&ctx.textures, &geometry, &mut packet, |at, z, color| {
                self.write(ctx, at, z, color, front)
            });
        }
    }
    fn early_pass(&self, c: &Context, at: usize, z: f32) -> bool {
        // A failed depth comparison can still change stencil. Defer both
        // tests until discard, shader depth and the alpha test are known.
        (c.flags & STENCIL != 0 && !self.stencil.is_empty()) || self.depth_pass(c, at, z)
    }

    fn depth_pass(&self, c: &Context, at: usize, z: f32) -> bool {
        c.flags & DEPTH == 0
            || self.depth.is_empty()
            || compare(
                c.state.depth_func,
                self.depth_value(z),
                self.depth[self.depth_index(at)],
            )
    }
    fn stencil_pass(&mut self, c: &Context, at: usize, z: f32, front: bool) -> bool {
        let test = c.state.stencil[usize::from(!front)];
        let (func, reference, mask) = test.func;
        let reference = reference.clamp(0, 255) as u8;
        let mask = mask as u8;
        let i = self.image_index(at, self.stencil_stride);
        let old = self.stencil[i];
        let result = if !compare(func, (reference & mask) as f32, (old & mask) as f32) {
            0
        } else if !self.depth_pass(c, at, z) {
            1
        } else {
            2
        };
        let next = match test.op[result] {
            0 => 0,
            0x1e01 => reference,
            0x1e02 => old.saturating_add(1),
            0x1e03 => old.saturating_sub(1),
            0x150a => !old,
            0x8507 => old.wrapping_add(1),
            0x8508 => old.wrapping_sub(1),
            _ => return result == 2,
        };
        let mask = test.mask as u8;
        self.stencil[i] = (old & !mask) | (next & mask);
        result == 2
    }

    fn write(&mut self, c: &Context, at: usize, z: f32, src: Rgba, front: bool) {
        let s = &c.state;
        if c.flags & ALPHA != 0 && !compare(s.alpha.0, src[3], s.alpha.1) {
            return;
        }
        if c.flags & STENCIL != 0 && !self.stencil.is_empty() && !self.stencil_pass(c, at, z, front)
        {
            return;
        }
        c.queries.pass();
        if c.flags & DEPTH != 0 && s.depth_mask && !self.depth.is_empty() {
            let index = self.depth_index(at);
            self.depth[index] = self.depth_value(z);
        }
        // A fragment contributes once to depth and occlusion, even when
        // several destinations blend against different previous colors.
        if self.attachment.is_some() {
            for (slot, &mode) in s.draw.iter().enumerate() {
                if mode != 0 {
                    self.write_color(c, at, slot, src);
                }
            }
        } else if let Some(slot) = s.draw.iter().position(|&mode| mode != 0) {
            self.write_color(c, at, slot, src);
        }
    }

    fn write_color(&mut self, c: &Context, at: usize, slot: usize, src: Rgba) {
        let s = &c.state;
        let mask = s.color_mask[slot] & 0xffffff;
        let write_alpha = self
            .attachment
            .as_ref()
            .is_some_and(|a| a.colors[slot].alpha)
            && s.color_mask[slot] & 0xff000000 != 0;
        if mask == 0 && !write_alpha {
            return;
        }
        let src = if slot != 0
            && let Some(program) = c.programs.active()
        {
            program.output(slot, src)
        } else {
            src
        };
        let (old, index, srgb) = if let Some(a) = &self.attachment {
            let a = &a.colors[slot];
            if a.color_stride == 0 {
                return;
            }
            let i = self.image_index(at, a.color_stride);
            let [r, g, b, alpha] = a.pixels[i];
            (
                u32::from_be_bytes([if a.alpha { alpha } else { 255 }, r, g, b]),
                i,
                a.srgb,
            )
        } else {
            (self.pixels[at] | 0xff000000, at, false)
        };
        let rgba = if s.blend_enabled[slot] {
            let src = src.map(|v| v.clamp(0., 1.));
            let [alpha, r, g, b] = old.to_be_bytes();
            let dst = if srgb {
                crate::srgb::rgba([r, g, b, alpha])
            } else {
                [r, g, b, alpha].map(|v| v as f32 / 255.)
            };
            core::array::from_fn(|i| {
                let mode = usize::from(i == 3);
                match s.equation[mode] {
                    0x8007 => return src[i].min(dst[i]),
                    0x8008 => return src[i].max(dst[i]),
                    _ => {}
                }
                let factor = |k| match k {
                    1 => 1.,
                    0x300 => src[i],
                    0x301 => 1. - src[i],
                    0x302 => src[3],
                    0x303 => 1. - src[3],
                    0x304 => dst[3],
                    0x305 => 1. - dst[3],
                    0x306 => dst[i],
                    0x307 => 1. - dst[i],
                    0x308 => {
                        if i == 3 {
                            1.
                        } else {
                            src[3].min(1. - dst[3])
                        }
                    }
                    0x8001 => s.blend_color[i],
                    0x8002 => 1. - s.blend_color[i],
                    0x8003 => s.blend_color[3],
                    0x8004 => 1. - s.blend_color[3],
                    _ => 0.,
                };
                let a = src[i] * factor(s.blend[mode * 2]);
                let b = dst[i] * factor(s.blend[mode * 2 + 1]);
                match s.equation[mode] {
                    0x800a => a - b,
                    0x800b => b - a,
                    _ => a + b,
                }
            })
        } else {
            src
        };
        let packed = if srgb {
            let [r, g, b, _] = color_bytes(rgba, true);
            u32::from_be_bytes([0, r, g, b])
        } else {
            pack([rgba[0], rgba[1], rgba[2]])
        };
        let result = (old & !mask) | (packed & mask);
        if let Some(a) = &mut self.attachment {
            let [alpha, r, g, b] = result.to_be_bytes();
            a.colors[slot].pixels[index] = [
                r,
                g,
                b,
                if write_alpha {
                    (rgba[3].clamp(0., 1.) * 255. + 0.5) as u8
                } else {
                    alpha
                },
            ];
        } else {
            self.pixels[index] = result & 0xffffff;
        }
    }
}
pub(super) fn compare(f: u32, a: f32, b: f32) -> bool {
    match f {
        0x201 => a < b,
        0x202 => a == b,
        0x203 => a <= b,
        0x204 => a > b,
        0x205 => a != b,
        0x206 => a >= b,
        0x207 => true,
        _ => false,
    }
}
