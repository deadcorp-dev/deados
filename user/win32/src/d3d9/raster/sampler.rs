//! Texture filtering shared by fixed-function and programmable draws.
use super::{INVALID, Image, Resource, Screen, TEXTURE_FILTER, channel, floor, unpack};
use deados_softgl::{CoverageSource, Shaded};

#[derive(Clone, Copy, Default)]
pub(super) struct Selection {
    pub(super) level: u32,
    pub(super) linear: bool,
    pub(super) fraction: f32,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Sampler {
    pub(super) decode: bool,
    pub(super) mip: u32,
    first: u32,
    bias: f32,
    pub(super) linear: [bool; 2],
    address: [u32; 2],
    border: u32,
}

impl Sampler {
    pub(super) fn new(state: &[u32; 14]) -> Result<Self, i32> {
        if !matches!(state[5], 1 | 2) || !matches!(state[6], 1 | 2) || state[7] > 2 {
            return Err(TEXTURE_FILTER);
        }
        let bias = f32::from_bits(state[8]);
        if !matches!(state[1], 1..=5) || !matches!(state[2], 1..=5) || !bias.is_finite() {
            return Err(INVALID);
        }
        Ok(Self {
            decode: state[11] != 0,
            mip: state[7],
            first: state[9],
            bias,
            linear: [state[6] == 2, state[5] == 2],
            address: [state[1], state[2]],
            border: state[4],
        })
    }

    // The HAL ignores MAXMIPLEVEL with D3DTEXF_NONE. A managed
    // texture can still have levels excluded by SetLOD.
    fn first_level(&self, last: u32, managed: u32) -> (bool, u32) {
        if self.mip == 0 || last == 0 {
            (false, managed)
        } else {
            (true, self.first.min(last).max(managed))
        }
    }

    /// The frame sampler and level count for a texture whose last
    /// level is `last`. Managed LOD also applies with mip filtering off.
    pub(super) fn device(
        &self,
        last: u32,
        managed: u32,
        api: &deados_softgl::FrameApi,
    ) -> Option<(deados_softgl::frames::FrameSampler, u32)> {
        use deados_abi::graphics::frame as f;
        let (mip, first) = self.first_level(last, managed);
        // D3D9 switches spatial filters relative to the first level.
        // Device samplers can switch at the original base level instead.
        if first != 0 && self.linear[0] != self.linear[1] {
            return None;
        }
        let (mode, lod) = if !mip && first == 0 {
            (f::MIP_NONE, 0)
        } else {
            // With mip filtering off, pin both bounds to the managed level.
            let (bias, max) = if mip { (self.bias, last) } else { (0., first) };
            let mode = if self.mip == 2 {
                f::MIP_LINEAR
            } else {
                f::MIP_NEAREST
            };
            let lod = deados_softgl::frames::sampler_lod(bias, first as f32, max as f32, last)?;
            (mode, lod)
        };
        let filter = if self.linear[0] { f::MIN_LINEAR } else { 0 }
            | if self.linear[1] { f::MAG_LINEAR } else { 0 }
            | mode << f::MIP_SHIFT
            | lod;
        let sampler = crate::graphics_api::frame::d3d_sampler(api, self.address, filter, || {
            // D3DCOLOR has blue in the low byte. The frame sampler
            // takes linear RGBA, including for encoded textures.
            let [b, g, r, a] = super::color::unpack(self.border, false);
            [r, g, b, a]
        })?;
        Some((sampler, if mode == f::MIP_NONE { 1 } else { last + 1 }))
    }

    pub(super) fn select(&self, texture: &Resource, rho2: f32) -> Selection {
        let last = texture.last();
        let (mip, first) = self.first_level(last, texture.lod);
        let mut level = first;
        let mut fraction = 0.;
        let minifying = if mip {
            let lod = deados_softgl::mip_lod(rho2.max(f32::MIN_POSITIVE)) + self.bias;
            let clamped = lod.clamp(first as f32, last as f32);
            if self.mip == 1 {
                level = (clamped + 0.5) as u32;
            } else {
                level = clamped as u32;
                fraction = clamped - level as f32;
            }
            lod > first as f32
        } else {
            rho2 > 1.001 * (1u32 << (first * 2)) as f32
        };
        Selection {
            level,
            linear: self.linear[usize::from(!minifying)],
            fraction,
        }
    }
}

#[inline(always)]
fn wrap_axis(mode: u32, i: i32, n: i32) -> Option<usize> {
    let idx = match mode {
        1 => {
            if (n & (n - 1)) == 0 {
                i & (n - 1)
            } else {
                i.rem_euclid(n)
            }
        }
        2 => {
            let n2 = 2 * n;
            let m = if (n & (n - 1)) == 0 {
                i & (n2 - 1)
            } else {
                i.rem_euclid(n2)
            };
            if m >= n { n2 - 1 - m } else { m }
        }
        3 => i.clamp(0, n - 1),
        5 => i.max(-1 - i).min(n - 1),
        _ => return (0..n).contains(&i).then_some(i as usize),
    };
    Some(idx as usize)
}

#[inline]
pub(super) fn fetch(image: &Image, sampler: &Sampler, x: i32, y: i32) -> u32 {
    let (Some(x), Some(y)) = (
        wrap_axis(sampler.address[0], x, image.width as i32),
        wrap_axis(sampler.address[1], y, image.height as i32),
    ) else {
        return sampler.border;
    };

    image.pixels[y * image.width as usize + x] | Image::fill(image.format)
}

#[inline(always)]
fn read_word(
    pixels: &[u32],
    width: usize,
    fill: u32,
    border: u32,
    x: Option<usize>,
    y: Option<usize>,
) -> u32 {
    match (x, y) {
        (Some(x), Some(y)) => pixels[y * width + x] | fill,
        _ => border,
    }
}

// Keep all 16 fractional bits through the blend between levels.
#[inline]
fn spatial(image: &Image, sampler: &Sampler, u: f32, v: f32, linear: bool) -> [i32; 4] {
    let (u, v) = (u * image.width as f32, v * image.height as f32);
    if !linear {
        return unpack(fetch(image, sampler, floor(u), floor(v))).map(|c| c << 16);
    }
    let ([x, y, r, b], [ax, ay]) = taps(u, v);
    let w = image.width as i32;
    let h = image.height as i32;
    let lx = wrap_axis(sampler.address[0], x, w);
    let rx = wrap_axis(sampler.address[0], r, w);
    let ty = wrap_axis(sampler.address[1], y, h);
    let by = wrap_axis(sampler.address[1], b, h);
    let fill = Image::fill(image.format);
    let stride = image.width as usize;
    let pixels = &image.pixels;
    let p00 = read_word(pixels, stride, fill, sampler.border, lx, ty);
    let p10 = read_word(pixels, stride, fill, sampler.border, rx, ty);
    let p01 = read_word(pixels, stride, fill, sampler.border, lx, by);
    let p11 = read_word(pixels, stride, fill, sampler.border, rx, by);
    let split = |p: u32| -> (u64, u64) {
        let p = u64::from(p);
        (
            (p & 0xff) | (((p >> 16) & 0xff) << 32),
            ((p >> 8) & 0xff) | (((p >> 24) & 0xff) << 32),
        )
    };
    let (l00, h00) = split(p00);
    let (l10, h10) = split(p10);
    let (l01, h01) = split(p01);
    let (l11, h11) = split(p11);
    let wx = ax as u64;
    let iwx = (256 - ax) as u64;
    let wy = ay as u64;
    let iwy = (256 - ay) as u64;
    let lo = (l00 * iwx + l10 * wx) * iwy + (l01 * iwx + l11 * wx) * wy;
    let hi = (h00 * iwx + h10 * wx) * iwy + (h01 * iwx + h11 * wx) * wy;
    [
        (lo & 0xffff_ffff) as i32,
        (hi & 0xffff_ffff) as i32,
        (lo >> 32) as i32,
        (hi >> 32) as i32,
    ]
}

#[inline]
fn taps(u: f32, v: f32) -> ([i32; 4], [i32; 2]) {
    let (fu, fv) = (u - 0.5, v - 0.5);
    let (x, y) = (floor(fu), floor(fv));
    // The Windows HAL probe rounds both subtexel weights.
    let ax = ((fu - x as f32) * 256.0 + 0.5).clamp(0., 256.) as i32;
    let ay = ((fv - y as f32) * 256.0 + 0.5).clamp(0., 256.) as i32;
    let (r, b) = (x.saturating_add(1), y.saturating_add(1));
    ([x, y, r, b], [ax, ay])
}

impl Selection {
    #[inline]
    pub(super) fn sample_color(
        self,
        texture: &Resource,
        sampler: &Sampler,
        u: f32,
        v: f32,
    ) -> [f32; 4] {
        let mix = |a: [f32; 4], b: [f32; 4], t: f32| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
                a[3] + (b[3] - a[3]) * t,
            ]
        };
        let read = |level| {
            let image = texture.image_at(level);
            let (s, t) = (u * image.width as f32, v * image.height as f32);
            // The Windows HAL decodes only stored texels. The border is
            // already linear, even if it matches an encoded texel exactly.
            let w = image.width as i32;
            let h = image.height as i32;
            let tap = |x, y| match (x, y) {
                (Some(x), Some(y)) => super::color::unpack(
                    image.pixels[y * image.width as usize + x] | Image::fill(image.format),
                    sampler.decode,
                ),
                _ => super::color::unpack(sampler.border, false),
            };
            if !self.linear {
                return tap(
                    wrap_axis(sampler.address[0], floor(s), w),
                    wrap_axis(sampler.address[1], floor(t), h),
                );
            }
            let ([x, y, r, b], [fx, fy]) = taps(s, t);
            let lx = wrap_axis(sampler.address[0], x, w);
            let rx = wrap_axis(sampler.address[0], r, w);
            let ty = wrap_axis(sampler.address[1], y, h);
            let by = wrap_axis(sampler.address[1], b, h);
            let c00 = tap(lx, ty);
            let c10 = tap(rx, ty);
            let c01 = tap(lx, by);
            let c11 = tap(rx, by);
            let tfx = fx as f32 * (1.0 / 256.0);
            let tfy = fy as f32 * (1.0 / 256.0);
            mix(mix(c00, c10, tfx), mix(c01, c11, tfx), tfy)
        };
        let a = read(self.level);
        if self.fraction == 0. {
            a
        } else {
            mix(a, read(self.level + 1), self.fraction)
        }
    }

    #[inline]
    pub(super) fn sample(self, texture: &Resource, sampler: &Sampler, u: f32, v: f32) -> [i32; 4] {
        let read = |i| spatial(texture.image_at(i), sampler, u, v, self.linear);
        let a = read(self.level);
        if self.fraction == 0. {
            return a.map(|c| (c + 32768) >> 16);
        }
        let b = read(self.level + 1);
        core::array::from_fn(|i| {
            channel((a[i] as f32 + (b[i] - a[i]) as f32 * self.fraction) / 65536.)
        })
    }

    pub(super) fn device(
        self,
        coverage: &mut CoverageSource,
        texture: &Resource,
        sampler: &Sampler,
        screen: [[f32; 2]; 3],
        v: [&Screen; 3],
        index: usize,
        precise: bool,
    ) -> Option<Shaded> {
        // This coverage path decodes after fetching and cannot
        // distinguish stored sRGB texels from linear border taps.
        if sampler.decode && sampler.address.contains(&4) {
            return None;
        }
        if self.linear && (self.fraction != 0. || precise) {
            return None;
        }
        let mut read = |i| {
            let image = texture.image_at(i);
            let uv = v.map(|s| {
                [
                    s.t[index][0] * image.width as f32,
                    s.t[index][1] * image.height as f32,
                ]
            });
            let sampled =
                coverage.mapped_level(screen, uv, v.map(|s| s.q), self.linear, i != 0, |x, y| {
                    fetch(image, sampler, x, y)
                });
            if i == 0
                && !self.linear
                && self.fraction == 0.
                && super::super::compression(image.format).is_some()
            {
                coverage.report_block_sampling(&sampled);
            }
            if sampler.decode {
                if i == 0 && self.fraction == 0. {
                    coverage.report_srgb_sampling(&sampled);
                }
                sampled.map(Shaded::srgb)
            } else {
                sampled
            }
        };
        let first = read(self.level)?;
        if self.fraction == 0. {
            Some(first)
        } else {
            first.between(read(self.level + 1)?, self.fraction)
        }
    }
}
