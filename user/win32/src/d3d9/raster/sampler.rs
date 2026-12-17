//! Texture filtering shared by fixed-function and ps_2_0 draws.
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
        if !matches!(state[1], 1..=4) || !matches!(state[2], 1..=4) || !bias.is_finite() {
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

    pub(super) fn select(&self, texture: &Resource, rho2: f32) -> Selection {
        let last = texture.last();
        let mip = self.mip != 0 && last != 0;
        // The HAL ignores MAXMIPLEVEL with D3DTEXF_NONE. A managed
        // texture can still have levels excluded by SetLOD.
        let first = if mip {
            self.first.min(last).max(texture.lod)
        } else {
            texture.lod
        };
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

pub(super) fn fetch(image: &Image, sampler: &Sampler, x: i32, y: i32) -> u32 {
    let size = [image.width as i32, image.height as i32];
    let wrap = |mode: u32, i: i32, n: i32| -> Option<i32> {
        match mode {
            1 => Some(i.rem_euclid(n)),
            2 => {
                let m = i.rem_euclid(2 * n);
                Some(if m >= n { 2 * n - 1 - m } else { m })
            }
            3 => Some(i.clamp(0, n - 1)),
            _ => (0..n).contains(&i).then_some(i),
        }
    };
    let (Some(x), Some(y)) = (
        wrap(sampler.address[0], x, size[0]),
        wrap(sampler.address[1], y, size[1]),
    ) else {
        return sampler.border;
    };

    image.pixels[y as usize * image.width as usize + x as usize] | Image::fill(image.format)
}

// Keep all 16 fractional bits through the blend between levels.
fn spatial(image: &Image, sampler: &Sampler, u: f32, v: f32, linear: bool) -> [i32; 4] {
    let (u, v) = (u * image.width as f32, v * image.height as f32);
    let texel = |x, y| unpack(fetch(image, sampler, x, y));
    if !linear {
        return texel(floor(u), floor(v)).map(|c| c << 16);
    }
    let ([x, y, r, b], [ax, ay]) = taps(u, v);
    let t = [texel(x, y), texel(r, y), texel(x, b), texel(r, b)];
    core::array::from_fn(|i| {
        let top = t[0][i] * (256 - ax) + t[1][i] * ax;
        let bottom = t[2][i] * (256 - ax) + t[3][i] * ax;
        top * (256 - ay) + bottom * ay
    })
}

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
    pub(super) fn sample_color(
        self,
        texture: &Resource,
        sampler: &Sampler,
        u: f32,
        v: f32,
    ) -> [f32; 4] {
        let mix =
            |a: [f32; 4], b: [f32; 4], t: f32| core::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        let read = |level| {
            let image = texture.image_at(level);
            let texel = |x, y| super::color::unpack(fetch(image, sampler, x, y), sampler.decode);
            let (s, t) = (u * image.width as f32, v * image.height as f32);
            if !self.linear {
                return texel(floor(s), floor(t));
            }
            let ([x, y, r, b], [fx, fy]) = taps(s, t);
            let row = |j| mix(texel(x, j), texel(r, j), fx as f32 / 256.);
            mix(row(y), row(b), fy as f32 / 256.)
        };
        let a = read(self.level);
        if self.fraction == 0. {
            a
        } else {
            mix(a, read(self.level + 1), self.fraction)
        }
    }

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
