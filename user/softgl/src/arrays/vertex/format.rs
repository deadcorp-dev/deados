//! OpenGL 4.6 compatibility, section 10.3.2 and table 10.3. The
//! attribute describes one field. Stride and the base address come
//! from the associated binding, even for packed data.
use super::{Array, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE};
use crate::arrays::width;

const HALF: u32 = 0x140b;
const FIXED: u32 = 0x140c;
const BGRA: i32 = 0x80e1;
const SIGNED: u32 = 0x8d9f;
const UNSIGNED: u32 = 0x8368;
const UFLOAT: u32 = 0x8c3b;

#[derive(Clone, Copy, PartialEq)]
pub enum VertexInput {
    Float(bool),
    Integer,
    Long,
}

#[derive(Clone, Copy)]
pub(super) struct Format {
    pub size: i32,
    pub kind: u32,
    pub input: VertexInput,
    pub relative: u32,
}

impl Default for Format {
    fn default() -> Self {
        Self {
            size: 4,
            kind: 0x1406,
            input: VertexInput::Float(false),
            relative: 0,
        }
    }
}

impl Format {
    pub(super) fn new(
        size: i32,
        kind: u32,
        input: VertexInput,
        relative: u32,
    ) -> Result<Self, u32> {
        if relative > super::MAX_RELATIVE
            || (!(1..=4).contains(&size)
                && !(size == BGRA && matches!(input, VertexInput::Float(_))))
        {
            return Err(INVALID_VALUE);
        }
        let valid = match input {
            VertexInput::Integer => matches!(kind, 0x1400..=0x1405),
            VertexInput::Long => kind == 0x140a,
            VertexInput::Float(_) => {
                width(kind) != 0 || matches!(kind, HALF | FIXED | SIGNED | UNSIGNED | UFLOAT)
            }
        };
        if !valid {
            return Err(INVALID_ENUM);
        }
        if size == BGRA
            && (!matches!(kind, 0x1401 | SIGNED | UNSIGNED) || input != VertexInput::Float(true))
            || matches!(kind, SIGNED | UNSIGNED) && !matches!(size, 4 | BGRA)
            || kind == UFLOAT && size != 3
        {
            return Err(INVALID_OPERATION);
        }
        Ok(Self {
            size,
            kind,
            input,
            relative,
        })
    }

    fn count(self) -> usize {
        if self.size == BGRA {
            4
        } else {
            self.size as usize
        }
    }

    pub(super) fn bytes(self) -> usize {
        match self.kind {
            SIGNED | UNSIGNED | UFLOAT => 4,
            HALF => 2 * self.count(),
            FIXED => 4 * self.count(),
            kind => width(kind) * self.count(),
        }
    }

    // SAFETY: the caller checked the complete field or supplied a client
    // pointer at the draw boundary. No natural alignment is required.
    pub(super) unsafe fn fetch(self, p: *const u8) -> Option<[f32; 4]> {
        if self.input == VertexInput::Integer {
            let mut words = [0, 0, 0, 1];
            for (i, dst) in words[..self.count()].iter_mut().enumerate() {
                // SAFETY: validation admits only these six scalar types for
                // pure integers. Widen narrow components before storing bits.
                *dst = unsafe {
                    match self.kind {
                        0x1400 => p.cast::<i8>().add(i).read() as u32,
                        0x1401 => p.add(i).read() as u32,
                        0x1402 => p.cast::<i16>().add(i).read_unaligned() as u32,
                        0x1403 => p.cast::<u16>().add(i).read_unaligned() as u32,
                        0x1404 | 0x1405 => p.cast::<u32>().add(i).read_unaligned(),
                        _ => return None,
                    }
                };
            }
            return Some(words.map(f32::from_bits));
        }
        let normalized = self.input == VertexInput::Float(true);
        let mut v = [0., 0., 0., 1.];
        match self.kind {
            SIGNED | UNSIGNED => {
                let word = unsafe { p.cast::<u32>().read_unaligned() };
                for (i, c) in v.iter_mut().enumerate() {
                    let bits = if i == 3 { 2 } else { 10 };
                    let raw = (word >> (10 * i)) & ((1 << bits) - 1);
                    let (x, max) = if self.kind == SIGNED {
                        let n = ((raw << (32 - bits)) as i32) >> (32 - bits);
                        (n as f32, (1 << (bits - 1)) - 1)
                    } else {
                        (raw as f32, (1 << bits) - 1)
                    };
                    *c = if normalized {
                        (x / max as f32).max(-1.)
                    } else {
                        x
                    };
                }
            }
            UFLOAT => {
                let word = unsafe { p.cast::<u32>().read_unaligned() };
                v[0] = small_float(word & 0x7ff, 6);
                v[1] = small_float((word >> 11) & 0x7ff, 6);
                v[2] = small_float(word >> 22, 5);
            }
            HALF | FIXED => {
                for (i, c) in v[..self.count()].iter_mut().enumerate() {
                    *c = if self.kind == HALF {
                        let raw = unsafe { p.cast::<u16>().add(i).read_unaligned() } as u32;
                        let mag = small_float(raw & 0x7fff, 10);
                        if raw & 0x8000 != 0 { -mag } else { mag }
                    } else {
                        unsafe { p.cast::<i32>().add(i).read_unaligned() as f32 / 65536. }
                    };
                }
            }
            kind => {
                let a = Array {
                    ptr: p,
                    kind,
                    count: self.count(),
                    ..Array::default()
                };
                v = unsafe { a.fetch(0, normalized && kind != 0x1406 && kind != 0x140a) }?;
            }
        }
        if self.size == BGRA {
            v.swap(0, 2);
        }
        Some(v)
    }
}

// Half and 10F/11F use five exponent bits, bias 15. Even the smallest
// nonzero subnormal of each source format is a normal binary32 number.
fn small_float(word: u32, mantissa: u32) -> f32 {
    let exp = word >> mantissa;
    let fraction = word & ((1 << mantissa) - 1);
    match exp {
        0 => fraction as f32 * f32::from_bits((127 - 14 - mantissa) << 23),
        31 => f32::from_bits(0x7f800000 | (fraction << (23 - mantissa))),
        _ => f32::from_bits(((exp + 112) << 23) | (fraction << (23 - mantissa))),
    }
}
