//! Device rendering for a window and its offscreen draws. Filled fixed-function
//! triangles, program triangles the specializer reduces to a fixed
//! combine, and clears go to the frame stream once the device holds the
//! newest color and depth. Everything else first brings both planes back
//! to the CPU, then waits a growing number of presents before promoting.
use super::{Surface, Vertex, pack_rgba};
use crate::frame::{self, FrameApi, Present, StateWords, TRIANGLE, bytes, bytes_mut};
use crate::shader::{Shaded, Special};
use crate::{Context, DEPTH, state::*, texture::Rgba};
use deados_abi::graphics::frame as f;

mod offscreen;

/// Presents to stay on the CPU after a demotion, doubled each time.
const MAX_PENALTY: u32 = 256;

#[derive(Default)]
pub(super) struct Device {
    batch: offscreen::Batch,
    api: Option<&'static FrameApi>,
    handle: u32,
    size: [usize; 2],
    /// The device holds the newest color and depth.
    active: bool,
    /// After any transport failure the CPU keeps the drawable.
    lost: bool,
    /// CPU color and depth lag behind the device.
    stale: [bool; 2],
    /// The platform cannot present the device color itself.
    indirect: bool,
    backoff: u32,
    penalty: u32,
}

impl Drop for Device {
    fn drop(&mut self) {
        if let Some(api) = self.api
            && self.handle != 0
        {
            frame::discard(self.handle);
            (api.release_surface)(self.handle);
        }
    }
}

impl Device {
    fn release(&mut self) {
        if let Some(api) = self.api
            && self.handle != 0
        {
            frame::discard(self.handle);
            (api.release_surface)(self.handle);
        }
        self.handle = 0;
        self.active = false;
        self.stale = [false; 2];
    }

    fn ready(&self) -> bool {
        self.api.is_some() && !self.lost && (self.active || self.backoff == 0)
    }
}

// Use f64 so an odd 24-bit code survives the round trip.
fn d24(z: f32) -> u32 {
    (f64::from(z) * 16777215. + 0.5) as u32
}

fn depth_func(func: u32) -> Option<u32> {
    (0x200..=0x207).contains(&func).then(|| func - 0x200)
}

fn factor(gl: u32) -> Option<u32> {
    Some(match gl {
        0 => f::ZERO,
        1 => f::ONE,
        0x300 => f::SRC_COLOR,
        0x301 => f::INV_SRC_COLOR,
        0x302 => f::SRC_ALPHA,
        0x303 => f::INV_SRC_ALPHA,
        0x304 => f::DST_ALPHA,
        0x305 => f::INV_DST_ALPHA,
        0x306 => f::DST_COLOR,
        0x307 => f::INV_DST_COLOR,
        0x308 => f::SRC_ALPHA_SATURATE,
        0x8001 => f::CONST_COLOR,
        0x8002 => f::INV_CONST_COLOR,
        0x8003 => f::CONST_ALPHA,
        0x8004 => f::INV_CONST_ALPHA,
        _ => return None,
    })
}

fn equation(gl: u32) -> Option<u32> {
    Some(match gl {
        0x8006 => f::ADD,
        0x800a => f::SUBTRACT,
        0x800b => f::REVERSE_SUBTRACT,
        0x8007 => f::MIN,
        0x8008 => f::MAX,
        _ => return None,
    })
}

/// Clamped to [0, 1] with NaN as zero.
fn unit(v: f32) -> f32 {
    if v >= 1. {
        1.
    } else if v > 0. {
        v
    } else {
        0.
    }
}

/// Red, green and blue write enables from a 0xAARRGGBB byte mask.
/// The window has no alpha plane, so device alpha stays opaque.
fn rgb_mask(write: u32) -> u32 {
    u32::from(write & 0xff0000 != 0)
        | u32::from(write & 0xff00 != 0) << 1
        | u32::from(write & 0xff != 0) << 2
}

/// RGBA8 with red in the low byte.
fn color_word(rgba: Rgba) -> u32 {
    let [a, r, g, b] = pack_rgba(rgba).to_be_bytes();
    u32::from_le_bytes([r, g, b, a])
}

/// Lower a conventional light map to the same pair of reads used by the
/// programmable path. A single higher unit is also a valid first stage.
/// The packed STRQ field has no space for two projective denominators.
fn fixed_textures(c: &Context, tri: &[Vertex; 3], source: Vertex) -> Option<Shaded> {
    let colors = tri.map(|v| {
        let v = if c.flat { source } else { v };
        [v.rgb[0], v.rgb[1], v.rgb[2], v.alpha].map(unit)
    });
    let coords = |i| {
        tri.iter().all(|v| v.coordinate(i)[3] == 1.).then(|| {
            (
                crate::texture::TextureUnit::ordinary(i, c.textures.fixed_line(i)),
                tri.map(|v| {
                    let [s, t, _, _] = v.coordinate(i);
                    [s, t]
                }),
            )
        })
    };
    let mut draw = Shaded {
        combine: f::COMBINE_COLOR,
        texture: None,
        second: None,
        colors,
        factor: None,
        keep: None,
    };
    let mut stages = c.textures.stages();
    let Some((i, first)) = stages.next() else {
        return Some(draw);
    };
    draw.combine = first.device_combine()?;
    if draw.combine != f::COMBINE_COLOR {
        draw.texture = Some(coords(i)?);
    }
    if let Some((j, second)) = stages.next() {
        if stages.next().is_some() || !first.normalized_texels() {
            return None;
        }
        let pair = second.device_pair_op()?;
        // REPLACE on a base format without alpha preserves primary alpha.
        // Its expanded samples (including the border) have alpha one.
        let tint = match draw.combine {
            f::COMBINE_REPLACE => false,
            f::COMBINE_REPLACE_RGB => {
                for color in &mut draw.colors {
                    color[..3].fill(1.);
                }
                colors.iter().any(|c| c[3] != 1.)
            }
            f::COMBINE_MODULATE => colors != [[1.; 4]; 3],
            _ => return None,
        };
        draw.combine = match (pair, tint) {
            (f::COMBINE_TEXTURE_MUL, true) => f::COMBINE_MODULATE_TEXTURE,
            (_, true) => return None,
            (_, false) => pair,
        };
        draw.second = Some(coords(j)?);
    }
    Some(draw)
}

fn program(c: &Context, tri: &[Vertex; 3], slot: usize) -> Option<Special> {
    // Flat shading would select the provoking vertex's varyings. The
    // compatibility alpha test always uses output zero, even if unrouted.
    if c.flat || (slot != 0 && c.flags & ALPHA != 0) {
        return None;
    }
    // Top-down storage reverses the sign of front faces.
    let [a, b, d] = tri.map(|v| v.p);
    let area = (b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]);
    c.programs.active()?.specialize(
        (&c.textures, &c.buffers),
        tri,
        (area < 0.) == (c.state.front == 0x901),
        slot,
    )
}

impl Surface {
    /// Opt a window drawable into device rendering.
    pub fn enable_device(&mut self, api: &'static FrameApi) {
        if self.attachment.is_none() && self.device.api.is_none() {
            frame::install(api);
            self.device.api = Some(api);
        }
    }

    /// Whether the device currently holds this drawable's newest planes.
    pub fn device_active(&self) -> bool {
        self.device.active
    }

    fn device_lost(&mut self) -> bool {
        let d = &mut self.device;
        d.lost = true;
        d.active = false;
        d.stale = [false; 2];
        false
    }

    /// Resizing leaves the contents undefined. Drop the device planes.
    pub(super) fn device_resize(&mut self) {
        self.device.release();
    }

    /// Make the device authoritative, optionally from the CPU planes.
    fn device_promote(&mut self, upload: bool) -> bool {
        if self.device.active {
            return true;
        }
        let Some(api) = self.device.api.filter(|_| self.device.ready()) else {
            return false;
        };
        let size = [self.width, self.height];
        let max = f::MAX_SIDE as usize;
        if size.iter().any(|&n| n == 0 || n > max) {
            return false;
        }
        if self.device.handle != 0 && self.device.size != size {
            self.device.release();
        }
        if self.device.handle == 0 {
            let kind = if self.window_stencil {
                // Reserve the entire readback before giving the device
                // ownership. Offscreen draws can reuse this capacity.
                let scratch = &mut self.device.batch.depth;
                scratch.clear();
                if scratch.try_reserve_exact(self.depth.len() * 4).is_err() {
                    return false;
                }
                f::DepthFormat::Unorm24Stencil8
            } else {
                f::DepthFormat::Float32
            };
            match (api.create_surface)(size[0] as u32, size[1] as u32, kind) {
                Some(handle) if handle != 0 => {
                    self.device.handle = handle;
                    self.device.size = size;
                }
                _ => {
                    self.device_lost();
                    return false;
                }
            }
        }
        if upload {
            // Window pixels keep a zero top byte. The device stores
            // opaque alpha so destination-alpha blending sees one.
            for p in &mut self.pixels {
                *p |= 0xff000000;
            }
            let handle = self.device.handle;
            let depth = if self.window_stencil {
                // Window depth and device rows start at the top. Stencil
                // rows start at the bottom, as they do for attachments.
                let packed = &mut self.device.batch.depth;
                packed.clear();
                for (&z, &s) in self
                    .depth
                    .iter()
                    .zip(self.stencil.chunks_exact(self.width).rev().flatten())
                {
                    packed.extend_from_slice(&(d24(z) << 8 | u32::from(s)).to_le_bytes());
                }
                packed.as_slice()
            } else {
                bytes(&self.depth)
            };
            let ok = (api.write)(handle, f::COLOR, bytes(&self.pixels))
                && (api.write)(handle, f::DEPTH, depth);
            for p in &mut self.pixels {
                *p &= 0xffffff;
            }
            if !ok {
                self.device_lost();
                return false;
            }
        }
        self.device.active = true;
        self.device.stale = [false; 2];
        frame::count(|s| s.promotions += 1);
        true
    }

    /// Bring the requested planes back without giving up the device.
    /// On failure the caller must skip the read or copy that requested them.
    pub(crate) fn device_read(&mut self, [color, depth]: [bool; 2]) -> bool {
        let d = &self.device;
        if !d.active || !((color && d.stale[0]) || (depth && d.stale[1])) {
            return true;
        }
        let (Some(api), handle) = (d.api, d.handle) else {
            return self.device_lost();
        };
        if !frame::flush_device() {
            return self.device_lost();
        }
        if color && self.device.stale[0] {
            if !(api.read)(handle, f::COLOR, bytes_mut(&mut self.pixels)) {
                return self.device_lost();
            }
            for p in &mut self.pixels {
                *p &= 0xffffff;
            }
            self.device.stale[0] = false;
            frame::count(|s| s.reads += 1);
        }
        if depth && self.device.stale[1] {
            if self.window_stencil {
                let packed = &mut self.device.batch.depth;
                packed.resize(self.depth.len() * 4, 0);
                if !(api.read)(handle, f::DEPTH, packed) {
                    return self.device_lost();
                }
                let stencil = self.stencil.chunks_exact_mut(self.width).rev().flatten();
                for ((z, s), &word) in self
                    .depth
                    .iter_mut()
                    .zip(stencil)
                    .zip(packed.as_chunks::<4>().0)
                {
                    *z = (u32::from_le_bytes(word) >> 8) as f32 / 16777215.;
                    *s = word[0];
                }
            } else if !(api.read)(handle, f::DEPTH, bytes_mut(&mut self.depth)) {
                return self.device_lost();
            }
            self.device.stale[1] = false;
            frame::count(|s| s.reads += 1);
        }
        true
    }

    /// Return the drawable to the CPU before an operation the stream
    /// cannot express.
    pub(crate) fn device_demote(&mut self) -> bool {
        if !self.device.active {
            return true;
        }
        if !self.device_read([true, true]) {
            return false;
        }
        let d = &mut self.device;
        d.active = false;
        d.penalty = (d.penalty * 2).clamp(1, MAX_PENALTY);
        d.backoff = d.penalty;
        frame::count(|s| s.demotions += 1);
        true
    }

    /// Present the device color to `window` when the platform can, or
    /// bring it back for the caller to present. Call once per swap; true
    /// when the window already shows the frame.
    pub fn present_device(&mut self, window: u32) -> bool {
        let mut shown = false;
        if self.device.active {
            let d = &self.device;
            if let Some(api) = d.api.filter(|_| window != 0 && !d.indirect) {
                if !frame::flush_device() {
                    self.device_lost();
                } else {
                    match (api.present)(d.handle, window) {
                        Present::Shown => shown = true,
                        Present::Busy => {}
                        Present::Unsupported => self.device.indirect = true,
                    }
                }
            }
            if !shown {
                self.device_read([true, false]);
            }
            frame::count(|s| {
                s.presents += 1;
                s.direct += u64::from(shown);
            });
        }
        self.device.backoff = self.device.backoff.saturating_sub(1);
        shown
    }

    /// Flags, blend, alpha test, scissor and offset for a fixed-function
    /// draw or a specialized program, or None when the device cannot
    /// reproduce the CPU result.
    fn device_state(
        &self,
        api: &FrameApi,
        c: &Context,
        shaded: Option<&Shaded>,
        slot: Option<usize>,
    ) -> Option<StateWords> {
        if c.queries.samples_active() {
            return None;
        }
        let s = &c.state;
        let mut words = StateWords::default();
        // Keep missing destination channels at their expanded values.
        let write = slot.map_or(0, |i| {
            let mask = self
                .attachment
                .as_ref()
                .map_or(0xffffff, |a| a.colors[i].mask);
            s.color_mask[i] & mask
        });
        let mut flags = (rgb_mask(write) | u32::from(write >> 24 != 0) << 3) << f::COLOR_MASK_SHIFT;
        if c.flags & DEPTH != 0 && !self.depth.is_empty() {
            flags |= f::DEPTH_TEST | depth_func(s.depth_func)? << f::DEPTH_FUNC_SHIFT;
            if s.depth_mask {
                flags |= f::DEPTH_WRITE;
            }
        }
        if c.flags & STENCIL != 0 && !self.stencil.is_empty() {
            // Winding in the top-down surface is reversed relative to GL.
            let cw = usize::from(s.front == 0x901);
            for (slot, face) in [cw, 1 - cw].into_iter().enumerate() {
                let t = &s.stencil[face];
                let (func, reference, read) = t.func;
                let [Some(fail), Some(zfail), Some(pass)] = t.op.map(|op| match op {
                    0x1e00 => Some(0),
                    0 => Some(1),
                    0x1e01..=0x1e03 => Some(op - 0x1e01 + 2),
                    0x8507 | 0x8508 => Some(op - 0x8507 + 5),
                    0x150a => Some(7),
                    _ => None,
                }) else {
                    return None;
                };
                words[f::STENCIL_CW + slot] = f::stencil_face(
                    depth_func(func)?,
                    [fail, zfail, pass],
                    read as u8,
                    t.mask as u8,
                );
                words[f::STENCIL_REFS] |= (reference.clamp(0, 255) as u32) << (slot * 8);
            }
        }
        if c.flags & ALPHA != 0 {
            flags |= f::ALPHA_TEST | depth_func(s.alpha.0)? << f::ALPHA_FUNC_SHIFT;
            words[2] = unit(s.alpha.1).to_bits();
        }
        if let Some((func, reference)) = shaded.and_then(|s| s.keep) {
            // The fixed alpha test still applies to program output.
            if c.flags & ALPHA != 0 {
                return None;
            }
            flags |= f::ALPHA_TEST | func << f::ALPHA_FUNC_SHIFT;
            words[2] = reference.to_bits();
        }
        if let Some(slot) = slot.filter(|&i| s.blend_enabled[i]) {
            flags |= f::BLEND;
            let [sr, dr, sa, da] = [
                factor(s.blend[slot][0])?,
                factor(s.blend[slot][1])?,
                factor(s.blend[slot][2])?,
                factor(s.blend[slot][3])?,
            ];
            words[1] = sr
                | dr << 4
                | sa << 8
                | da << 12
                | equation(s.equation[slot][0])? << 16
                | equation(s.equation[slot][1])? << 19;
            for i in 0..4 {
                words[9 + i] = unit(s.blend_color[i]).to_bits();
            }
        }
        if c.flags & SCISSOR != 0 {
            flags |= f::SCISSOR;
            let [l, t, r, b] = self.bounds(c).map(|v| v as u32);
            words[3] = l | t << 16;
            words[4] = r | b << 16;
        }
        if c.flags & OFFSET != 0 {
            let [factor, units] = s.offset;
            if !factor.is_finite() || !units.is_finite() {
                return None;
            }
            flags |= f::OFFSET;
            words[5] = factor.to_bits();
            words[6] = units.to_bits();
        }
        if let Some(shaded) = shaded {
            if (shaded.factor.is_some() && !(api.color_product)())
                || (f::tinted_pair(shaded.combine) && !(api.tinted_pair)())
            {
                return None;
            }
            flags |= shaded.combine << f::COMBINE_SHIFT;
            if let Some((unit, _)) = shaded.texture {
                let first = c.textures.sampler_at(unit)?;
                let (handle, sampler) = if let Some((other, _)) = shaded.second {
                    let second = c.textures.sampler_at(other)?;
                    let ([a, b], sampler) = first.device_pair(&second, api)?;
                    words[f::SECOND_TEXTURE] = b;
                    (a, sampler)
                } else {
                    first.device_texture()?
                };
                words[7] = handle;
                sampler.write(&mut words);
            }
        } else if c.textures.fixed_mask() == 1
            && let Some(sampler) = c.textures.sampler()
        {
            let (handle, sampling, combine) = sampler.device_binding()?;
            flags |= combine << f::COMBINE_SHIFT;
            words[7] = handle;
            sampling.write(&mut words);
        }
        words[0] |= flags;
        Some(words)
    }

    pub(crate) fn float_lighting(&self) -> bool {
        !self.offscreen()
            && !self.list_pending()
            && self.device.ready()
            && self.device.api.is_some_and(|api| (api.float_lighting)())
    }

    fn device_position(&self, v: &Vertex) -> [f32; 4] {
        let w = 1. / v.p[3];
        let (sx, sy) = (2. / self.width as f32, 2. / self.height as f32);
        [
            (v.p[0] * sx - 1.) * w,
            (v.p[1] * sy - 1.) * w,
            (v.p[2] * 2. - 1.) * w,
            w,
        ]
    }

    /// The normal replaces RGBA until the vertex program runs. Flat
    /// lighting uses the provoking vertex's normal at every corner.
    pub(super) fn device_directional(
        &mut self,
        tri: &[Vertex; 3],
        c: &Context,
        source: Vertex,
        lights: &crate::lighting::Directional,
    ) -> bool {
        let Some(api) = self.device.api.filter(|_| self.device.ready()) else {
            return false;
        };
        let slot = c.state.draw.iter().position(|&mode| mode != 0);
        let Some(state) = self.device_state(api, c, None, slot) else {
            return false;
        };
        let mut words = [0; 3 * f::FLOAT_VERTEX_WORDS];
        for (v, dst) in tri
            .iter()
            .zip(words.chunks_exact_mut(f::FLOAT_VERTEX_WORDS))
        {
            let position = self.device_position(v);
            if !position.iter().chain(&v.uv).all(|x| x.is_finite()) {
                return false;
            }
            let n = if c.flat { source.rgb } else { v.rgb };
            dst[..4].copy_from_slice(&position.map(f32::to_bits));
            dst[4..7].copy_from_slice(&n.map(f32::to_bits));
            dst[8..].copy_from_slice(&v.uv.map(f32::to_bits));
        }
        if !self.device_promote(true) {
            return false;
        }
        if !frame::record_directional(self.device.handle, &state, lights, &[words]) {
            return self.device_lost();
        }
        self.device.stale = [true; 2];
        true
    }

    /// Clip coordinates for the full-surface viewport, color and STRQ.
    fn device_vertices(
        &self,
        tri: &[Vertex; 3],
        flat: bool,
        source: Vertex,
        shaded: Option<&Shaded>,
    ) -> Option<frame::Triangle> {
        let colors = match shaded {
            Some(s) => s.colors,
            None => tri.map(|v| {
                let c = if flat { source } else { v };
                [c.rgb[0], c.rgb[1], c.rgb[2], c.alpha].map(unit)
            }),
        };
        let mut out = frame::Triangle::new(colors)?;
        for (i, v) in tri.iter().enumerate() {
            let position = self.device_position(v);
            let strq = match shaded {
                Some(s) => match (s.factor, s.texture) {
                    (Some(factors), None) => factors[i],
                    (None, Some((_, st))) => {
                        let [u, v] = s.second.map_or([0., 1.], |(_, uv)| uv[i]);
                        [st[i][0], st[i][1], u, v]
                    }
                    (None, None) => [0., 0., 0., 1.],
                    _ => return None,
                },
                None => v.uv,
            };
            if !position.iter().chain(&strq).all(|x| x.is_finite()) {
                return None;
            }
            out.vertex(i, position, strq);
        }
        Some(out)
    }

    // A dense byte rectangle needs a single nearest-filtered image and
    // two triangles. Keep signed integer zoom exact. For nonintegral
    // endpoints use the explicit pixel-center rule in raster::pixels.
    fn pixel_packet(
        &self,
        c: &Context,
        size: [usize; 2],
        top_down: bool,
    ) -> Option<(StateWords, [frame::Triangle; 2])> {
        if self.offscreen()
            || !self.device.ready()
            || c.zoom.contains(&0.)
            || c.programs.active().is_some()
            || c.textures.fixed_mask() != 0
            || c.flags & crate::legacy::FOG != 0
            || size.iter().any(|&v| v > f::MAX_SIDE as usize)
        {
            return None;
        }
        let [x, y, z, _] = c.raster.vertex.p;
        let [zx, zy] = c.zoom;
        let right = x + zx * size[0] as f32;
        let top = y + zy * size[1] as f32;
        if ![x, y, zx, zy, right, top]
            .iter()
            .all(|&a| a.abs() <= f::MAX_SIDE as f32 && a == a as i32 as f32)
        {
            return None;
        }
        let slot = c.state.draw.iter().position(|&mode| mode != 0);
        let mut state = self.device_state(self.device.api?, c, None, slot)?;
        let corner = |x, y, u, t| Vertex {
            p: [x, self.height as f32 - y, z, 1.],
            rgb: [1.; 3],
            alpha: 1.,
            uv: [u, t, 0., 1.],
            ..Default::default()
        };
        // User pixel arrays start at the bottom. A surface copy keeps
        // device row order, including for negative pixel zoom.
        let (t0, t1) = if top_down { (1., 0.) } else { (0., 1.) };
        let a = corner(x, y, 0., t0);
        let mut b = corner(right, y, 1., t0);
        let end = corner(right, top, 1., t1);
        let mut d = corner(x, top, 0., t1);
        if (zx * zy > 0.) != (c.state.front == 0x901) {
            core::mem::swap(&mut b, &mut d);
        }
        let first = self.device_vertices(&[a, b, end], false, a, None)?;
        let second = self.device_vertices(&[a, end, d], false, a, None)?;
        state[0] |= f::COMBINE_REPLACE << f::COMBINE_SHIFT;
        state[8] = f::WRAP_EDGE | (f::WRAP_EDGE << 2);
        Some((state, [first, second]))
    }

    fn record_pixels(
        &mut self,
        mut state: StateWords,
        triangles: &[frame::Triangle],
        handle: u32,
    ) -> bool {
        state[7] = handle;
        if !frame::record_triangles(self.device.handle, &state, triangles) {
            return self.device_lost();
        }
        self.device.stale = [true; 2];
        true
    }

    pub(super) fn device_pixels(
        &mut self,
        c: &Context,
        size: [usize; 2],
        data: &[[u8; 4]],
        texture: &mut Option<frame::DeviceTexture>,
    ) -> bool {
        let Some((state, triangles)) = self.pixel_packet(c, size, false) else {
            return false;
        };
        if texture.is_none() {
            *texture = frame::create_texture(size, &[data], false);
        }
        let Some(image) = texture else {
            return false;
        };
        self.device_promote(true) && self.record_pixels(state, &triangles, image.handle)
    }

    /// The current window is both source and destination. Finish earlier
    /// writes first and keep the independent view until its draw is submitted.
    pub(crate) fn device_copy_pixels(
        &mut self,
        c: &Context,
        origin: [i32; 2],
        size: [usize; 2],
    ) -> Result<bool, ()> {
        let Some((state, triangles)) = self.pixel_packet(c, size, true) else {
            return Ok(false);
        };
        let Some((_, frame::WindowSource::Snapshot(image))) =
            self.window_source(origin, size, false)?
        else {
            return Ok(false);
        };
        self.record_pixels(state, &triangles, image.handle)
            .then_some(true)
            .ok_or(())
    }

    /// The caller has selected the default framebuffer's color buffer.
    pub(crate) fn window_source(
        &mut self,
        [x, y]: [i32; 2],
        [w, h]: [usize; 2],
        distinct_target: bool,
    ) -> Result<Option<(&'static FrameApi, frame::WindowSource)>, ()> {
        if !self.device.active
            || x < 0
            || y < 0
            || w == 0
            || h == 0
            || x as usize + w > self.width
            || y as usize + h > self.height
        {
            return Ok(None);
        }
        let top = self.height - y as usize - h;
        let rect = [x as u32, top as u32, w as u32, h as u32];
        let api = self.device.api.ok_or(())?;
        if distinct_target && (api.surface_sampling)() {
            return Ok(Some((
                api,
                frame::WindowSource::Surface {
                    handle: self.device.handle,
                    rect,
                    extent: [self.width as u32, self.height as u32],
                },
            )));
        }
        let source = frame::snapshot(api, self.device.handle, rect).inspect_err(|_| {
            frame::count(|s| s.failed = true);
            self.device_lost();
        })?;
        Ok(source.map(|texture| (api, frame::WindowSource::Snapshot(texture))))
    }

    /// Fetch packed colors and optionally clip coordinates from immutable
    /// compute results. Only inline positions need CPU projection.
    pub(crate) fn stream_triangles(
        &mut self,
        c: &Context,
        stream: &crate::stream::Stream,
        first: u32,
        count: usize,
        positions: Option<crate::stream::PositionStream<'_>>,
        vertex: impl Fn(usize) -> Option<[f32; 4]>,
    ) -> bool {
        if self.offscreen()
            || self.list_pending()
            || !self.device.ready()
            || c.viewport != [0, 0, self.width as i32, self.height as i32]
        {
            return false;
        }
        let Some(api) = self.device.api else {
            return false;
        };
        let slot = c.state.draw.iter().position(|&mode| mode != 0);
        let Some(state) = self.device_state(api, c, None, slot) else {
            return false;
        };
        let payload = frame::state_payload(&state);
        let header = 1 + payload.len();
        let mut packet = alloc::vec::Vec::new();
        let inline = if positions.is_none() { count } else { 0 };
        if packet.try_reserve_exact(header + inline * 4).is_err() {
            return false;
        }
        packet.push(f::STATE | ((payload.len() as u32) << 8));
        packet.extend_from_slice(payload);
        for i in 0..inline {
            let Some([x, y, z, w]) = vertex(i) else {
                return false;
            };
            if w != 1. || ![x, y, z].iter().all(|v| (-1.0..=1.0).contains(v)) {
                return false;
            }
            packet.extend([x, -y, z, w].map(f32::to_bits));
        }
        if !self.device_promote(true) || !frame::flush_device() {
            return false;
        }
        let submitted = match positions {
            Some(p) => stream.draw_resident(self.device.handle, first, count as u32, &packet, p),
            None => stream.draw(self.device.handle, first, header, &packet),
        };
        if !submitted {
            return false;
        }
        self.device.stale = [true; 2];
        frame::count(|s| {
            s.triangles += count as u64 / 3;
            s.submits += 1;
        });
        true
    }

    /// Record a projected filled triangle. False leaves it to the CPU.
    pub(super) fn device_triangle(
        &mut self,
        tri: &[Vertex; 3],
        c: &Context,
        source: Vertex,
    ) -> bool {
        if self.offscreen() {
            return self.queue_attachment(tri, c, source);
        }
        let Some(api) = self.device.api.filter(|_| self.device.ready()) else {
            return false;
        };
        let slot = c.state.draw.iter().position(|&mode| mode != 0);
        let shaded = if c.programs.active().is_some() {
            match program(c, tri, slot.unwrap_or(0)) {
                Some(Special::Discard) => return true,
                Some(Special::Draw(shaded)) => Some(shaded),
                None => {
                    self.device_demote();
                    return false;
                }
            }
        } else if c.textures.fixed_mask() > 1 {
            let Some(draw) = fixed_textures(c, tri, source) else {
                self.device_demote();
                return false;
            };
            Some(draw)
        } else {
            None
        };
        let Some(state) = self.device_state(api, c, shaded.as_ref(), slot) else {
            self.device_demote();
            return false;
        };
        let Some(triangle) = self.device_vertices(tri, c.flat, source, shaded.as_ref()) else {
            self.device_demote();
            return false;
        };
        if !self.device_promote(true) {
            return false;
        }
        if !frame::record_triangle(self.device.handle, &state, &triangle) {
            self.device_lost();
            return false;
        }
        self.device.stale = [true; 2];
        true
    }

    /// Clear on the device. False leaves the clear to the CPU.
    pub(super) fn device_clear(
        &mut self,
        c: &Context,
        mask: u32,
        only: Option<usize>,
        color: Rgba,
        depth: f32,
        stencil: i32,
    ) -> bool {
        // With a list transport, an idle device waits for a triangle that
        // neither lists nor the device would otherwise draw.
        if !self.device.ready() || (!self.device.active && self.has_list_renderer()) {
            return false;
        }
        let s = &c.state;
        let write = s
            .draw
            .iter()
            .position(|&mode| mode != 0)
            .filter(|&i| only.is_none_or(|slot| slot == i))
            .map_or(0, |i| s.color_mask[i] & 0xffffff);
        let stencil_mask = if self.window_stencil && mask & 0x400 != 0 {
            s.stencil[0].mask as u8
        } else {
            0
        };
        let stencil = u32::from(stencil as u8);
        let planes = [
            mask & 0x4000 != 0 && write != 0,
            mask & 0x100 != 0 && s.depth_mask,
            stencil_mask != 0,
        ];
        let [l, t, r, b] = self.bounds(c);
        if planes == [false; 3] || l >= r || t >= b {
            return true;
        }
        let whole = [l, t, r, b] == [0, 0, self.width, self.height];
        let depth = self.depth_value(unit(depth));
        let full = whole
            && (!planes[0] || write == 0xffffff)
            && (!planes[2] || stencil_mask == 255)
            && !(self.window_stencil && planes[1] && frame::draw_d24_clear(d24(depth)));
        // A full clear of all the planes replaces everything the CPU holds.
        if !self.device_promote(!(full && planes == [true, true, self.window_stencil])) {
            return false;
        }
        // Quantize as the CPU does, so both paths store the same bytes.
        let color = color.map(|v| (unit(v) * 255. + 0.5) as u8 as f32 / 255.);
        let handle = self.device.handle;
        let ok = if full {
            let buffers = u32::from(planes[0])
                | u32::from(planes[1]) << 1
                | if planes[2] { 4 | stencil << 8 } else { 0 };
            frame::clear(
                handle,
                buffers,
                [color[0], color[1], color[2], 1.],
                depth.into(),
            )
        } else {
            let mut state = StateWords::default();
            state[0] = f::SCISSOR
                | if planes[0] {
                    rgb_mask(write) << f::COLOR_MASK_SHIFT
                } else {
                    0
                }
                | if planes[1] {
                    f::DEPTH_TEST | f::DEPTH_WRITE | 7 << f::DEPTH_FUNC_SHIFT
                } else {
                    0
                };
            if planes[2] {
                // ALWAYS and REPLACE for both faces. Clear obeys the front
                // write mask regardless of the current stencil test.
                let face = f::stencil_face(7, [0, 0, 2], 255, stencil_mask);
                state[f::STENCIL_CW] = face;
                state[f::STENCIL_CCW] = face;
                state[f::STENCIL_REFS] = stencil | stencil << 8;
            }
            state[3] = l as u32 | (t as u32) << 16;
            state[4] = r as u32 | (b as u32) << 16;
            let z = (2. * depth - 1.).to_bits();
            let rgba = color_word(color);
            let corner = |x: f32, y: f32| {
                [
                    x.to_bits(),
                    y.to_bits(),
                    z,
                    1f32.to_bits(),
                    rgba,
                    0,
                    0,
                    0,
                    0,
                ]
            };
            let [a, b, c, d] = [
                corner(-1., -1.),
                corner(1., -1.),
                corner(1., 1.),
                corner(-1., 1.),
            ];
            let mut quad = [[0; TRIANGLE]; 2];
            for (words, corners) in quad.iter_mut().zip([[a, b, c], [a, c, d]]) {
                for (dst, v) in words.chunks_exact_mut(f::VERTEX_WORDS).zip(corners) {
                    dst.copy_from_slice(&v);
                }
            }
            frame::record(handle, &state, &quad)
        };
        if !ok {
            self.device_lost();
            return false;
        }
        self.device.stale[0] |= planes[0];
        self.device.stale[1] |= planes[1] || planes[2];
        true
    }
}
