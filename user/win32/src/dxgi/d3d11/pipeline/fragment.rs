//! Texel access, filtering and output merger for the software draw lab.
use super::super::program::{Lod, TextureKind, TextureRead, Vector, cube};
use super::address::{CLAMP, coordinate};
use super::*;

#[inline]
pub(super) fn unpack(pixel: u32, format: u32) -> Vector {
    match format {
        RG16_FLOAT => return float::unpack_rg16(pixel),
        RG16_UNORM | BC4_UNORM | BC5_UNORM => return unorm::unpack_rg16(pixel),
        BC4_SNORM | BC5_SNORM => return unorm::unpack_bc_snorm(pixel),
        R16_FLOAT => return [vertex::half(pixel as u16), 0., 0., 1.],
        R16_UNORM => return [pixel as f32 / unorm::MAX16 as f32, 0., 0., 1.],
        R8_UNORM => return [pixel as f32 / 255., 0., 0., 1.],
        A8_UNORM => return unorm::unpack_a8(pixel as u8),
        RG8_UNORM => return unorm::unpack_rg8(pixel),
        RGB10A2 => return vertex::rgb10_unorm(pixel),
        RG11B10_FLOAT => return vertex::rg11b10_float(pixel),
        R32_FLOAT => return [f32::from_bits(pixel), 0., 0., 1.],
        R24_UNORM_X8_TYPELESS => {
            return [
                (pixel & unorm::MAX24) as f32 / unorm::MAX24 as f32,
                0.,
                0.,
                1.,
            ];
        }
        _ => {}
    }
    let mut bytes = pixel.to_le_bytes();
    if linear_format(format) == BGRA {
        bytes.swap(0, 2);
    }
    if srgb(format) {
        deados_softgl::srgb::rgba(bytes)
    } else {
        bytes.map(|b| f32::from(b) / 255.)
    }
}

// D3D11.3 section 7.18.9.1. A border tap is already linear and
// supplies only the channels present in the shader resource view.
// Expand it here since the device image can have extra channels.
pub(super) fn border_color(format: u32, rgba: Vector) -> Vector {
    let [r, g, b, a] = match format {
        R16_FLOAT | RG16_FLOAT | R32_FLOAT | RGBA16_FLOAT => rgba,
        RG11B10_FLOAT => rgba.map(|v| v.max(0.)),
        BC4_SNORM | BC5_SNORM => rgba.map(|v| v.clamp(-1., 1.)),
        _ => rgba.map(|v| v.clamp(0., 1.)),
    };
    match format {
        A8_UNORM => [0., 0., 0., a],
        R8_UNORM
        | R16_UNORM
        | R16_FLOAT
        | R32_FLOAT
        | R24_UNORM_X8_TYPELESS
        | BC4_UNORM
        | BC4_SNORM => [r, 0., 0., 1.],
        RG8_UNORM | RG16_UNORM | RG16_FLOAT | BC5_UNORM | BC5_SNORM => [r, g, 0., 1.],
        RG11B10_FLOAT => [r, g, b, 1.],
        _ => [r, g, b, a],
    }
}

// Preserve the stored bits for depth comparisons before converting to float.
#[inline]
fn read_word(words: &[u32], index: usize, format: u32) -> u32 {
    if two_byte_color(format) {
        packed::read16(words, index)
    } else if matches!(format, A8_UNORM | R8_UNORM) {
        packed::read8(words, index)
    } else {
        words[index]
    }
}

// The index counts samples within one mip. Mip offsets are in words,
// even when a row starts inside a word or a sample spans two.
#[inline]
pub(super) fn read_color(words: &[u32], index: usize, format: u32) -> Vector {
    if let Some(view) = Rgba16::view(format) {
        return view.unpack(words.as_chunks::<2>().0[index]);
    }
    unpack(read_word(words, index, format), format)
}

pub(super) fn read_texture<'a>(
    source: TextureSource<'_>,
    sampler_at: impl FnOnce(usize) -> Option<&'a SamplerDesc>,
    read: TextureRead,
) -> Vector {
    let desc = source.desc;
    match read {
        TextureRead::Samples => [desc.samples as f32, 0., 0., 0.],
        TextureRead::LoadSample([x, y, slice], sample) => {
            if x >= desc.width || y >= desc.height || slice >= desc.slices || sample >= desc.samples
            {
                return [0.; 4];
            }
            // Samples are adjacent in storage. Decode the selected sample
            // using the typed view, with no filtering or color resolve.
            let pixel = y as usize * desc.width as usize + x as usize;
            let at = pixel * desc.samples as usize + sample as usize;
            read_color(source.pixels(slice as usize), at, desc.format)
        }
        TextureRead::Dimensions(mip) => {
            // desc already describes the visible mip range. An out-of-range
            // request loses the extents but retains the view's level count.
            let levels = desc.mips as f32;
            if mip >= desc.mips {
                return [0., 0., 0., levels];
            }
            let layers = match source.kind {
                TextureKind::Volume => (source.depth >> mip).max(1) as f32,
                TextureKind::Array => desc.slices as f32,
                TextureKind::CubeArray => (desc.slices / 6) as f32,
                _ => 0.,
            };
            let level = desc.level(mip);
            if source.kind.is_line() {
                let count = if source.kind == TextureKind::LineArray {
                    desc.slices
                } else {
                    0
                };
                return [level.width as f32, count as f32, 0., levels];
            }
            [level.width as f32, level.height as f32, layers, levels]
        }
        TextureRead::Load([x, y, slice, mip]) => {
            let (layer, z) = if source.kind == TextureKind::Volume {
                (0, slice)
            } else {
                (slice, 0)
            };
            if layer >= desc.slices {
                return unpack(0, desc.format);
            }
            Texture {
                desc,
                depth: source.depth,
                pixels: source.pixels(layer as usize),
                sampler: None,
                reference: None,
            }
            .load(x, y, z, mip)
        }
        TextureRead::Sample {
            sampler,
            reference,
            uv: [u, v],
            slice,
            face,
            lod,
            offset,
        } => {
            let w = (source.kind == TextureKind::Volume).then_some(slice);
            let slice = match source.kind {
                TextureKind::Line | TextureKind::Flat | TextureKind::Volume => 0,
                TextureKind::LineArray | TextureKind::Array => {
                    filter::array_slice(slice, desc.slices)
                }
                TextureKind::Cube => face,
                TextureKind::CubeArray => 6 * filter::array_slice(slice, desc.slices / 6) + face,
            };
            let t = Texture {
                desc,
                depth: source.depth,
                pixels: source.pixels(slice),
                sampler: sampler_at(sampler),
                reference,
            };
            let bits = t.sampler.map_or(filter::DEFAULT, |s| s.filter);
            let level = match lod {
                Lod::Explicit(level) => level,
                Lod::Gradients { dx, dy, bias } if filter::needs_lod(bits, desc.mips) => {
                    let squared = |[u, v, w]: [f32; 3]| {
                        let du = u * desc.width as f32;
                        let dv = v * desc.height as f32;
                        let dw = w * source.depth as f32;
                        du * du + dv * dv + dw * dw
                    };
                    deados_softgl::mip_lod(squared(dx).max(squared(dy)).max(f32::MIN_POSITIVE))
                        + bias
                }
                Lod::Gradients { .. } => 0.,
            };
            t.sample(
                [u, v],
                w,
                bits,
                level,
                offset,
                source.kind.is_cube().then_some((source, slice)),
            )
        }
    }
}

pub(super) fn texture_tile(
    coverage: &mut deados_softgl::CoverageSource,
    screen: [[f32; 2]; 3],
    uv: [[f32; 2]; 3],
    inverse: [f32; 3],
    source: TextureSource<'_>,
    sampler: &SamplerDesc,
    offset: [i8; 2],
) -> Option<deados_softgl::Shaded> {
    let d = source.desc;
    // The tile path transports RGBA8 and would round higher precision inputs.
    if !word_fetch(d.format)
        || matches!(linear_format(d.format), RGB10A2 | BC4_UNORM | BC5_UNORM)
        || source.stride != 0
        || source.kind != TextureKind::Flat
        || sampler.address[..2].contains(&4)
        || !filter::supported(sampler.filter)
    {
        return None;
    }
    let scale = |d: TextureDesc| uv.map(|[u, v]| [u * d.width as f32, v * d.height as f32]);
    let lod = if filter::needs_lod(sampler.filter, d.mips) {
        let rho2 = coverage.footprint(screen, scale(d), inverse)?;
        deados_softgl::mip_lod(rho2.max(f32::MIN_POSITIVE))
    } else {
        0.
    };
    let filter::Selection {
        linear,
        base,
        fraction,
    } = selection(d, Some(sampler), sampler.filter, lod);
    if linear && (srgb(d.format) || fraction != 0.) {
        // The two bilinear readbacks would already be rounded to UNORM8.
        return None;
    }
    let mut sample = |i| {
        let level = d.level(i);
        let texture = Texture {
            // The point sampler transports encoded bytes losslessly.
            desc: TextureDesc {
                format: linear_format(level.format),
                ..level
            },
            depth: 1,
            pixels: source.pixels(0).get(d.offset_words(i)..)?,
            sampler: Some(sampler),
            reference: None,
        };
        let (w, h) = (level.width as f32, level.height as f32);
        let shaded =
            coverage.mapped_level(screen, scale(level), inverse, linear, i != 0, |x, y| {
                // Address each level independently, relative to the view.
                let rgba =
                    texture.filter((x as f32 + 0.5) / w, (y as f32 + 0.5) / h, false, offset, 0);
                pack(rgba, BGRA)
            });
        if d.compressed() && i == 0 && !linear && fraction == 0. {
            coverage.report_block_sampling(&shaded);
        }
        if srgb(d.format) {
            if i == 0 && fraction == 0. {
                coverage.report_srgb_sampling(&shaded);
            }
            shaded.map(deados_softgl::Shaded::srgb)
        } else {
            shaded
        }
    };
    let first = sample(base)?;
    if fraction == 0. {
        Some(first)
    } else {
        first.between(sample(base + 1)?, fraction)
    }
}

fn selection(
    desc: TextureDesc,
    sampler: Option<&SamplerDesc>,
    bits: u32,
    lod: f32,
) -> filter::Selection {
    let lod = sampler.map_or(lod, |s| (lod + s.bias).clamp(s.min_lod, s.max_lod));
    filter::select(bits, lod, desc.mips)
}

struct Texture<'a> {
    desc: TextureDesc,
    depth: u32,
    pixels: &'a [u32],
    sampler: Option<&'a SamplerDesc>,
    reference: Option<f32>,
}
impl Texture<'_> {
    fn offset(&self, mip: u32) -> usize {
        if self.depth == 1 {
            self.desc.offset_words(mip)
        } else {
            self.desc.volume_offset_words(mip, self.depth)
        }
    }

    fn load(&self, x: u32, y: u32, z: u32, mip: u32) -> Vector {
        // The view starts at its most detailed mip. Check before shifting
        // dimensions or computing a row, including for negative HLSL inputs.
        // LD outside a bound view zeros only the stored components.
        if mip >= self.desc.mips {
            return unpack(0, self.desc.format);
        }
        let level = self.desc.level(mip);
        if x >= level.width || y >= level.height || z >= (self.depth >> mip).max(1) {
            return unpack(0, level.format);
        }
        let words = &self.pixels[self.offset(mip) + z as usize * level.words()..];
        let at = (y * level.width + x) as usize;
        read_color(words, at, level.format)
    }

    fn sample(
        &self,
        [u, v]: [f32; 2],
        w: Option<f32>,
        bits: u32,
        lod: f32,
        [du, dv, dw]: [i8; 3],
        cube: Option<(TextureSource<'_>, usize)>,
    ) -> Vector {
        if !lod.is_finite() {
            return [0.; 4];
        }
        let filter::Selection {
            linear,
            base,
            fraction,
        } = selection(self.desc, self.sampler, bits, lod);
        let sample = |i| {
            let offset = self.offset(i);
            let desc = self.desc.level(i);
            if let Some((source, face)) = cube {
                return cube::filter(face, desc.width, [u, v], linear, |side, at| {
                    Texture {
                        desc,
                        depth: 1,
                        pixels: &source.pixels(side)[offset..],
                        sampler: self.sampler,
                        reference: self.reference,
                    }
                    .tap(Some(at), [0.; 4])
                });
            }
            let level = Self {
                desc,
                depth: (self.depth >> i).max(1),
                pixels: &self.pixels[offset..],
                sampler: self.sampler,
                reference: self.reference,
            };
            let Some(w) = w else {
                return level.filter(u, v, linear, [du, dv], 0);
            };
            if !w.is_finite() {
                return [0.; 4];
            }
            let mode = self.sampler.map_or(CLAMP, |s| s.address[2]);
            let (front, back, fraction) = coordinate(w, level.depth, mode, linear, dw);
            let plane = |z: Option<usize>| match z {
                None => border_color(self.desc.format, self.sampler.map_or([1.; 4], |s| s.border)),
                Some(z) => level.filter(u, v, linear, [du, dv], z),
            };
            let a = plane(front);
            if !linear || fraction == 0. {
                return a;
            }
            let b = plane(back);
            core::array::from_fn(|i| a[i] + (b[i] - a[i]) * fraction)
        };
        let a = sample(base);
        if fraction == 0. {
            return a;
        }
        let b = sample(base + 1);
        core::array::from_fn(|i| a[i] + (b[i] - a[i]) * fraction)
    }

    fn filter(&self, u: f32, v: f32, linear: bool, offset: [i8; 2], z: usize) -> Vector {
        if !u.is_finite() || !v.is_finite() {
            return [0.; 4];
        }
        let ([s, t, _], border) = self.sampler.map_or(([CLAMP; 3], [1.; 4]), |sampler| {
            (sampler.address, sampler.border)
        });
        let (left, right, fx) = coordinate(u, self.desc.width, s, linear, offset[0]);
        let (top, bottom, fy) = coordinate(v, self.desc.height, t, linear, offset[1]);
        let plane = Self {
            pixels: &self.pixels[z * self.desc.words()..],
            ..*self
        };
        let read = |x: Option<usize>, y: Option<usize>| {
            let pixel = x.zip(y).map(|(x, y)| y * self.desc.width as usize + x);
            plane.tap(pixel, border)
        };
        if !linear {
            return read(left, top);
        }
        let mix = |a: Vector, b: Vector, f: f32| core::array::from_fn(|i| a[i] + (b[i] - a[i]) * f);
        mix(
            mix(read(left, top), read(right, top), fx),
            mix(read(left, bottom), read(right, bottom), fx),
            fy,
        )
    }

    fn tap(&self, pixel: Option<usize>, border: Vector) -> Vector {
        // Compare before spatial or mip interpolation. UNORM views quantize
        // the reference exactly like the output merger. Never include
        // the stencil byte in a depth comparison.
        let function = self.sampler.map_or(1, |s| s.comparison);
        let value = || match pixel {
            Some(at) => read_color(self.pixels, at, self.desc.format),
            None => border_color(self.desc.format, border),
        };
        let Some(reference) = self.reference else {
            return value();
        };
        let passes = if matches!(self.desc.format, R16_UNORM | R24_UNORM_X8_TYPELESS) {
            let max = if self.desc.format == R16_UNORM {
                unorm::MAX16
            } else {
                unorm::MAX24
            };
            let z = pixel.map_or_else(
                || unorm::quantize(border[0], max),
                |at| read_word(self.pixels, at, self.desc.format) & max,
            );
            compare(function, unorm::quantize(reference, max), z)
        } else {
            compare(function, reference, value()[0])
        };
        [if passes { 1. } else { 0. }; 4]
    }
}

fn compare<T: PartialOrd>(function: u32, a: T, b: T) -> bool {
    match function {
        1 => false,
        2 => a < b,
        3 => a == b,
        4 => a <= b,
        5 => a > b,
        6 => a != b,
        7 => a >= b,
        8 => true,
        _ => false,
    }
}

#[inline]
pub(super) fn depth_test(
    output: &Merger<'_>,
    format: u32,
    words: &mut [u32],
    index: usize,
    z: f32,
    front: bool,
) -> bool {
    let state = output.depth;
    let depth = state.is_none_or(|s| s.enable != 0);
    let func = state.map_or(2, |s| s.function);
    let write = depth && state.is_none_or(|s| s.write != 0);
    if format == D16 {
        let incoming = unorm::quantize(z, unorm::MAX16);
        if depth && !compare(func, incoming, packed::read16(words, index)) {
            return false;
        }
        if write {
            packed::write16(words, index, incoming as u16);
        }
        return true;
    }
    let stored = &mut words[index];
    if format == D32 {
        if depth && !compare(func, z, f32::from_bits(*stored)) {
            return false;
        }
        if write {
            *stored = z.to_bits();
        }
        return true;
    }
    let incoming = unorm::quantize(z, unorm::MAX24);
    let passes_depth = !depth || compare(func, incoming, *stored & 0xffffff);
    if let Some(s) = state.filter(|s| s.stencil != 0) {
        let reference = output.stencil_ref as u8;
        let old = (*stored >> 24) as u8;
        let [fail, zfail, pass, test] = if front { s.front } else { s.back };
        let accepts = compare(test, reference & s.read_mask, old & s.read_mask);
        let op = if !accepts {
            fail
        } else if !passes_depth {
            zfail
        } else {
            pass
        };
        let next = match op {
            1 => old,
            2 => 0,
            3 => reference,
            4 => old.saturating_add(1),
            5 => old.saturating_sub(1),
            6 => !old,
            7 => old.wrapping_add(1),
            8 => old.wrapping_sub(1),
            _ => unreachable!(),
        };
        let merged = (old & !s.write_mask) | (next & s.write_mask);
        *stored = (*stored & 0xffffff) | ((merged as u32) << 24);
        if !accepts {
            return false;
        }
    }
    if passes_depth && write {
        *stored = (*stored & 0xff000000) | incoming;
    }
    passes_depth
}

#[inline]
pub(super) fn write_color(
    output: &Merger<'_>,
    target: usize,
    words: &mut [u32],
    index: usize,
    src: Vector,
    format: u32,
) {
    // The blend equation operates on one sample. A neighboring byte
    // can belong to another pixel or an uncovered sample of this pixel.
    let color = blend(output, target, words, index, src, format);
    if let Some(view) = Rgba16::view(format) {
        words.as_chunks_mut::<2>().0[index] = view.pack(color);
    } else if two_byte_color(format) {
        packed::write16(words, index, pack(color, format) as u16);
    } else if matches!(format, A8_UNORM | R8_UNORM) {
        packed::write8(words, index, pack(color, format) as u8);
    } else {
        words[index] = pack(color, format);
    }
}

#[inline]
fn blend(
    output: &Merger<'_>,
    target: usize,
    words: &[u32],
    index: usize,
    src: Vector,
    format: u32,
) -> Vector {
    let Some(state) = output.blend(target) else {
        return src;
    };
    if state.enable == 0 && state.mask == 15 {
        return src;
    }
    let dst = read_color(words, index, format);
    let src = if matches!(
        format,
        R16_FLOAT | RG16_FLOAT | RGBA16_FLOAT | R32_FLOAT | RG11B10_FLOAT
    ) {
        src
    } else {
        src.map(|v| v.clamp(0., 1.))
    };
    core::array::from_fn(|i| {
        if state.mask & (1 << i) == 0 {
            return dst[i];
        }
        if state.enable == 0 {
            return src[i];
        }
        let factor = |kind| match kind {
            1 => 0.,
            2 => 1.,
            3 => src[i],
            4 => 1. - src[i],
            5 => src[3],
            6 => 1. - src[3],
            7 => dst[3],
            8 => 1. - dst[3],
            9 => dst[i],
            10 => 1. - dst[i],
            11 => {
                if i == 3 {
                    1.
                } else {
                    src[3].min(1. - dst[3])
                }
            }
            14 => output.factor[i],
            15 => 1. - output.factor[i],
            _ => unreachable!(),
        };
        let (s, d, op) = if i == 3 {
            (state.src_alpha, state.dst_alpha, state.alpha_op)
        } else {
            (state.src, state.dst, state.op)
        };
        // MIN and MAX compare unscaled components.
        match op {
            1 => src[i] * factor(s) + dst[i] * factor(d),
            2 => src[i] * factor(s) - dst[i] * factor(d),
            3 => dst[i] * factor(d) - src[i] * factor(s),
            4 => src[i].min(dst[i]),
            5 => src[i].max(dst[i]),
            _ => unreachable!(),
        }
    })
}
