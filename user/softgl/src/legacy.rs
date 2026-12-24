//! Default linear coordinate planes and per-vertex fog.
use super::{Context, INVALID_ENUM, INVALID_VALUE};
pub(super) const FOG: u32 = 1 << 16;
pub(super) const COLOR_MATERIAL: u32 = 1 << 17;
use super::texture::FIXED_UNITS;

pub(super) struct Legacy {
    pub generate: [u8; FIXED_UNITS],
    pub texgen: [[u32; 4]; FIXED_UNITS],
    index: f32,
    mode: u32,
    density: f32,
    start: f32,
    end: f32,
    color: [f32; 4],
}
impl Default for Legacy {
    fn default() -> Self {
        Self {
            generate: [0; FIXED_UNITS],
            texgen: [[0x2400; 4]; FIXED_UNITS],
            index: 0.,
            mode: 0x800,
            density: 1.,
            start: 0.,
            end: 1.,
            color: [0.; 4],
        }
    }
}
impl Context {
    pub(super) fn fog_param(&mut self, name: u32, p: [f32; 4]) {
        let f = &mut self.legacy;
        match name {
            0xb61 => f.index = p[0],
            0xb65
                if matches!(p[0] as u32, 0x800 | 0x801 | 0x2601) && p[0] == p[0] as u32 as f32 =>
            {
                f.mode = p[0] as u32
            }
            0xb62 if p[0] >= 0. => f.density = p[0],
            0xb62 => self.error(INVALID_VALUE),
            0xb63 => f.start = p[0],
            0xb64 => f.end = p[0],
            0xb66 => f.color = p.map(|v| v.clamp(0., 1.)),
            _ => self.error(INVALID_ENUM),
        }
    }
}
impl Legacy {
    pub fn fog_values(&self, name: u32) -> &[f32] {
        match name {
            0xb61 => core::slice::from_ref(&self.index),
            0xb62 => core::slice::from_ref(&self.density),
            0xb63 => core::slice::from_ref(&self.start),
            0xb64 => core::slice::from_ref(&self.end),
            0xb66 => &self.color,
            _ => unreachable!(),
        }
    }

    pub fn fog_mode(&self) -> u32 {
        self.mode
    }

    pub(super) fn fog(&self, rgb: [f32; 3], distance: f32) -> [f32; 3] {
        let factor = if self.mode == 0x2601 {
            ((self.end - distance) / (self.end - self.start)).clamp(0., 1.)
        } else {
            let mut d = self.density * distance;
            if self.mode == 0x801 {
                d *= d;
            }
            // Evaluate exp(-d) by range reduction and repeated squaring.
            let x = d.min(32.) / 256.;
            let mut a = 1. - x * (1. - x * (0.5 - x * (1. / 6. - x / 24.)));
            for _ in 0..8 {
                a *= a
            }
            a.clamp(0., 1.)
        };
        core::array::from_fn(|i| rgb[i] * factor + self.color[i] * (1. - factor))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fog_falls_off() {
        let mut f = Legacy::default();
        let near = f.fog([1.; 3], 0.);
        assert_eq!(near, [1.; 3]);
        assert!((f.fog([1.; 3], 1.)[0] - 0.36787945).abs() < 0.0001);
        f.mode = 0x801;
        assert!((f.fog([1.; 3], 2.)[0] - 0.01831564).abs() < 0.0001);
        f.mode = 0x2601;
        f.color = [0., 0., 1., 1.];
        assert_eq!(f.fog([1.; 3], 0.5), [0.5, 0.5, 1.]);
        assert_eq!(f.fog([1.; 3], 2.), [0., 0., 1.]);
    }
}
