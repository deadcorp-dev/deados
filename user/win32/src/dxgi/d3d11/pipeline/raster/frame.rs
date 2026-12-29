//! Ordered draws need the destination color and depth of every fragment.
//! Keep the CPU planes intact until a complete device readback succeeds.
use super::*;
use crate::graphics_api::frame::{self, API};
use alloc::vec::Vec;
use deados_abi::graphics::frame as f;
use deados_softgl::{
    Present,
    frames::{Triangle, TriangleBatch},
};

impl DepthStateDesc {
    pub(super) fn frame_stencil(
        &self,
        stream: &mut [u32],
        front_ccw: bool,
        reference: u8,
    ) -> Option<()> {
        let face = |ops| frame::stencil_face(ops, self.read_mask, self.write_mask);
        let faces = [face(self.front)?, face(self.back)?];
        let cw = usize::from(front_ccw);
        stream[1 + f::STENCIL_CW] = faces[cw];
        stream[1 + f::STENCIL_CCW] = faces[1 - cw];
        stream[1 + f::STENCIL_REFS] = u32::from(reference) * 0x101;
        Some(())
    }
}

impl TargetBlend {
    pub(super) const REPLACE: Self = Self {
        enable: 0,
        src: 2,
        dst: 1,
        op: 1,
        src_alpha: 2,
        dst_alpha: 1,
        alpha_op: 1,
        mask: 15,
    };

    pub(super) fn frame_state(
        &self,
        stream: &mut [u32],
        factor: Vector,
        depth: Option<(u32, bool)>,
        r: crate::Rect,
    ) -> Option<()> {
        let b = self;
        stream[1] = f::SCISSOR | u32::from(b.mask) << f::COLOR_MASK_SHIFT;
        stream[4] = r.left as u32 | (r.top as u32) << 16;
        stream[5] = r.right as u32 | (r.bottom as u32) << 16;
        if let Some((function, write)) = depth {
            stream[1] |= f::DEPTH_TEST | (function - 1) << f::DEPTH_FUNC_SHIFT;
            if write {
                stream[1] |= f::DEPTH_WRITE;
            }
        }
        if b.enable != 0 {
            if !factor.iter().all(|v| (0.0..=1.0).contains(v)) {
                return None;
            }
            let code = |n: u32, alpha| match (n, alpha) {
                (14, false) => f::CONST_COLOR,
                (15, false) => f::INV_CONST_COLOR,
                (14, true) => f::CONST_ALPHA,
                (15, true) => f::INV_CONST_ALPHA,
                _ => n - 1,
            };
            stream[1] |= f::BLEND;
            stream[2] = code(b.src, false)
                | code(b.dst, false) << 4
                | code(b.src_alpha, true) << 8
                | code(b.dst_alpha, true) << 12
                | (b.op - 1) << 16
                | (b.alpha_op - 1) << 19;
            stream[10..14].copy_from_slice(&factor.map(|c| c.abs().to_bits()));
        }
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Stats {
    submits: u64,
    triangles: u64,
    depth: u64,
    reads: u64,
    direct: u64,
    pub(super) replays: u64,
    pub(super) textures: u64,
    pub(super) levels: u64,
    sampled: u64,
    pub(super) copies: u64,
}

impl Drop for Stats {
    fn drop(&mut self) {
        use core::fmt::Write;
        if self.submits == 0 {
            return;
        }
        let mut line = alloc::string::String::new();
        if line.try_reserve(320).is_err()
            || write!(
                &mut line,
                "Direct3D ordered submits={} triangles={} depth={} reads={} direct={} replays={}",
                self.submits, self.triangles, self.depth, self.reads, self.direct, self.replays,
            )
            .is_err()
        {
            return;
        }
        if self.textures != 0
            && write!(
                &mut line,
                " textures={} levels={} sampled={}",
                self.textures, self.levels, self.sampled
            )
            .is_err()
        {
            return;
        }
        if self.copies != 0 && write!(&mut line, " copies={}", self.copies).is_err() {
            return;
        }
        line.push('\0');
        unsafe { crate::OutputDebugStringA(line.as_ptr()) }
    }
}

pub(super) const HEADER: usize = f::MAX_STATE_WORDS + 1;

/// Finish the state before appending triangle commands. Keep the
/// original wire length unless the pair needs limits or a second border.
pub(super) fn finish_state(stream: &mut Vec<u32>) {
    debug_assert_eq!(stream.len(), HEADER);
    let words = f::state_words(stream[1], stream[1 + f::PAIR_LIMITS]);
    stream.truncate(1 + words);
    stream[0] = f::STATE | (words as u32) << 8;
}

pub(super) enum Positions<'a> {
    Inline(&'a [u32]),
    Resident(deados_softgl::stream::PositionStream<'a>, u32, [u32; 2]),
}

pub(super) struct Initial {
    pub(super) recycled: Option<Surface>,
    pub(super) solid: Option<u32>,
}

pub(super) struct Frame {
    pub(super) color: Surface,
    depth_bytes: usize,
    packed_stencil: bool,
    scale: [f32; 2],
    pub(super) binding: Option<texture::Bindings>,
    output: Option<usize>,
    stream: Vec<u32>,
    batch: TriangleBatch,
    failed: bool,
}

/// A frame can give up its color surface after its last draw. A copy
/// chain owns that same allocation until a CPU reader needs the pixels.
pub(in crate::dxgi::d3d11) struct Surface(u32);

impl Drop for Surface {
    fn drop(&mut self) {
        (API.release_surface)(self.0);
    }
}

impl Surface {
    pub(super) fn view(&self) -> u32 {
        f::SURFACE_VIEW | self.0
    }

    pub(super) fn new(w: u32, h: u32, kind: f::DepthFormat) -> Option<Self> {
        (API.create_surface)(w, h, kind).map(Self)
    }

    fn clear(&self, format: Color8, pixel: u32) -> bool {
        let mut bytes = pixel.to_le_bytes();
        if format == Color8::Bgra {
            bytes.swap(0, 2);
        }
        let [r, g, b, a] = bytes.map(|b| (b as f32 / 255.).to_bits());
        (API.submit)(self.0, &[f::CLEAR | (7 << 8), 1, r, g, b, a, 0, 0])
    }

    pub(super) fn upload(&self, format: Color8, pixels: &[u32], staging: &mut [u32]) -> bool {
        let bgra = if format == Color8::Bgra {
            pixels
        } else {
            let count = staging.len();
            for (dst, [r, g, b, a]) in staging.iter_mut().zip(format.texels(pixels, count)) {
                *dst = u32::from_le_bytes([b, g, r, a]);
            }
            staging
        };
        (API.write)(self.0, f::COLOR, bytes(bgra))
    }

    pub(super) fn copy(&self, from: &Self, rect: [u32; 4], [x, y]: [u32; 2]) -> Option<bool> {
        frame::copy_color(from.0, rect, [self.0, x, y])
    }

    pub(super) fn present(&self, window: u32, stats: &mut Stats) -> bool {
        if matches!((API.present)(self.0, window), Present::Shown) {
            stats.direct += 1;
            return true;
        }
        false
    }

    pub(super) fn read(&self, color: &mut [u32], stats: &mut Stats) -> bool {
        if !(API.read)(self.0, f::COLOR, bytes_mut(color)) {
            return false;
        }
        stats.reads += 1;
        true
    }
}

fn bytes(words: &[u32]) -> &[u8] {
    // All four bytes of each initialized word are data.
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), size_of_val(words)) }
}

fn bytes_mut(words: &mut [u32]) -> &mut [u8] {
    // A transfer writes the entire slice. Any resulting bit pattern is a u32.
    unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), size_of_val(words)) }
}

impl Frame {
    pub(super) fn new(
        r: &Raster<'_>,
        output: Option<usize>,
        planes: &mut Vec<u32>,
        image: &mut [Option<texture::Image>; 2],
        stats: &mut Stats,
        surface_view: Option<u32>,
        initial: Option<Initial>,
    ) -> Option<Self> {
        let slot = output.unwrap_or(0);
        let mut blend = r
            .output
            .blend(slot)
            .copied()
            .unwrap_or(TargetBlend::REPLACE);
        let (desc, pixels) = r.targets[slot].as_ref()?;
        let (w, h) = (desc.width, desc.height);
        let count = w as usize * h as usize;
        let vp = r.viewport;
        let scissor = r.scissor;
        let format = Color8::view(desc.format)?;
        if pixels.len() != desc.words()
            || w > f::MAX_SIDE
            || h > f::MAX_SIDE
            || r.active_targets & (1 << slot) == 0
            || r.rules.wireframe()
            || r.rules.depth_clip == 0
            || vp.x < 0.
            || vp.y < 0.
            || vp.x + vp.width > w as f32
            || vp.y + vp.height > h as f32
            || scissor.left >= scissor.right
            || scissor.top >= scissor.bottom
            || r.ps?.pixel_position.is_some()
            || !frame::available()
        {
            return None;
        }
        let ps = r.ps?;
        let (texture, product) = if ps.textures == 0 {
            let (_, factor) = ps.frame_colors(output, &[ZERO; 3], &r.pc)?;
            if factor.is_some() && !frame::color_product() {
                return None;
            }
            (None, factor.is_some())
        } else if output.is_none() {
            (Some(ps.texture_draw(&[ZERO; 3], &r.pc)?), false)
        } else {
            return None;
        };
        let state = r.output.depth;
        let kind = match &r.depth {
            Some((D16, _)) => f::DepthFormat::Unorm16,
            Some((D24S8, _)) => f::DepthFormat::Unorm24Stencil8,
            None | Some((D32, _)) => f::DepthFormat::Float32,
            _ => return None,
        };
        let stencil = state.filter(|s| s.stencil != 0 && kind == f::DepthFormat::Unorm24Stencil8);
        let depth_bytes = count * kind.bytes() as usize;
        let depth = match &r.depth {
            None => None,
            Some((_, z))
                if z.len() == depth_bytes.div_ceil(4)
                    && (stencil.is_some() || state.is_none_or(|s| s.stencil == 0)) =>
            {
                if state.is_some_and(|s| s.enable == 0) {
                    None
                } else {
                    if r.rules.bias != 0 || r.rules.slope != 0. {
                        return None;
                    }
                    Some((
                        state.map_or(2, |s| s.function),
                        state.is_none_or(|s| s.write != 0),
                    ))
                }
            }
            _ => return None,
        };
        let mut stream = Vec::new();
        stream.try_reserve(HEADER).ok()?;
        stream.resize(HEADER, 0);
        // Keep absent channels at their expanded values between draws.
        // In particular DEST_ALPHA sees one for R8 and R8G8 targets.
        blend.mask &= format.mask();
        blend.frame_state(&mut stream, r.output.factor, depth, scissor)?;
        if let Some(s) = stencil {
            s.frame_stencil(&mut stream, r.rules.ccw != 0, r.output.stencil_ref as u8)?;
        }
        if product {
            stream[1] |= f::COMBINE_PRODUCT << f::COMBINE_SHIFT;
        }
        let binding = if let Some(draw) = texture {
            if f::tinted_pair(draw.combine()) && !frame::tinted_pair() {
                return None;
            }
            let source = r.textures[draw.slot]?;
            stream[1] |= draw.combine() << f::COMBINE_SHIFT;
            let mut sampling = texture::sampler(
                r.samplers[draw.sampler]?,
                source.desc.mips,
                source.desc.format,
            )?;
            if let Some(other) = &draw.second {
                let b = r.textures[other.slot]?;
                let other_sampling =
                    texture::sampler(r.samplers[other.sampler]?, b.desc.mips, b.desc.format)?;
                sampling = sampling.pair(other_sampling, &frame::API)?;
                if other.slot != draw.slot {
                    stream[1 + f::SECOND_TEXTURE] = texture::Image::bind(&mut image[1], b, stats)?;
                }
            }
            sampling.write((&mut stream[1..]).try_into().ok()?);
            stream[8] = match surface_view {
                Some(handle) => handle,
                None => texture::Image::bind(&mut image[0], source, stats)?,
            };
            if draw.second.as_ref().is_some_and(|s| s.slot == draw.slot) {
                stream[1 + f::SECOND_TEXTURE] = stream[8];
            }
            Some(draw.bindings())
        } else {
            None
        };
        finish_state(&mut stream);
        let upload_depth = depth.is_some() || stencil.is_some();
        let packed_stencil = upload_depth && kind == f::DepthFormat::Unorm24Stencil8;
        let words = if packed_stencil || depth.is_some_and(|(_, write)| write) {
            count + depth_bytes.div_ceil(4)
        } else {
            count
        };
        planes
            .try_reserve_exact(words.saturating_sub(planes.len()))
            .ok()?;
        planes.resize(words, 0);
        let solid = initial.as_ref().and_then(|i| i.solid);
        let surface = Self {
            color: initial.and_then(|i| i.recycled).or_else(|| {
                Surface::new(
                    w,
                    h,
                    if upload_depth {
                        kind
                    } else {
                        f::DepthFormat::Float32
                    },
                )
            })?,
            depth_bytes,
            packed_stencil,
            scale: [2. / w as f32, 2. / h as f32],
            binding,
            output,
            stream,
            batch: TriangleBatch::default(),
            failed: false,
        };
        if let Some(pixel) = solid {
            if !surface.color.clear(format, pixel) {
                return None;
            }
        } else if !surface.color.upload(format, pixels, &mut planes[..count]) {
            return None;
        }
        if upload_depth {
            let src = &r.depth.as_ref()?.1;
            let data = if packed_stencil {
                // D24S8 stores stencil in the high byte. The device puts
                // it in the low byte, including on stencil-only draws.
                let staging = &mut planes[count..];
                for (value, word) in staging.iter_mut().zip(src.iter()) {
                    *value = word.rotate_left(8);
                }
                bytes(staging)
            } else {
                &bytes(src)[..depth_bytes]
            };
            if !(API.write)(surface.color.0, f::DEPTH, data) {
                return None;
            }
        }
        Some(surface)
    }

    pub(super) fn push(
        &mut self,
        r: &Raster<'_>,
        vertices: &[Registers; 3],
        screen: [Screen; 3],
    ) -> bool {
        let Some(ps) = r.ps else {
            return false;
        };
        let (colors, second) = if let Some(binding) = self.binding {
            let Some(draw) = ps.texture_draw(vertices, &r.pc) else {
                return false;
            };
            let Some(coords) = draw.coordinates() else {
                return false;
            };
            if draw.bindings() != binding {
                return false;
            }
            (draw.tint.unwrap_or([[1.; 4]; 3]), coords)
        } else {
            let Some((colors, factor)) = ps.frame_colors(self.output, vertices, &r.pc) else {
                return false;
            };
            (colors, factor.unwrap_or([[0., 0., 0., 1.]; 3]))
        };
        let Some(mut triangle) = Triangle::new(colors) else {
            return false;
        };
        for i in 0..3 {
            let v = screen[i];
            let [x, y] = v.xy.map(|x| x as f32 / 256.);
            // Restore clip W after snapping. Perspective sampling must
            // interpolate S/W, T/W and 1/W even across clipped triangles.
            let w = vertices[i][r.position][3];
            let mut z = 0.;
            if self.stream[1] & f::DEPTH_TEST != 0 {
                z = (v.depth * 2. - 1.) * w;
                if !(0.0..=1.0).contains(&v.depth) || (z / w + 1.) * 0.5 != v.depth {
                    return false;
                }
            }
            let clip = [
                (x * self.scale[0] - 1.) * w,
                (y * self.scale[1] - 1.) * w,
                z,
                w,
            ];
            if !clip.iter().all(|v| v.is_finite()) {
                return false;
            }
            triangle.vertex(i, clip, second[i]);
        }
        self.batch.push(&mut self.stream, &triangle)
    }

    pub(super) fn stream_colors(
        &mut self,
        colors: &deados_softgl::stream::Stream,
        first: u32,
        positions: Positions<'_>,
        stats: &mut Stats,
    ) -> Option<()> {
        let (drawn, count) = match positions {
            Positions::Resident(p, count, ends) => (
                colors.draw_bounded(self.color.0, first, count, &self.stream, p, ends),
                count,
            ),
            Positions::Inline(words) => {
                let header = self.stream.len();
                self.stream.try_reserve(words.len()).ok()?;
                self.stream.extend_from_slice(words);
                let drawn = colors.draw(self.color.0, first, header, &self.stream);
                self.stream.truncate(header);
                (drawn, (words.len() / 4) as u32)
            }
        };
        if !drawn {
            return None;
        }
        stats.submits += 1;
        stats.triangles += u64::from(count / 3);
        if self.binding.is_some() {
            stats.sampled += u64::from(count / 3);
        }
        Some(())
    }

    pub(super) fn stage(&mut self, stats: &mut Stats) -> bool {
        if self.failed {
            return false;
        }
        let count = self.batch.count;
        if count == 0 {
            return true;
        }
        if !(API.submit)(self.color.0, &self.stream) {
            // A retry could apply non-idempotent blending twice.
            self.failed = true;
            return false;
        }
        stats.submits += 1;
        stats.triangles += count;
        if self.binding.is_some() {
            stats.sampled += count;
        }
        if self.stream[1] & f::DEPTH_TEST != 0 {
            stats.depth += count;
        }
        self.stream.truncate(1 + (self.stream[0] >> 8) as usize);
        self.batch = TriangleBatch::default();
        true
    }

    pub(super) fn present(&mut self, window: u32, stats: &mut Stats) -> bool {
        self.stage(stats) && self.color.present(window, stats)
    }

    pub(super) fn read_color(&mut self, color: &mut [u32], stats: &mut Stats) -> bool {
        self.stage(stats) && self.color.read(color, stats)
    }

    pub(super) fn resolve(
        &mut self,
        desc: TextureDesc,
        pixels: &mut [u32],
        depth: Option<&mut [u32]>,
        planes: &mut [u32],
        stats: &mut Stats,
    ) -> bool {
        let Some(format) = Color8::view(desc.format) else {
            return false;
        };
        let count = desc.width as usize * desc.height as usize;
        let (color, z) = planes.split_at_mut(count);
        // Keep both application planes intact on a partial or failed read.
        // The entire ordered sequence can then run once in software.
        if !self.read_color(color, stats) || !self.resolve_depth(depth, z) {
            return false;
        }
        format.store_bgra(pixels, color);
        true
    }

    pub(super) fn resolve_depth(&self, depth: Option<&mut [u32]>, z: &mut [u32]) -> bool {
        if self.stream[1] & f::DEPTH_WRITE != 0 || self.stream[1 + f::STENCIL_CW] >> 21 != 0 {
            let Some(depth) = depth else {
                return false;
            };
            // The final half-word of an odd D16 plane is private padding.
            let data = &mut bytes_mut(z)[..self.depth_bytes];
            if !(API.read)(self.color.0, f::DEPTH, data) {
                return false;
            }
            if self.packed_stencil {
                for (value, word) in depth.iter_mut().zip(z) {
                    *value = word.rotate_right(8);
                }
            } else {
                bytes_mut(depth)[..self.depth_bytes].copy_from_slice(data);
            }
        }
        true
    }
}
