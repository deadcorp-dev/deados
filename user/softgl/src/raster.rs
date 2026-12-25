//! Homogeneous clipping, window coordinates and framebuffer rasterization.
use crate::framebuffer::COLORS;
use crate::{CULL, Context, DEPTH, state::*, texture::Rgba};
use alloc::vec::Vec;

use crate::CoverageSource;
use crate::texture::SampleUse;
mod device;
mod lists;
mod pixels;

#[derive(Default)]
pub struct Surface {
    width: usize,
    height: usize,
    // Zero denotes ordinary single-sample storage. The window stays at zero.
    samples: usize,
    sample: usize,
    pixels: Vec<u32>,
    attachment: Option<Attachment>,
    depth: Vec<f32>,
    window_stencil: bool,
    stencil: Vec<u8>,
    stencil_stride: usize,
    pub(super) coverage: CoverageSource,
    batch: lists::Batch,
    device: device::Device,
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
    mask: u32,
    // Both the attachment format and FRAMEBUFFER_SRGB enable conversion.
    srgb: bool,
}

impl Plane {
    // All stored texels have the same expansion as a texture upload.
    // In particular, destination alpha for blending is one without A.
    fn stored(&self, [r, g, b, a]: [u8; 4]) -> [u8; 4] {
        let color = u32::from_be_bytes([a, r, g, b]);
        let [a, r, g, b] = ((color & self.mask) | (0xff000000 & !self.mask)).to_be_bytes();
        [r, g, b, a]
    }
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
    // Fixed draws have no shader outputs. Reuse those interpolation slots
    // for the extra coordinate sets, including during polygon clipping.
    fn coordinate(&self, unit: usize) -> [f32; 4] {
        const { assert!(crate::FIXED_UNITS <= crate::shader::VARYINGS) };
        if unit == 0 { self.uv } else { self.vary[unit] }
    }

    pub(super) fn can_defer_lighting(&self) -> bool {
        self.plane >= 0.
            && self.p[..3].iter().all(|v| v.abs() <= self.p[3])
            && self
                .rgb
                .iter()
                .all(|v| deados_abi::graphics::frame::lighting_value(v.to_bits()))
    }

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

#[inline]
pub(super) fn pack(rgb: [f32; 3]) -> u32 {
    let r = (rgb[0].clamp(0., 1.) * 255. + 0.5) as u32;
    let g = (rgb[1].clamp(0., 1.) * 255. + 0.5) as u32;
    let b = (rgb[2].clamp(0., 1.) * 255. + 0.5) as u32;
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
    /// Window storage is selected once, before the first resize.
    pub fn window(stencil: bool) -> Self {
        Self {
            window_stencil: stencil,
            ..Default::default()
        }
    }

    pub fn window_stencil(&self) -> bool {
        self.window_stencil
    }

    pub(super) fn attachment(
        [width, height]: [usize; 2],
        samples: usize,
        colors: [([usize; 2], u32, bool); COLORS],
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
            samples,
            stencil_stride,
            attachment: Some(Attachment {
                colors: colors.map(|(size, channels, srgb)| Plane {
                    srgb,
                    pixels: Vec::new(),
                    color_stride: size[0],
                    mask: match channels {
                        1 => 0xff0000,
                        2 => 0xffff00,
                        3 => 0xffffff,
                        4 => u32::MAX,
                        _ => 0,
                    },
                }),
                depth_stride: depth[0],
                depth_bits,
            }),
            ..Default::default()
        }
    }

    pub(super) fn select_sample(&mut self, sample: usize) {
        debug_assert!(sample < self.samples.max(1));
        self.sample = sample;
    }

    // Offsets from the center, in top-down raster coordinates. When
    // MULTISAMPLE is off, use center coverage for every stored sample.
    // Depth, stencil, blending and masked writes still see each old value.
    fn positions(&self, c: &Context) -> &'static [[f32; 2]] {
        Self::sample_offsets(self.samples, c.flags & MULTISAMPLE != 0)
    }

    pub(super) fn sample_offsets(samples: usize, enabled: bool) -> &'static [[f32; 2]] {
        match (samples, enabled) {
            (2, true) => &[[-0.25, -0.25], [0.25, 0.25]],
            (4, true) => &[
                [-0.125, -0.375],
                [0.375, -0.125],
                [-0.375, 0.125],
                [0.125, 0.375],
            ],
            (2, false) => &[[0.; 2]; 2],
            (4, false) => &[[0.; 2]; 4],
            _ => &[[0., 0.]],
        }
    }

    pub(super) fn blit_nearest_color_from(
        &mut self,
        src: &Surface,
        x_start: i32,
        x_end: i32,
        x_from: f64,
        x_to: f64,
        x_scale: f64,
        x_limit: i32,
        y_start: i32,
        y_end: i32,
        y_from: f64,
        y_to: f64,
        y_scale: f64,
        y_limit: i32,
    ) -> bool {
        // Fast path for non-sRGB nearest color blits without f64 roundtrips.
        if let Some(a) = &self.attachment
            && a.colors.iter().any(|p| p.color_stride != 0 && p.srgb)
        {
            return false;
        }
        let unit_x = x_scale == 1.0 && x_from == x_to;
        let unit_y = y_scale == 1.0 && y_from == y_to;
        if unit_x && unit_y && self.attachment.is_none() {
            if let Some(src_att) = &src.attachment {
                let plane = &src_att.colors[0];
                if plane.color_stride == 0 {
                    return false;
                }
                let x0 = x_start.max(0) as usize;
                let x1 = x_end.min(x_limit) as usize;
                if x0 >= x1 {
                    return true;
                }
                let y0 = y_start.max(0);
                let y1 = y_end.min(y_limit);
                let dw = self.width;
                let dh = self.height;
                let stride = plane.color_stride;
                let src_px = &plane.pixels;
                let dst_px = &mut self.pixels;
                for dy in y0..y1 {
                    let s_row = &src_px[dy as usize * stride + x0..dy as usize * stride + x1];
                    let d_off = (dh - 1 - dy as usize) * dw + x0;
                    let d_row = &mut dst_px[d_off..d_off + (x1 - x0)];
                    let (d_chunks, d_rem) = d_row.as_chunks_mut::<4>();
                    let (s_chunks, s_rem) = s_row.as_chunks::<4>();
                    for (dst, src4) in d_chunks.iter_mut().zip(s_chunks) {
                        *dst = crate::simd::F4::rgba_u8_to_bgrx4(src4);
                    }
                    for (dst, &[r, g, b, _]) in d_rem.iter_mut().zip(s_rem) {
                        *dst = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
                    }
                }
                return true;
            }
        }
        for dy in y_start..y_end {
            let sy_f = y_from + (dy as f64 + 0.5 - y_to) * y_scale;
            if !(sy_f >= 0.0 && sy_f < y_limit as f64) {
                continue;
            }
            let sy = sy_f as i32;
            for dx in x_start..x_end {
                let sx_f = x_from + (dx as f64 + 0.5 - x_to) * x_scale;
                if !(sx_f >= 0.0 && sx_f < x_limit as f64) {
                    continue;
                }
                let [r, g, b, a] = src.rgba(sx_f as i32, sy);
                if let Some(image) = &mut self.attachment {
                    for plane in &mut image.colors {
                        if plane.color_stride != 0 {
                            plane.pixels[dy as usize * plane.color_stride + dx as usize] =
                                plane.stored([r, g, b, a]);
                        }
                    }
                } else {
                    let at = (self.height - 1 - dy as usize) * self.width + dx as usize;
                    self.pixels[at] = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
                }
            }
        }
        true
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
                        let at = (y * plane.color_stride + x) * self.samples.max(1) + self.sample;
                        plane.pixels[at] = plane.stored(p);
                    }
                }
            } else {
                let [r, g, b, _] = bytes;
                self.pixels[at] = u32::from_be_bytes([0, r, g, b]);
            }
        }
        if let Some(value) = stencil {
            let i = self.image_index(at, self.stencil_stride);
            self.stencil[i] = value;
        }
        if let Some(value) = depth {
            let i = self.depth_index(at);
            self.depth[i] = value;
        }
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
        self.stencil
            [(y as usize * self.stencil_stride + x as usize) * self.samples.max(1) + self.sample]
    }

    pub(super) fn swap_depth(&mut self, depth: &mut Vec<f32>) {
        core::mem::swap(&mut self.depth, depth);
    }

    fn image_index(&self, at: usize, stride: usize) -> usize {
        let pixel = (self.height - 1 - at / self.width) * stride + at % self.width;
        pixel * self.samples.max(1) + self.sample
    }

    fn depth_index(&self, at: usize) -> usize {
        self.attachment
            .as_ref()
            .map_or(at, |a| self.image_index(at, a.depth_stride))
    }

    fn depth_value(&self, z: f32) -> f32 {
        quantize_depth(
            z,
            self.attachment
                .as_ref()
                .map_or(if self.window_stencil { 24 } else { 32 }, |a| a.depth_bits),
        )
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
        if self.batch.collecting || w == 0 || h == 0 || w > 4096 || h > 4096 {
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
            || self.window_stencil
                && self
                    .stencil
                    .try_reserve_exact(n.saturating_sub(self.stencil.len()))
                    .is_err()
        {
            return false;
        }
        self.device_resize();
        self.pixels.resize(n, 0);
        self.depth.resize(n, 1.);
        if self.window_stencil {
            self.stencil.resize(n, 0);
            self.stencil_stride = w;
        }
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
            let i = (y as usize * a.color_stride + x as usize) * self.samples.max(1) + self.sample;
            return a.pixels[i];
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
        if !self.offscreen() && self.device_clear(c, mask, only, color, depth, stencil) {
            return;
        }
        let [l, t, r, b] = self.bounds(c);
        let z = self.depth_value(depth);
        let n = self.samples.max(1);
        // Both window and attachment stencil rows start at the lower left.
        if mask & 0x400 != 0 && self.stencil_stride != 0 {
            let (l, r) = (l * n, r * n);
            let write = c.state.stencil[0].mask as u8;
            let v = stencil as u8 & write;
            for y in self.height - b..self.height - t {
                let row = y * self.stencil_stride * n;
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
        if self.offscreen() {
            let (l, r) = (l * n, r * n);
            let a = self.attachment.as_mut().unwrap();
            if mask & 0x4000 != 0 {
                for (i, plane) in a.colors.iter_mut().enumerate() {
                    let write = c.state.color_mask[i] & plane.mask;
                    if plane.color_stride == 0 || only.is_some_and(|slot| slot != i) {
                        continue;
                    }
                    let channels = [
                        write & 0xff0000 != 0,
                        write & 0xff00 != 0,
                        write & 255 != 0,
                        write & 0xff000000 != 0,
                    ];
                    let rgba = plane.stored(color_bytes(color, plane.srgb));
                    let all_channels = write == plane.mask;
                    for y in self.height - b..self.height - t {
                        let row = y * plane.color_stride * n;
                        if all_channels {
                            plane.pixels[row + l..row + r].fill(rgba);
                        } else {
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
            }
            if mask & 0x100 != 0 && c.state.depth_mask && a.depth_stride != 0 {
                for y in self.height - b..self.height - t {
                    let row = y * a.depth_stride * n;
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
        if l == 0 && r == self.width {
            let range = t * self.width..b * self.width;
            if mask & 0x4000 != 0 && write != 0 {
                let pixels = &mut self.pixels[range.clone()];
                if write == 0xffffff {
                    pixels.fill(color & 0xffffff);
                } else {
                    for p in pixels {
                        *p = (*p & !write) | (color & write);
                    }
                }
            }
            if mask & 0x100 != 0 && c.state.depth_mask {
                self.depth[range].fill(z);
            }
            return;
        }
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
                self.depth[range].fill(z)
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
                let mut end = a.lerp(b, d / (d - e));
                if let Some(exe) = c.programs.active() {
                    exe.apply_flat(core::slice::from_mut(&mut end), &b);
                }
                b = end;
            }
        }
        if self.project(&mut a, c) && self.project(&mut b, c) {
            self.line(c, a, b)
        }
    }
    fn line(&mut self, c: &Context, a: Vertex, b: Vertex) {
        // The frame stream carries filled triangles only.
        self.resolve_attachment(c);
        self.device_demote();
        for (i, &offset) in self.positions(c).iter().enumerate() {
            self.sample = i;
            self.line_sample(c, a, b, offset);
        }
        self.sample = 0;
    }
    fn line_sample(&mut self, c: &Context, a: Vertex, b: Vertex, offset: [f32; 2]) {
        let [l, top, r, bottom] = self.bounds(c);
        let dx = b.p[0] - a.p[0];
        let dy = b.p[1] - a.p[1];
        let major = dx.abs().max(dy.abs());
        let steps = (major as usize).clamp(1, 8192);
        let width = (c.state.line + 0.5).clamp(1., 16.) as i32;
        let program = c.programs.active();
        let mut stages = c.textures.stages();
        let textures: [_; crate::FIXED_UNITS] = core::array::from_fn(|_| {
            if program.is_none() {
                stages.next()
            } else {
                None
            }
        });
        let late = program.is_some_and(|p| p.writes_depth());
        'sample: for i in 0..steps {
            let t = i as f32 / steps as f32;
            let v = a.lerp(b, t);
            let attr = a.lerp(b, t * b.p[3] / v.p[3]);
            let f = if c.flat { b } else { attr };
            let primary = [f.rgb[0], f.rgb[1], f.rgb[2], f.alpha];
            let mut color = primary;
            let mut samples = [[0.; 4]; crate::FIXED_UNITS];
            for (unit, tex) in textures.iter().map_while(Option::as_ref) {
                let [u, v, r, q] = attr.coordinate(*unit);
                if q == 0. {
                    continue 'sample;
                }
                samples[*unit] = tex.fixed_texel([u / q, v / q], 0., r / q);
            }
            for (unit, tex) in textures.iter().map_while(Option::as_ref) {
                color = tex.stage(*unit, &samples, primary, color);
            }
            for j in 0..width {
                let shift = (j - width / 2) as f32;
                let x = v.p[0] - offset[0] + if dy.abs() > dx.abs() { shift } else { 0. };
                let y = v.p[1] - offset[1] + if dy.abs() > dx.abs() { 0. } else { shift };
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
                    let Some((src, z)) =
                        exe.fragment((&c.textures, &c.buffers), coord, true, None, |k| {
                            let value = if exe.flat_varying(k) {
                                b.vary[k]
                            } else {
                                attr.vary[k]
                            };
                            (value, [0.; 4], [0.; 4])
                        })
                    else {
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
        if self.object_pending() {
            for i in 2..input.len() {
                self.batch
                    .push([input[0], input[i - 1], input[i]], ctx.flat, source);
            }
            return;
        }
        let planes = if ctx.flags & CLIP == 0 { 6 } else { 7 };
        let n = input.len();
        if n <= 4 && (0..planes).all(|plane| input.iter().all(|v| v.distance(plane) >= 0.)) {
            let mut a = [Vertex::default(); 4];
            a[..n].copy_from_slice(input);
            self.emit_projected(&mut a[..n], ctx, source);
            return;
        }
        self.clip_and_emit_polygon(input, ctx, source, planes);
    }

    #[inline(never)]
    fn clip_and_emit_polygon(
        &mut self,
        input: &[Vertex],
        ctx: &Context,
        source: Vertex,
        planes: usize,
    ) {
        // A convex quad gains at most one vertex for each clipping plane.
        let mut a = [Vertex::default(); 11];
        let mut b = a;
        let mut n = input.len();
        a[..n].copy_from_slice(input);
        for plane in 0..planes {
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
        self.emit_projected(&mut a[..n], ctx, source);
    }

    fn emit_projected(&mut self, a: &mut [Vertex], ctx: &Context, mut source: Vertex) {
        let n = a.len();
        for v in a.iter_mut() {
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
        if back
            && ctx.flags & crate::LIGHTING != 0
            && ctx.lighting.two_sided
            && ctx.programs.active().is_none()
        {
            // The provoking vertex may itself have been clipped out.
            for v in a.iter_mut().chain(core::iter::once(&mut source)) {
                let [r, g, b, alpha] = v.vary[0];
                v.rgb = [r, g, b];
                v.alpha = alpha;
            }
        }
        if let Some(exe) = ctx.programs.active() {
            exe.apply_flat(a, &source);
        }
        match ctx.state.polygon[back as usize] {
            0x1b00 => {
                for &v in a.iter() {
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

    /// Each contiguous run of set bits is one filled rectangle. Submit
    /// projected triangles directly so polygon mode, face culling, the
    /// viewport and vertex processing cannot alter the pixel operation.
    pub(super) fn bitmap(&mut self, c: &Context, image: &crate::bitmap::Bitmap) {
        let mut v = c.raster.vertex;
        let [x, y, z, w] = v.p;
        let [x, y] = [x - image.origin[0], y - image.origin[1]];
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let [left, top, right, bottom] = self.bounds(c);
        let [width, height] = image.size;
        let multi = self.samples != 0 && c.flags & MULTISAMPLE != 0;
        // A single-sample bitmap starts at floor(position - origin).
        // Keep subpixel offsets for multisample coverage.
        let axis = |v: f32, lo: usize, hi: usize, count: usize| {
            let whole = v as i64;
            let floor = whole.saturating_sub(i64::from(v < whole as f32));
            let clip =
                |edge: usize| (edge as i64).saturating_sub(floor).clamp(0, count as i64) as usize;
            let frac = if multi { v - floor as f32 } else { 0. };
            (
                floor,
                frac,
                clip(lo.saturating_sub(usize::from(frac > 0.)))..clip(hi),
            )
        };
        let (x0, dx, xs) = axis(x, left, right, width);
        let (y0, dy, ys) = axis(y, self.height - bottom, self.height - top, height);
        if xs.is_empty() || ys.is_empty() {
            return;
        }
        v.rgb = v.rgb.map(|n| n.clamp(0., 1.));
        v.alpha = v.alpha.clamp(0., 1.);
        if c.flags & crate::legacy::FOG != 0 && c.programs.active().is_none() {
            v.rgb = c.legacy.fog(v.rgb, c.raster.distance);
        }
        let at = |i: usize, y: f32| Vertex {
            p: [(x0 + i as i64) as f32 + dx, y, z, 1. / w],
            ..v
        };
        for j in ys {
            let y = self.height as f32 - (y0 + j as i64) as f32 - dy;
            let mut i = xs.start;
            while i < xs.end {
                if !image.set(i, j) {
                    i += 1;
                    continue;
                }
                let start = i;
                i += 1;
                while i < xs.end && image.set(i, j) {
                    i += 1;
                }
                self.pixel_quad(
                    c,
                    [at(start, y), at(i, y), at(i, y - 1.), at(start, y - 1.)],
                );
            }
        }
    }

    fn triangle(&mut self, mut tri: [Vertex; 3], ctx: &Context, mut source: Vertex) {
        if let Some(lights) = &ctx.directional {
            if self.device_directional(&tri, ctx, source, lights) {
                return;
            }
            for v in tri.iter_mut().chain(core::iter::once(&mut source)) {
                ctx.shade_deferred(v);
            }
        }
        if self.batch.collecting {
            self.batch.push(tri, ctx.flat, source);
            return;
        }
        if self.device_triangle(&tri, ctx, source) {
            return;
        }
        // Repeat rasterization only. Vertex processing, transform feedback
        // and primitive queries have already executed exactly once.
        for (i, &offset) in self.positions(ctx).iter().enumerate() {
            self.sample = i;
            self.triangle_sample(tri, ctx, source, offset);
        }
        self.sample = 0;
    }

    fn triangle_sample(
        &mut self,
        mut tri: [Vertex; 3],
        ctx: &Context,
        source: Vertex,
        offset: [f32; 2],
    ) {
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
                None if ctx.textures.fixed_mask() > 1 => None,
                None if ctx.textures.fixed_mask() == 1 => ctx.textures.sampler().and_then(|s| {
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
            && ctx.textures.fixed_mask() == 0
            && ctx.flags & OFFSET == 0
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
        let mut stages = ctx.textures.stages();
        let textures: [_; crate::FIXED_UNITS] = core::array::from_fn(|_| {
            if exe.is_some() {
                return None;
            }
            let (unit, sampler) = stages.next()?;
            let derivatives =
                |d| [0, 1, 3].map(|i| gradient(d, tri.map(|v| v.coordinate(unit)[i] * v.p[3])));
            Some((unit, sampler, derivatives(dx), derivatives(dy)))
        });
        use crate::shader::batch::{LANES, Packet, Triangle};
        use crate::simd::F4;
        let late = exe.is_some_and(|p| p.writes_depth());
        let mut runner = exe.filter(|_| samples.is_none()).and_then(|e| e.runner());
        let geometry = Triangle { tri: &tri, dx, dy };
        let draw_slot = if !self.offscreen() {
            ctx.state.draw.iter().position(|&mode| mode != 0)
        } else {
            None
        };
        let fast_opaque = !self.offscreen()
            && ctx.flags & (ALPHA | STENCIL) == 0
            && !ctx.queries.samples_active()
            && draw_slot.is_some_and(|slot| {
                !ctx.state.blend_enabled[slot]
                    && (ctx.state.color_mask[slot] & 0xffffff) == 0xffffff
            });
        let depth_enabled = ctx.flags & DEPTH != 0 && !self.depth.is_empty();
        let depth_func = ctx.state.depth_func;
        let depth_write = depth_enabled && ctx.state.depth_mask;
        let span_len = xs.end - xs.start;
        // Conservative scanline span clamping skips uncovered bbox pixels while
        // keeping exact edge tie rules via a 1-pixel margin on both ends.
        let clamp_span = |e0: [f32; 3]| -> Option<(usize, usize)> {
            let mut lo = 0usize;
            let mut hi = span_len;
            let limit = span_len as f32;
            for i in 0..3 {
                let d = dx[i];
                if d > 0. {
                    if e0[i] < 0. {
                        let t = -e0[i] / d;
                        if t >= limit {
                            return None;
                        }
                        lo = lo.max((t as usize).saturating_sub(1));
                    }
                } else if d < 0. {
                    if e0[i] < 0. {
                        return None;
                    }
                    let t = -e0[i] / d;
                    if t < limit {
                        hi = hi.min(t as usize + 2);
                    }
                } else if e0[i] < 0. || (e0[i] == 0. && !include[i]) {
                    return None;
                }
            }
            (lo < hi).then_some((lo, hi))
        };

        // Fast specialized opaque default-framebuffer paths (no offscreen FBO,
        // alpha test, stencil, blending, partial color mask, or occlusion query).
        if fast_opaque
            && coverage.is_none()
            && samples.is_none()
            && colors.is_none()
            && ctx.textures.simple_environment()
            && exe.is_none()
        {
            let width = self.width;
            let az = a.p[2];
            let bz = b.p[2];
            let cz = c.p[2];
            let aw = a.p[3];
            let bw = b.p[3];
            let cw = c.p[3];
            let z_less = depth_enabled && depth_func == 0x201;
            if let Some((_, t, du, dv)) = &textures[0] {
                let flat = ctx.flat;
                let flat_color = [source.rgb[0], source.rgb[1], source.rgb[2], source.alpha];
                let a_rgba = F4::from([a.rgb[0], a.rgb[1], a.rgb[2], a.alpha]);
                let b_rgba = F4::from([b.rgb[0], b.rgb[1], b.rgb[2], b.alpha]);
                let c_rgba = F4::from([c.rgb[0], c.rgb[1], c.rgb[2], c.alpha]);
                if (z_less || !depth_enabled)
                    && let Some((im, linear, env_mode)) = t.fast_pot_env()
                {
                    let zero4 = F4::splat(0.);
                    let one4 = F4::splat(1.);
                    let az4 = F4::splat(az);
                    let bz4 = F4::splat(bz);
                    let cz4 = F4::splat(cz);
                    let aw4 = F4::splat(aw);
                    let bw4 = F4::splat(bw);
                    let cw4 = F4::splat(cw);
                    let inv4 = F4::splat(inv);
                    let bias4 = F4::splat(bias);
                    let auv0 = F4::splat(a.uv[0]);
                    let buv0 = F4::splat(b.uv[0]);
                    let cuv0 = F4::splat(c.uv[0]);
                    let auv1 = F4::splat(a.uv[1]);
                    let buv1 = F4::splat(b.uv[1]);
                    let cuv1 = F4::splat(c.uv[1]);
                    let auv3 = F4::splat(a.uv[3]);
                    let buv3 = F4::splat(b.uv[3]);
                    let cuv3 = F4::splat(c.uv[3]);
                    let is_replace = env_mode == 0x1e01
                        || (flat
                            && flat_color[0] == 1.
                            && flat_color[1] == 1.
                            && flat_color[2] == 1.);
                    let fr4 = F4::splat(flat_color[0]);
                    let fg4 = F4::splat(flat_color[1]);
                    let fb4 = F4::splat(flat_color[2]);
                    let ar4 = F4::splat(a.rgb[0]);
                    let ag4 = F4::splat(a.rgb[1]);
                    let ab4 = F4::splat(a.rgb[2]);
                    let br4 = F4::splat(b.rgb[0]);
                    let bg4 = F4::splat(b.rgb[1]);
                    let bb4 = F4::splat(b.rgb[2]);
                    let cr4 = F4::splat(c.rgb[0]);
                    let cg4 = F4::splat(c.rgb[1]);
                    let cb4 = F4::splat(c.rgb[2]);
                    let dx1 = [F4::splat(dx[0]), F4::splat(dx[1]), F4::splat(dx[2])];
                    let (inc0, inc1, inc2) = (include[0], include[1], include[2]);
                    for y in ys {
                        let row_base = y * width;
                        let e0: [f32; 3] = core::array::from_fn(|i| {
                            let p = edges[i].0.p;
                            dx[i] * (xs.start as f32 + 0.5 - p[0])
                                + dy[i] * (y as f32 + 0.5 - p[1])
                        });
                        let Some((lo, hi)) = clamp_span(e0) else {
                            continue;
                        };
                        let mut e = e0;
                        for _ in 0..lo {
                            e[0] += dx[0];
                            e[1] += dx[1];
                            e[2] += dx[2];
                        }
                        let mut x = xs.start + lo;
                        let end_x = xs.start + hi;
                        if end_x - x >= 4 {
                            let step_v = |v: f32, d: f32| {
                                let v1 = v + d;
                                let v2 = v1 + d;
                                let v3 = v2 + d;
                                F4::from([v, v1, v2, v3])
                            };
                            let mut eu = step_v(e[0], dx[0]);
                            let mut ev = step_v(e[1], dx[1]);
                            let mut ew = step_v(e[2], dx[2]);
                            while x + 4 <= end_x {
                                let cov = eu
                                    .edge_mask(inc0)
                                    .mask_and(ev.edge_mask(inc1))
                                    .mask_and(ew.edge_mask(inc2));
                                let cm = cov.movemask();
                                if cm != 0 {
                                    let at = row_base + x;
                                    let (pass, pm, d4, old_z) = if z_less {
                                        let d4 = ((eu * az4 + ev * bz4 + ew * cz4) * inv4 + bias4)
                                            .clamp(zero4, one4);
                                        let old_z = F4::from([
                                            self.depth[at],
                                            self.depth[at + 1],
                                            self.depth[at + 2],
                                            self.depth[at + 3],
                                        ]);
                                        let pass = cov.mask_and(d4.cmplt_mask(old_z));
                                        (pass, pass.movemask(), d4, old_z)
                                    } else {
                                        (cov, cm, zero4, zero4)
                                    };
                                    if pm != 0 {
                                        let u = eu * aw4;
                                        let v = ev * bw4;
                                        let w = ew * cw4;
                                        let den = u * auv3 + v * buv3 + w * cuv3;
                                        let pass = pass.mask_and(den.cmpne_mask(zero4));
                                        let pm = pass.movemask();
                                        if pm != 0 {
                                            let uv0 = (u * auv0 + v * buv0 + w * cuv0) / den;
                                            let uv1 = (u * auv1 + v * buv1 + w * cuv1) / den;
                                            let [mut r, mut g, mut b_, _] = if linear {
                                                im.sample_bilinear_pot4(uv0, uv1)
                                            } else {
                                                im.sample_nearest_pot4(uv0, uv1)
                                            };
                                            if !is_replace {
                                                if flat {
                                                    r = fr4 * r;
                                                    g = fg4 * g;
                                                    b_ = fb4 * b_;
                                                } else {
                                                    let scale = one4 / (u + v + w);
                                                    r = ((u * ar4 + v * br4 + w * cr4) * scale) * r;
                                                    g = ((u * ag4 + v * bg4 + w * cg4) * scale) * g;
                                                    b_ = ((u * ab4 + v * bb4 + w * cb4) * scale)
                                                        * b_;
                                                }
                                            }
                                            let packed4 = F4::pack_rgb4(r, g, b_);
                                            if pm == 0xf {
                                                if depth_write {
                                                    self.depth[at..at + 4]
                                                        .copy_from_slice(&d4.array());
                                                }
                                                self.pixels[at..at + 4].copy_from_slice(&packed4);
                                            } else {
                                                if depth_write {
                                                    let nz = F4::blend_mask(pass, d4, old_z);
                                                    self.depth[at..at + 4]
                                                        .copy_from_slice(&nz.array());
                                                }
                                                let old_px = [
                                                    self.pixels[at],
                                                    self.pixels[at + 1],
                                                    self.pixels[at + 2],
                                                    self.pixels[at + 3],
                                                ];
                                                let np = F4::blend_mask_u32(pass, packed4, old_px);
                                                self.pixels[at..at + 4].copy_from_slice(&np);
                                            }
                                        }
                                    }
                                }
                                eu = (((eu + dx1[0]) + dx1[0]) + dx1[0]) + dx1[0];
                                ev = (((ev + dx1[1]) + dx1[1]) + dx1[1]) + dx1[1];
                                ew = (((ew + dx1[2]) + dx1[2]) + dx1[2]) + dx1[2];
                                x += 4;
                            }
                            e = [eu.array()[0], ev.array()[0], ew.array()[0]];
                        }
                        while x < end_x {
                            let [u0, v0, w0] = e;
                            e[0] += dx[0];
                            e[1] += dx[1];
                            e[2] += dx[2];
                            if (u0 > 0. || (u0 == 0. && inc0))
                                && (v0 > 0. || (v0 == 0. && inc1))
                                && (w0 > 0. || (w0 == 0. && inc2))
                            {
                                let at = row_base + x;
                                let depth = if z_less {
                                    let d =
                                        ((u0 * az + v0 * bz + w0 * cz) * inv + bias).clamp(0., 1.);
                                    if !(d < self.depth[at]) {
                                        x += 1;
                                        continue;
                                    }
                                    d
                                } else {
                                    0.
                                };
                                let (u, v, w) = (u0 * aw, v0 * bw, w0 * cw);
                                let den = u * a.uv[3] + v * b.uv[3] + w * c.uv[3];
                                if den != 0. {
                                    let q0 = u * a.uv[0] + v * b.uv[0] + w * c.uv[0];
                                    let q1 = u * a.uv[1] + v * b.uv[1] + w * c.uv[1];
                                    let [uv0, uv1, _, scale] = (F4::from([q0, q1, 0., 1.])
                                        / F4::from([den, den, den, u + v + w]))
                                    .array();
                                    let base_color = if flat {
                                        flat_color
                                    } else {
                                        ((a_rgba * F4::splat(u)
                                            + b_rgba * F4::splat(v)
                                            + c_rgba * F4::splat(w))
                                            * F4::splat(scale))
                                        .array()
                                    };
                                    let color = t.apply([uv0, uv1], 0., base_color, 0.);
                                    if depth_write {
                                        self.depth[at] = depth;
                                    }
                                    self.pixels[at] = pack([color[0], color[1], color[2]]);
                                }
                            }
                            x += 1;
                        }
                    }
                    return;
                }
                let [tw, th] = t.size();
                let needs_fp = t.needs_footprint();
                let uses_ref = t.uses_reference();
                let abs_area = area.abs();
                let d01 = F4::from([du[0], du[1], dv[0], dv[1]]);
                let d2 = F4::from([du[2], du[2], dv[2], dv[2]]);
                let twh = F4::from([tw, th, tw, th]);
                let area4 = F4::splat(abs_area);
                for y in ys {
                    let row_base = y * width;
                    let e0: [f32; 3] = core::array::from_fn(|i| {
                        let p = edges[i].0.p;
                        dx[i] * (xs.start as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
                    });
                    let Some((lo, hi)) = clamp_span(e0) else {
                        continue;
                    };
                    let mut e = e0;
                    for _ in 0..lo {
                        e[0] += dx[0];
                        e[1] += dx[1];
                        e[2] += dx[2];
                    }
                    for x in xs.start + lo..xs.start + hi {
                        let [u0, v0, w0] = e;
                        e[0] += dx[0];
                        e[1] += dx[1];
                        e[2] += dx[2];
                        if !((u0 > 0. || (u0 == 0. && include[0]))
                            && (v0 > 0. || (v0 == 0. && include[1]))
                            && (w0 > 0. || (w0 == 0. && include[2])))
                        {
                            continue;
                        }
                        let at = row_base + x;
                        let depth = ((u0 * az + v0 * bz + w0 * cz) * inv + bias).clamp(0., 1.);
                        if z_less {
                            if !(depth < self.depth[at]) {
                                continue;
                            }
                        } else if depth_enabled && !compare(depth_func, depth, self.depth[at]) {
                            continue;
                        }
                        let (u, v, w) = (u0 * aw, v0 * bw, w0 * cw);
                        let den = u * a.uv[3] + v * b.uv[3] + w * c.uv[3];
                        if den == 0. {
                            continue;
                        }
                        let q0 = u * a.uv[0] + v * b.uv[0] + w * c.uv[0];
                        let q1 = u * a.uv[1] + v * b.uv[1] + w * c.uv[1];
                        let q2 = if uses_ref {
                            u * a.uv[2] + v * b.uv[2] + w * c.uv[2]
                        } else {
                            0.
                        };
                        let [uv0, uv1, reference, scale] = (F4::from([q0, q1, q2, 1.])
                            / F4::from([den, den, den, u + v + w]))
                        .array();
                        let rho = if needs_fp {
                            let uvuv = F4::from([uv0, uv1, uv0, uv1]);
                            let g = ((d01 - uvuv * d2) * twh * area4) / F4::splat(den);
                            let sq = (g * g).array();
                            (sq[0] + sq[1]).max(sq[2] + sq[3])
                        } else {
                            0.
                        };
                        let base_color = if flat {
                            flat_color
                        } else {
                            ((a_rgba * F4::splat(u)
                                + b_rgba * F4::splat(v)
                                + c_rgba * F4::splat(w))
                                * F4::splat(scale))
                            .array()
                        };
                        let color = t.apply([uv0, uv1], rho, base_color, reference);
                        if depth_write {
                            self.depth[at] = depth;
                        }
                        self.pixels[at] = pack([color[0], color[1], color[2]]);
                    }
                }
                return;
            }
            if ctx.flat {
                let packed = pack(source.rgb);
                if z_less || !depth_enabled {
                    let packed4 = [packed; 4];
                    let zero4 = F4::splat(0.);
                    let one4 = F4::splat(1.);
                    let az4 = F4::splat(az);
                    let bz4 = F4::splat(bz);
                    let cz4 = F4::splat(cz);
                    let inv4 = F4::splat(inv);
                    let bias4 = F4::splat(bias);
                    let dx1 = [F4::splat(dx[0]), F4::splat(dx[1]), F4::splat(dx[2])];
                    let (inc0, inc1, inc2) = (include[0], include[1], include[2]);
                    for y in ys {
                        let row_base = y * width;
                        let e0: [f32; 3] = core::array::from_fn(|i| {
                            let p = edges[i].0.p;
                            dx[i] * (xs.start as f32 + 0.5 - p[0])
                                + dy[i] * (y as f32 + 0.5 - p[1])
                        });
                        let Some((lo, hi)) = clamp_span(e0) else {
                            continue;
                        };
                        let mut e = e0;
                        for _ in 0..lo {
                            e[0] += dx[0];
                            e[1] += dx[1];
                            e[2] += dx[2];
                        }
                        let mut x = xs.start + lo;
                        let end_x = xs.start + hi;
                        if end_x - x >= 4 {
                            let step_v = |v: f32, d: f32| {
                                let v1 = v + d;
                                let v2 = v1 + d;
                                let v3 = v2 + d;
                                F4::from([v, v1, v2, v3])
                            };
                            let mut eu = step_v(e[0], dx[0]);
                            let mut ev = step_v(e[1], dx[1]);
                            let mut ew = step_v(e[2], dx[2]);
                            while x + 4 <= end_x {
                                let cov = eu
                                    .edge_mask(inc0)
                                    .mask_and(ev.edge_mask(inc1))
                                    .mask_and(ew.edge_mask(inc2));
                                let cm = cov.movemask();
                                if cm != 0 {
                                    let at = row_base + x;
                                    if z_less {
                                        let d4 = ((eu * az4 + ev * bz4 + ew * cz4) * inv4 + bias4)
                                            .clamp(zero4, one4);
                                        let old_z = F4::from([
                                            self.depth[at],
                                            self.depth[at + 1],
                                            self.depth[at + 2],
                                            self.depth[at + 3],
                                        ]);
                                        let pass = cov.mask_and(d4.cmplt_mask(old_z));
                                        let pm = pass.movemask();
                                        if pm == 0xf {
                                            if depth_write {
                                                self.depth[at..at + 4]
                                                    .copy_from_slice(&d4.array());
                                            }
                                            self.pixels[at..at + 4].copy_from_slice(&packed4);
                                        } else if pm != 0 {
                                            if depth_write {
                                                let nz = F4::blend_mask(pass, d4, old_z);
                                                self.depth[at..at + 4]
                                                    .copy_from_slice(&nz.array());
                                            }
                                            let old_px = [
                                                self.pixels[at],
                                                self.pixels[at + 1],
                                                self.pixels[at + 2],
                                                self.pixels[at + 3],
                                            ];
                                            let np = F4::blend_mask_u32(pass, packed4, old_px);
                                            self.pixels[at..at + 4].copy_from_slice(&np);
                                        }
                                    } else if cm == 0xf {
                                        self.pixels[at..at + 4].copy_from_slice(&packed4);
                                    } else {
                                        let old_px = [
                                            self.pixels[at],
                                            self.pixels[at + 1],
                                            self.pixels[at + 2],
                                            self.pixels[at + 3],
                                        ];
                                        let np = F4::blend_mask_u32(cov, packed4, old_px);
                                        self.pixels[at..at + 4].copy_from_slice(&np);
                                    }
                                }
                                eu = (((eu + dx1[0]) + dx1[0]) + dx1[0]) + dx1[0];
                                ev = (((ev + dx1[1]) + dx1[1]) + dx1[1]) + dx1[1];
                                ew = (((ew + dx1[2]) + dx1[2]) + dx1[2]) + dx1[2];
                                x += 4;
                            }
                            e = [eu.array()[0], ev.array()[0], ew.array()[0]];
                        }
                        while x < end_x {
                            let [u0, v0, w0] = e;
                            e[0] += dx[0];
                            e[1] += dx[1];
                            e[2] += dx[2];
                            if (u0 > 0. || (u0 == 0. && inc0))
                                && (v0 > 0. || (v0 == 0. && inc1))
                                && (w0 > 0. || (w0 == 0. && inc2))
                            {
                                let at = row_base + x;
                                if z_less {
                                    let depth =
                                        ((u0 * az + v0 * bz + w0 * cz) * inv + bias).clamp(0., 1.);
                                    if depth < self.depth[at] {
                                        if depth_write {
                                            self.depth[at] = depth;
                                        }
                                        self.pixels[at] = packed;
                                    }
                                } else {
                                    self.pixels[at] = packed;
                                }
                            }
                            x += 1;
                        }
                    }
                    return;
                }
                for y in ys {
                    let row_base = y * width;
                    let e0: [f32; 3] = core::array::from_fn(|i| {
                        let p = edges[i].0.p;
                        dx[i] * (xs.start as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
                    });
                    let Some((lo, hi)) = clamp_span(e0) else {
                        continue;
                    };
                    let mut e = e0;
                    for _ in 0..lo {
                        e[0] += dx[0];
                        e[1] += dx[1];
                        e[2] += dx[2];
                    }
                    for x in xs.start + lo..xs.start + hi {
                        let [u0, v0, w0] = e;
                        e[0] += dx[0];
                        e[1] += dx[1];
                        e[2] += dx[2];
                        if !((u0 > 0. || (u0 == 0. && include[0]))
                            && (v0 > 0. || (v0 == 0. && include[1]))
                            && (w0 > 0. || (w0 == 0. && include[2])))
                        {
                            continue;
                        }
                        let at = row_base + x;
                        let depth = ((u0 * az + v0 * bz + w0 * cz) * inv + bias).clamp(0., 1.);
                        if !compare(depth_func, depth, self.depth[at]) {
                            continue;
                        }
                        if depth_write {
                            self.depth[at] = depth;
                        }
                        self.pixels[at] = packed;
                    }
                }
                return;
            }
            // Smooth-shaded untextured opaque path
            if z_less || !depth_enabled {
                let zero4 = F4::splat(0.);
                let one4 = F4::splat(1.);
                let az4 = F4::splat(az);
                let bz4 = F4::splat(bz);
                let cz4 = F4::splat(cz);
                let aw4 = F4::splat(aw);
                let bw4 = F4::splat(bw);
                let cw4 = F4::splat(cw);
                let inv4 = F4::splat(inv);
                let bias4 = F4::splat(bias);
                let ar4 = F4::splat(a.rgb[0]);
                let ag4 = F4::splat(a.rgb[1]);
                let ab4 = F4::splat(a.rgb[2]);
                let br4 = F4::splat(b.rgb[0]);
                let bg4 = F4::splat(b.rgb[1]);
                let bb4 = F4::splat(b.rgb[2]);
                let cr4 = F4::splat(c.rgb[0]);
                let cg4 = F4::splat(c.rgb[1]);
                let cb4 = F4::splat(c.rgb[2]);
                let dx1 = [F4::splat(dx[0]), F4::splat(dx[1]), F4::splat(dx[2])];
                let (inc0, inc1, inc2) = (include[0], include[1], include[2]);
                let a_rgb = F4::from([a.rgb[0], a.rgb[1], a.rgb[2], 0.]);
                let b_rgb = F4::from([b.rgb[0], b.rgb[1], b.rgb[2], 0.]);
                let c_rgb = F4::from([c.rgb[0], c.rgb[1], c.rgb[2], 0.]);
                for y in ys {
                    let row_base = y * width;
                    let e0: [f32; 3] = core::array::from_fn(|i| {
                        let p = edges[i].0.p;
                        dx[i] * (xs.start as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
                    });
                    let Some((lo, hi)) = clamp_span(e0) else {
                        continue;
                    };
                    let mut e = e0;
                    for _ in 0..lo {
                        e[0] += dx[0];
                        e[1] += dx[1];
                        e[2] += dx[2];
                    }
                    let mut x = xs.start + lo;
                    let end_x = xs.start + hi;
                    if end_x - x >= 4 {
                        let step_v = |v: f32, d: f32| {
                            let v1 = v + d;
                            let v2 = v1 + d;
                            let v3 = v2 + d;
                            F4::from([v, v1, v2, v3])
                        };
                        let mut eu = step_v(e[0], dx[0]);
                        let mut ev = step_v(e[1], dx[1]);
                        let mut ew = step_v(e[2], dx[2]);
                        while x + 4 <= end_x {
                            let cov = eu
                                .edge_mask(inc0)
                                .mask_and(ev.edge_mask(inc1))
                                .mask_and(ew.edge_mask(inc2));
                            let cm = cov.movemask();
                            if cm != 0 {
                                let at = row_base + x;
                                let (pass, pm, d4, old_z) = if z_less {
                                    let d4 = ((eu * az4 + ev * bz4 + ew * cz4) * inv4 + bias4)
                                        .clamp(zero4, one4);
                                    let old_z = F4::from([
                                        self.depth[at],
                                        self.depth[at + 1],
                                        self.depth[at + 2],
                                        self.depth[at + 3],
                                    ]);
                                    let pass = cov.mask_and(d4.cmplt_mask(old_z));
                                    (pass, pass.movemask(), d4, old_z)
                                } else {
                                    (cov, cm, zero4, zero4)
                                };
                                if pm != 0 {
                                    let u = eu * aw4;
                                    let v = ev * bw4;
                                    let w = ew * cw4;
                                    let scale = one4 / (u + v + w);
                                    let r = (u * ar4 + v * br4 + w * cr4) * scale;
                                    let g = (u * ag4 + v * bg4 + w * cg4) * scale;
                                    let b_ = (u * ab4 + v * bb4 + w * cb4) * scale;
                                    let packed4 = F4::pack_rgb4(r, g, b_);
                                    if pm == 0xf {
                                        if depth_write {
                                            self.depth[at..at + 4].copy_from_slice(&d4.array());
                                        }
                                        self.pixels[at..at + 4].copy_from_slice(&packed4);
                                    } else {
                                        if depth_write {
                                            let nz = F4::blend_mask(pass, d4, old_z);
                                            self.depth[at..at + 4].copy_from_slice(&nz.array());
                                        }
                                        let old_px = [
                                            self.pixels[at],
                                            self.pixels[at + 1],
                                            self.pixels[at + 2],
                                            self.pixels[at + 3],
                                        ];
                                        let np = F4::blend_mask_u32(pass, packed4, old_px);
                                        self.pixels[at..at + 4].copy_from_slice(&np);
                                    }
                                }
                            }
                            eu = (((eu + dx1[0]) + dx1[0]) + dx1[0]) + dx1[0];
                            ev = (((ev + dx1[1]) + dx1[1]) + dx1[1]) + dx1[1];
                            ew = (((ew + dx1[2]) + dx1[2]) + dx1[2]) + dx1[2];
                            x += 4;
                        }
                        e = [eu.array()[0], ev.array()[0], ew.array()[0]];
                    }
                    while x < end_x {
                        let [u0, v0, w0] = e;
                        e[0] += dx[0];
                        e[1] += dx[1];
                        e[2] += dx[2];
                        if (u0 > 0. || (u0 == 0. && inc0))
                            && (v0 > 0. || (v0 == 0. && inc1))
                            && (w0 > 0. || (w0 == 0. && inc2))
                        {
                            let at = row_base + x;
                            let depth = if z_less {
                                let d = ((u0 * az + v0 * bz + w0 * cz) * inv + bias).clamp(0., 1.);
                                if !(d < self.depth[at]) {
                                    x += 1;
                                    continue;
                                }
                                d
                            } else {
                                0.
                            };
                            let (u, v, w) = (u0 * aw, v0 * bw, w0 * cw);
                            let scale = F4::splat(1. / (u + v + w));
                            let rgb = ((a_rgb * F4::splat(u)
                                + b_rgb * F4::splat(v)
                                + c_rgb * F4::splat(w))
                                * scale)
                                .array();
                            if depth_write {
                                self.depth[at] = depth;
                            }
                            self.pixels[at] = pack([rgb[0], rgb[1], rgb[2]]);
                        }
                        x += 1;
                    }
                }
                return;
            }
            let a_rgb = F4::from([a.rgb[0], a.rgb[1], a.rgb[2], 0.]);
            let b_rgb = F4::from([b.rgb[0], b.rgb[1], b.rgb[2], 0.]);
            let c_rgb = F4::from([c.rgb[0], c.rgb[1], c.rgb[2], 0.]);
            for y in ys {
                let row_base = y * width;
                let e0: [f32; 3] = core::array::from_fn(|i| {
                    let p = edges[i].0.p;
                    dx[i] * (xs.start as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
                });
                let Some((lo, hi)) = clamp_span(e0) else {
                    continue;
                };
                let mut e = e0;
                for _ in 0..lo {
                    e[0] += dx[0];
                    e[1] += dx[1];
                    e[2] += dx[2];
                }
                for x in xs.start + lo..xs.start + hi {
                    let [u0, v0, w0] = e;
                    e[0] += dx[0];
                    e[1] += dx[1];
                    e[2] += dx[2];
                    if !((u0 > 0. || (u0 == 0. && include[0]))
                        && (v0 > 0. || (v0 == 0. && include[1]))
                        && (w0 > 0. || (w0 == 0. && include[2])))
                    {
                        continue;
                    }
                    let at = row_base + x;
                    let depth = ((u0 * az + v0 * bz + w0 * cz) * inv + bias).clamp(0., 1.);
                    if !compare(depth_func, depth, self.depth[at]) {
                        continue;
                    }
                    let (u, v, w) = (u0 * aw, v0 * bw, w0 * cw);
                    let scale = F4::splat(1. / (u + v + w));
                    let rgb =
                        ((a_rgb * F4::splat(u) + b_rgb * F4::splat(v) + c_rgb * F4::splat(w))
                            * scale)
                            .array();
                    if depth_write {
                        self.depth[at] = depth;
                    }
                    self.pixels[at] = pack([rgb[0], rgb[1], rgb[2]]);
                }
            }
            return;
        }

        // Hoisted batch-shader scanline path (skips per-pixel fallback branches).
        if let Some(ref mut run) = runner
            && coverage.is_none()
            && samples.is_none()
            && colors.is_none()
        {
            run.prepare(front);
            let mut packet = Packet::default();
            let width = self.width;
            let height = self.height;
            let (az, bz, cz) = (a.p[2], b.p[2], c.p[2]);
            let (aw, bw, cw) = (a.p[3], b.p[3], c.p[3]);
            // Only the window depth plane uses the top-down pixel index.
            // Attachments need their own stride, sample and depth precision.
            let z_less = !self.offscreen()
                && depth_enabled
                && depth_func == 0x201
                && ctx.flags & STENCIL == 0;
            let opaque_fast = fast_opaque && !late;
            for y in ys {
                let row_base = y * width;
                let fy = (height - y) as f32 - 0.5;
                let e0: [f32; 3] = core::array::from_fn(|i| {
                    let p = edges[i].0.p;
                    dx[i] * (xs.start as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
                });
                let Some((lo, hi)) = clamp_span(e0) else {
                    continue;
                };
                let mut e = e0;
                for _ in 0..lo {
                    e[0] += dx[0];
                    e[1] += dx[1];
                    e[2] += dx[2];
                }
                for x in xs.start + lo..xs.start + hi {
                    let [u0, v0, w0] = e;
                    e[0] += dx[0];
                    e[1] += dx[1];
                    e[2] += dx[2];
                    if !((u0 > 0. || (u0 == 0. && include[0]))
                        && (v0 > 0. || (v0 == 0. && include[1]))
                        && (w0 > 0. || (w0 == 0. && include[2])))
                    {
                        continue;
                    }
                    let at = row_base + x;
                    let depth = ((u0 * az + v0 * bz + w0 * cz) * inv + bias).clamp(0., 1.);
                    if !late {
                        if z_less {
                            if !(depth < self.depth[at]) {
                                continue;
                            }
                        } else if !self.early_pass(ctx, at, depth) {
                            continue;
                        }
                    }
                    let (u, v, w) = (u0 * aw, v0 * bw, w0 * cw);
                    let sum = u + v + w;
                    let coord = [x as f32 + 0.5, fy, depth, sum * inv];
                    packet.push(at, coord, [u, v, w], 1. / sum);
                    if packet.count == LANES {
                        if opaque_fast {
                            run.shade_opaque(
                                &ctx.textures,
                                &geometry,
                                &mut packet,
                                &mut self.depth,
                                depth_write,
                                &mut self.pixels,
                            );
                        } else {
                            run.shade(&ctx.textures, &geometry, &mut packet, |at, z, color| {
                                self.write(ctx, at, z, color, front)
                            });
                        }
                    }
                }
            }
            if opaque_fast {
                run.shade_opaque(
                    &ctx.textures,
                    &geometry,
                    &mut packet,
                    &mut self.depth,
                    depth_write,
                    &mut self.pixels,
                );
            } else {
                run.shade(&ctx.textures, &geometry, &mut packet, |at, z, color| {
                    self.write(ctx, at, z, color, front)
                });
            }
            return;
        }

        if let Some(run) = &mut runner {
            run.prepare(front);
        }
        let mut packet = Packet::default();
        let frag_grads = exe.is_some_and(|p| p.needs_gradients());
        for y in ys {
            let e0: [f32; 3] = core::array::from_fn(|i| {
                let p = edges[i].0.p;
                dx[i] * (xs.start as f32 + 0.5 - p[0]) + dy[i] * (y as f32 + 0.5 - p[1])
            });
            let e0 = if self.samples == 0 {
                e0
            } else {
                core::array::from_fn(|i| e0[i] + dx[i] * offset[0] + dy[i] * offset[1])
            };
            let (lo, hi) = if coverage.is_none() && samples.is_none() {
                let Some(span) = clamp_span(e0) else {
                    continue;
                };
                span
            } else {
                (0, span_len)
            };
            let mut e = e0;
            for _ in 0..lo {
                e[0] += dx[0];
                e[1] += dx[1];
                e[2] += dx[2];
            }
            'pixel: for x in xs.start + lo..xs.start + hi {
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
                            if fast_opaque && !late {
                                run.shade_opaque(
                                    &ctx.textures,
                                    &geometry,
                                    &mut packet,
                                    &mut self.depth,
                                    depth_write,
                                    &mut self.pixels,
                                );
                            } else {
                                run.shade(&ctx.textures, &geometry, &mut packet, |at, z, color| {
                                    self.write(ctx, at, z, color, front)
                                });
                            }
                        }
                        continue;
                    }
                    let interp = |i: usize| {
                        if program.flat_varying(i) {
                            return (source.vary[i], [0.; 4], [0.; 4]);
                        }
                        let (l, m, n) = (a.vary[i], b.vary[i], c.vary[i]);
                        let val = ((F4::from(l) * F4::splat(u)
                            + F4::from(m) * F4::splat(v)
                            + F4::from(n) * F4::splat(w))
                            * F4::splat(scale))
                        .array();
                        if !frag_grads {
                            return (val, [0.; 4], [0.; 4]);
                        }
                        let v_val = F4::from(val);
                        let fl = F4::from(l) - v_val;
                        let fm = F4::from(m) - v_val;
                        let fn_ = F4::from(n) - v_val;
                        let deriv = |d: [f32; 3], sign: f32| {
                            let delta = fl * F4::splat(d[0] * a.p[3])
                                + fm * F4::splat(d[1] * b.p[3])
                                + fn_ * F4::splat(d[2] * c.p[3]);
                            (delta * F4::splat(scale * sign)).array()
                        };
                        (val, deriv(dx, 1.), deriv(dy, -1.))
                    };
                    if let Some((color, z)) = program.fragment(
                        (&ctx.textures, &ctx.buffers),
                        coord,
                        front,
                        samples.as_ref().map(|t| (t, x, y)),
                        interp,
                    ) {
                        if fast_opaque && !late {
                            if depth_write {
                                self.depth[at] = z;
                            }
                            self.pixels[at] = pack([color[0], color[1], color[2]]);
                        } else if !late || self.early_pass(ctx, at, z) {
                            self.write(ctx, at, z, color, front);
                        }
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
                // A combiner can reference a later unit. Filter once per
                // enabled unit before applying the environments in order.
                let primary = color;
                let mut texels = [[0.; 4]; crate::FIXED_UNITS];
                for (unit, t, du, dv) in textures.iter().map_while(Option::as_ref) {
                    let uvq = |i: usize| {
                        u * a.coordinate(*unit)[i]
                            + v * b.coordinate(*unit)[i]
                            + w * c.coordinate(*unit)[i]
                    };
                    let den = uvq(3);
                    if den == 0. {
                        continue 'pixel;
                    }
                    let inv_den = 1. / den;
                    let uv = [uvq(0) * inv_den, uvq(1) * inv_den];
                    let rho = if t.needs_footprint() {
                        let [tw, th] = t.size();
                        let s = inv_den * area.abs();
                        let ux = (du[0] - uv[0] * du[2]) * tw * s;
                        let uy = (du[1] - uv[1] * du[2]) * th * s;
                        let vx = (dv[0] - uv[0] * dv[2]) * tw * s;
                        let vy = (dv[1] - uv[1] * dv[2]) * th * s;
                        (ux * ux + uy * uy).max(vx * vx + vy * vy)
                    } else {
                        0.
                    };
                    let reference = if t.uses_reference() {
                        uvq(2) * inv_den
                    } else {
                        0.
                    };
                    texels[*unit] = t.fixed_texel(uv, rho, reference);
                }
                for (unit, t, _, _) in textures.iter().map_while(Option::as_ref) {
                    color = t.stage(*unit, &texels, primary, color);
                }
                self.write(ctx, at, depth, color, front);
            }
        }
        // Each covered sample of this triangle occurs only once, so deferred
        // writes cannot affect the depth test of another lane. Flush before
        // processing the next primitive to preserve blending and depth order.
        if let Some(run) = &mut runner {
            if fast_opaque && !late {
                run.shade_opaque(
                    &ctx.textures,
                    &geometry,
                    &mut packet,
                    &mut self.depth,
                    depth_write,
                    &mut self.pixels,
                );
            } else {
                run.shade(&ctx.textures, &geometry, &mut packet, |at, z, color| {
                    self.write(ctx, at, z, color, front)
                });
            }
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

    fn write(&mut self, c: &Context, at: usize, z: f32, mut src: Rgba, front: bool) {
        let s = &c.state;
        if self.samples != 0 && c.flags & MULTISAMPLE != 0 {
            let covered = |value: f32| self.sample < (value * self.samples as f32 + 0.5) as usize;
            if c.flags & SAMPLE_COVERAGE != 0 && covered(s.sample_coverage.0) == s.sample_coverage.1
                || c.flags & ALPHA_TO_COVERAGE != 0 && !covered(src[3])
                || c.flags & SAMPLE_MASK != 0 && s.sample_mask & (1 << self.sample) == 0
            {
                return;
            }
            if c.flags & ALPHA_TO_ONE != 0 {
                src[3] = 1.;
            }
        }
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
        let write = s.color_mask[slot]
            & self
                .attachment
                .as_ref()
                .map_or(0xffffff, |a| a.colors[slot].mask);
        let mask = write & 0xffffff;
        let write_alpha = write & 0xff000000 != 0;
        if write == 0 {
            return;
        }
        let mut src = if slot != 0
            && let Some(program) = c.programs.active()
        {
            program.output(slot, src)
        } else {
            src
        };
        if slot != 0
            && self.samples != 0
            && c.flags & (MULTISAMPLE | ALPHA_TO_ONE) == (MULTISAMPLE | ALPHA_TO_ONE)
        {
            src[3] = 1.;
        }
        let (old, index, srgb) = if let Some(a) = &self.attachment {
            let a = &a.colors[slot];
            if a.color_stride == 0 {
                return;
            }
            let i = self.image_index(at, a.color_stride);
            let [r, g, b, alpha] = a.pixels[i];
            (u32::from_be_bytes([alpha, r, g, b]), i, a.srgb)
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
                match s.equation[slot][mode] {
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
                let a = src[i] * factor(s.blend[slot][mode * 2]);
                let b = dst[i] * factor(s.blend[slot][mode * 2 + 1]);
                match s.equation[slot][mode] {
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
