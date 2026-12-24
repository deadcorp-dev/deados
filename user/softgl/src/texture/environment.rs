//! Conventional per-unit texture functions (OpenGL 2.1, section 3.8.13).
//! Named texture sources read the filtered texels, even when the referenced
//! unit occurs later in the cascade. PREVIOUS reads the last stage result.
use super::{ADD, BLEND, DECAL, FIXED_UNITS, MODULATE, REPLACE, Rgba, SamplerValue};
use crate::{INVALID_ENUM, INVALID_VALUE};

pub(super) const COMBINE: u32 = 0x8570;
const ADD_SIGNED: u32 = 0x8574;
const INTERPOLATE: u32 = 0x8575;
const SUBTRACT: u32 = 0x84e7;
const DOT3_RGB: u32 = 0x86ae;
const DOT3_RGBA: u32 = 0x86af;
const TEXTURE: u32 = 0x1702;
const TEXTURE0: u32 = 0x84c0;
const CONSTANT: u32 = 0x8576;
const PRIMARY_COLOR: u32 = 0x8577;
const PREVIOUS: u32 = 0x8578;
const SRC_COLOR: u32 = 0x300;
const SRC_ALPHA: u32 = 0x302;

#[derive(Clone, Copy)]
struct Function {
    op: u32,
    sources: [u32; 3],
    operands: [u32; 3],
    scale: f32,
}

impl Function {
    fn new(operand: u32) -> Self {
        Self {
            op: MODULATE,
            sources: [TEXTURE, PREVIOUS, CONSTANT],
            operands: [operand, operand, SRC_ALPHA],
            scale: 1.,
        }
    }

    fn component(&self, [a, b, c]: [f32; 3]) -> f32 {
        match self.op {
            REPLACE => a,
            MODULATE => a * b,
            ADD => a + b,
            ADD_SIGNED => a + b - 0.5,
            INTERPOLATE => a * c + b * (1. - c),
            SUBTRACT => a - b,
            _ => unreachable!(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Environment {
    pub mode: u32,
    pub color: Rgba,
    rgb: Function,
    alpha: Function,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            mode: MODULATE,
            color: [0.; 4],
            rgb: Function::new(SRC_COLOR),
            alpha: Function::new(SRC_ALPHA),
        }
    }
}

impl Environment {
    pub fn set(&mut self, key: u32, param: SamplerValue) -> Result<(), u32> {
        if let (0x2201, SamplerValue::Color(c)) = (key, param) {
            self.color = c.map(|x| x.clamp(0., 1.));
            return Ok(());
        }
        let value = param.integers()[0] as u32;
        let function = matches!(
            value,
            REPLACE | MODULATE | ADD | ADD_SIGNED | INTERPOLATE | SUBTRACT
        );
        let source = matches!(value, TEXTURE | CONSTANT | PRIMARY_COLOR | PREVIOUS)
            || (value.wrapping_sub(TEXTURE0) as usize) < FIXED_UNITS;
        match key {
            0x2200 if matches!(value, REPLACE | MODULATE | DECAL | BLEND | ADD | COMBINE) => {
                self.mode = value
            }
            0x8571 if function || matches!(value, DOT3_RGB | DOT3_RGBA) => self.rgb.op = value,
            0x8572 if function => self.alpha.op = value,
            0x8573 | 0xd1c => {
                let scale = param.floats()[0];
                if !matches!(scale, 1. | 2. | 4.) {
                    return Err(INVALID_VALUE);
                }
                if key == 0x8573 {
                    self.rgb.scale = scale
                } else {
                    self.alpha.scale = scale
                }
            }
            0x8580..=0x8582 if source => self.rgb.sources[(key - 0x8580) as usize] = value,
            0x8588..=0x858a if source => self.alpha.sources[(key - 0x8588) as usize] = value,
            0x8590..=0x8592 if (0x300..=0x303).contains(&value) => {
                self.rgb.operands[(key - 0x8590) as usize] = value
            }
            0x8598..=0x859a if (0x302..=0x303).contains(&value) => {
                self.alpha.operands[(key - 0x8598) as usize] = value
            }
            _ => return Err(INVALID_ENUM),
        }
        Ok(())
    }

    pub fn get(&self, key: u32) -> Option<SamplerValue> {
        let v = match key {
            0x2200 => self.mode,
            0x2201 => return Some(SamplerValue::Color(self.color)),
            0x8571 => self.rgb.op,
            0x8572 => self.alpha.op,
            0x8573 => return Some(SamplerValue::Number(self.rgb.scale)),
            0xd1c => return Some(SamplerValue::Number(self.alpha.scale)),
            0x8580..=0x8582 => self.rgb.sources[(key - 0x8580) as usize],
            0x8588..=0x858a => self.alpha.sources[(key - 0x8588) as usize],
            0x8590..=0x8592 => self.rgb.operands[(key - 0x8590) as usize],
            0x8598..=0x859a => self.alpha.operands[(key - 0x8598) as usize],
            _ => return None,
        };
        Some(SamplerValue::Integer(v as i32))
    }

    /// Identify operations on the unmodified texel and incoming color.
    /// The frame encoder selects a supported RGB and alpha combination.
    pub fn texture_operations(&self) -> Option<(u32, u32)> {
        if self.mode != COMBINE {
            return None;
        }
        for (f, operand) in [(&self.rgb, SRC_COLOR), (&self.alpha, SRC_ALPHA)] {
            let n = match f.op {
                REPLACE => 1,
                ADD | MODULATE => 2,
                _ => return None,
            };
            if f.scale != 1.
                || f.operands[..n] != [operand; 2][..n]
                || !(f.sources[..n] == [TEXTURE, PREVIOUS][..n]
                    || n == 2 && f.sources[..2] == [PREVIOUS, TEXTURE])
            {
                return None;
            }
        }
        Some((self.rgb.op, self.alpha.op))
    }

    pub fn evaluate(
        &self,
        unit: usize,
        samples: &[Rgba; FIXED_UNITS],
        primary: Rgba,
        previous: Rgba,
    ) -> Rgba {
        let argument = |f: &Function, i: usize, channel: usize| {
            let rgba = match f.sources[i] {
                TEXTURE => samples[unit],
                CONSTANT => self.color,
                PRIMARY_COLOR => primary,
                PREVIOUS => previous,
                other => samples[(other - TEXTURE0) as usize],
            };
            let op = f.operands[i];
            let value = rgba[if op >= SRC_ALPHA { 3 } else { channel }];
            if op & 1 != 0 { 1. - value } else { value }
        };
        let mut result = [0.; 4];
        if matches!(self.rgb.op, DOT3_RGB | DOT3_RGBA) {
            let mut dot = 0.;
            for k in 0..3 {
                dot += (argument(&self.rgb, 0, k) - 0.5) * (argument(&self.rgb, 1, k) - 0.5);
            }
            result.fill(4. * dot);
        } else {
            for (k, out) in result[..3].iter_mut().enumerate() {
                *out = self
                    .rgb
                    .component(core::array::from_fn(|i| argument(&self.rgb, i, k)));
            }
        }
        if self.rgb.op != DOT3_RGBA {
            result[3] = self
                .alpha
                .component(core::array::from_fn(|i| argument(&self.alpha, i, 3)));
        }
        core::array::from_fn(|k| {
            let scale = if k == 3 {
                self.alpha.scale
            } else {
                self.rgb.scale
            };
            (result[k] * scale).clamp(0., 1.)
        })
    }
}
