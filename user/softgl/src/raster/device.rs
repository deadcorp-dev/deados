//! Device rendering for one window drawable. Filled fixed-function
//! triangles, program triangles the specializer reduces to a fixed
//! combine, and clears go to the frame stream once the device holds the
//! newest color and depth. Everything else first brings both planes back
//! to the CPU, then waits a growing number of presents before promoting.
use super::{Surface, Vertex, pack_rgba};
use crate::frame::{self, FrameApi, Present, StateWords, TRIANGLE, bytes, bytes_mut};
use crate::shader::{Shaded, Special};
use crate::{Context, DEPTH, state::*, texture::Rgba};
use deados_abi::graphics::frame as f;

/// Presents to stay on the CPU after a demotion, doubled each time.
const MAX_PENALTY: u32 = 256;

#[derive(Default)]
pub(super) struct Device {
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

    fn device_lost(&mut self) {
        let d = &mut self.device;
        d.lost = true;
        d.active = false;
        d.stale = [false; 2];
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
            match (api.create_surface)(size[0] as u32, size[1] as u32) {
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
            let ok = (api.write)(handle, f::COLOR, bytes(&self.pixels))
                && (api.write)(handle, f::DEPTH, bytes(&self.depth));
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
    pub(crate) fn device_read(&mut self, [color, depth]: [bool; 2]) {
        let d = &self.device;
        if !d.active || !((color && d.stale[0]) || (depth && d.stale[1])) {
            return;
        }
        let (Some(api), handle) = (d.api, d.handle) else {
            return;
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
            if !(api.read)(handle, f::DEPTH, bytes_mut(&mut self.depth)) {
                return self.device_lost();
            }
            self.device.stale[1] = false;
            frame::count(|s| s.reads += 1);
        }
    }

    /// Return the drawable to the CPU before an operation the stream
    /// cannot express.
    pub(crate) fn device_demote(&mut self) {
        if !self.device.active {
            return;
        }
        self.device_read([true, true]);
        let d = &mut self.device;
        if d.active {
            d.active = false;
            d.penalty = (d.penalty * 2).clamp(1, MAX_PENALTY);
            d.backoff = d.penalty;
            frame::count(|s| s.demotions += 1);
        }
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
    fn device_state(&self, c: &Context, shaded: Option<&Shaded>) -> Option<StateWords> {
        if c.programs.active().is_some() != shaded.is_some() || c.queries.samples_active() {
            return None;
        }
        let s = &c.state;
        let mut words = [0; f::STATE_WORDS];
        let slot = s.draw.iter().position(|&mode| mode != 0);
        let mut flags = rgb_mask(slot.map_or(0, |i| s.color_mask[i])) << f::COLOR_MASK_SHIFT;
        if c.flags & DEPTH != 0 {
            flags |= f::DEPTH_TEST | depth_func(s.depth_func)? << f::DEPTH_FUNC_SHIFT;
            if s.depth_mask {
                flags |= f::DEPTH_WRITE;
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
        if slot.is_some_and(|i| s.blend_enabled[i]) {
            flags |= f::BLEND;
            let [sr, dr, sa, da] = [
                factor(s.blend[0])?,
                factor(s.blend[1])?,
                factor(s.blend[2])?,
                factor(s.blend[3])?,
            ];
            words[1] = sr
                | dr << 4
                | sa << 8
                | da << 12
                | equation(s.equation[0])? << 16
                | equation(s.equation[1])? << 19;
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
            if let Some((unit, _)) = shaded.texture {
                let (handle, word) = c.textures.sampler_at(unit)?.device_texture()?;
                flags |= shaded.combine << f::COMBINE_SHIFT;
                words[7] = handle;
                words[8] = word;
            }
        } else if c.flags & TEXTURE != 0
            && let Some(sampler) = c.textures.sampler()
        {
            let (handle, word, combine) = sampler.device_binding()?;
            flags |= combine << f::COMBINE_SHIFT;
            words[7] = handle;
            words[8] = word;
        }
        words[0] = flags;
        Some(words)
    }

    /// Clip coordinates for the full-surface viewport, color and STRQ.
    fn device_vertices(
        &self,
        tri: &[Vertex; 3],
        flat: bool,
        source: Vertex,
        shaded: Option<&Shaded>,
    ) -> Option<[u32; TRIANGLE]> {
        let (sx, sy) = (2. / self.width as f32, 2. / self.height as f32);
        let mut out = [0; TRIANGLE];
        for (i, (v, words)) in tri
            .iter()
            .zip(out.chunks_exact_mut(f::VERTEX_WORDS))
            .enumerate()
        {
            let w = 1. / v.p[3];
            let position = [
                (v.p[0] * sx - 1.) * w,
                (v.p[1] * sy - 1.) * w,
                (v.p[2] * 2. - 1.) * w,
                w,
            ];
            let (color, strq) = match shaded {
                Some(s) => (
                    s.colors[i],
                    s.texture
                        .map_or([0., 0., 0., 1.], |(_, st)| [st[i][0], st[i][1], 0., 1.]),
                ),
                None => {
                    let c = if flat { source } else { *v };
                    ([c.rgb[0], c.rgb[1], c.rgb[2], c.alpha], v.uv)
                }
            };
            if !position.iter().chain(&strq).all(|x| x.is_finite()) {
                return None;
            }
            for (dst, x) in words.iter_mut().zip(position) {
                *dst = x.to_bits();
            }
            words[4] = color_word(color);
            for (dst, x) in words[5..].iter_mut().zip(strq) {
                *dst = x.to_bits();
            }
        }
        Some(out)
    }

    /// Record a projected filled triangle. False leaves it to the CPU.
    pub(super) fn device_triangle(
        &mut self,
        tri: &[Vertex; 3],
        c: &Context,
        source: Vertex,
    ) -> bool {
        if !self.device.ready() {
            return false;
        }
        let shaded = match c.programs.active() {
            // Flat shading would select the provoking vertex's varyings.
            Some(exe) if !c.flat => {
                // RGB storage is top down, reversing the sign of front faces.
                let [a, b, d] = tri.map(|v| v.p);
                let area = (b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]);
                let front = (area < 0.) == (c.state.front == 0x901);
                match exe.specialize(tri, front) {
                    Some(Special::Discard) => return true,
                    Some(Special::Draw(shaded)) => Some(shaded),
                    None => {
                        self.device_demote();
                        return false;
                    }
                }
            }
            _ => None,
        };
        let Some(state) = self.device_state(c, shaded.as_ref()) else {
            self.device_demote();
            return false;
        };
        if !self.device_promote(true) {
            return false;
        }
        // The CPU path also drops triangles without a finite area.
        let Some(words) = self.device_vertices(tri, c.flat, source, shaded.as_ref()) else {
            return true;
        };
        if !frame::record(self.device.handle, &state, &[words]) {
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
        let planes = [
            mask & 0x4000 != 0 && write != 0,
            mask & 0x100 != 0 && s.depth_mask,
        ];
        let [l, t, r, b] = self.bounds(c);
        if planes == [false; 2] || l >= r || t >= b {
            return true;
        }
        let whole = [l, t, r, b] == [0, 0, self.width, self.height];
        let full = whole && (!planes[0] || write == 0xffffff);
        // A full clear of both planes replaces everything the CPU holds.
        if !self.device_promote(!(full && planes == [true; 2])) {
            return false;
        }
        // Quantize as the CPU does, so both paths store the same bytes.
        let color = color.map(|v| (unit(v) * 255. + 0.5) as u8 as f32 / 255.);
        let depth = unit(depth);
        let handle = self.device.handle;
        let ok = if full {
            let buffers = u32::from(planes[0]) | u32::from(planes[1]) << 1;
            frame::clear(
                handle,
                buffers,
                [color[0], color[1], color[2], 1.],
                depth.into(),
            )
        } else {
            let mut state = [0; f::STATE_WORDS];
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
        for (stale, written) in self.device.stale.iter_mut().zip(planes) {
            *stale |= written;
        }
        true
    }
}
