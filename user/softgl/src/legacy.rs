//! Directional lighting, default linear coordinate planes and per-vertex fog.
use super::{Context, INVALID_ENUM, INVALID_VALUE};
pub(super) const FOG: u32 = 1 << 16;
pub(super) const COLOR_MATERIAL: u32 = 1 << 17;
pub(super) const GEN_S: u32 = 1 << 18;

pub(super) struct Legacy {
    pub global: [f32; 4],
    pub track: u32,
    pub texgen: [u32; 4],
    light_params: [f32; 5],
    mode: u32,
    density: f32,
    start: f32,
    end: f32,
    color: [f32; 4],
}
impl Default for Legacy {
    fn default() -> Self {
        Self {
            global: [0.2, 0.2, 0.2, 1.],
            track: 0x1602,
            texgen: [0x2400; 4],
            light_params: [0., 180., 1., 0., 0.],
            mode: 0x800,
            density: 1.,
            start: 0.,
            end: 1.,
            color: [0.; 4],
        }
    }
}
impl Context {
    pub(super) fn light_param(&mut self, light: u32, name: u32, value: f32) {
        if light != 0x4000 || !(0x1205..=0x1209).contains(&name) {
            return self.error(INVALID_ENUM);
        }
        let valid = match name {
            0x1205 => (0.0..=128.).contains(&value),
            0x1206 => (0.0..=90.).contains(&value) || value == 180.,
            _ => value >= 0.,
        };
        if !valid {
            return self.error(INVALID_VALUE);
        }
        // Attenuation does not affect the supported directional light.
        self.legacy.light_params[(name - 0x1205) as usize] = value;
    }
    pub(super) fn fog_param(&mut self, name: u32, p: [f32; 4]) {
        let f = &mut self.legacy;
        match name {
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
    pub(super) fn track_material(&mut self) {
        if self.flags & COLOR_MATERIAL != 0 {
            if self.legacy.track != 0x1201 {
                self.ambient = self.color
            }
            if self.legacy.track != 0x1200 {
                self.diffuse = self.color
            }
        }
    }
}
impl Legacy {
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
