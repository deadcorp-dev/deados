//! Immediate CPU dispatch. Each lane follows its own path through a phase.
//! Only unconditional barriers divide phases, so branch targets cannot
//! cross a rendezvous.
use super::super::{Lod, TextureRead, Vector};
use super::{Compute, INPUTS, Operand, Step, TEMPS, Value};
use alloc::vec::Vec;

struct Dispatch<'a> {
    constants: &'a [&'a [u32]],
    inputs: [&'a [u32]; INPUTS],
    texture: &'a mut dyn FnMut(usize, TextureRead) -> Vector,
    output: &'a mut [u32],
    shared: Vec<u32>,
    budget: usize,
}

struct Lane {
    index: u32,
    id: [u32; 3],
    group: [u32; 3],
    local: [u32; 3],
    temps: [u32; TEMPS * 4],
    budget: usize,
}

impl Lane {
    fn read(&self, src: Operand, component: usize, cb: &[&[u32]]) -> u32 {
        let c = ((src.swizzle >> (component * 2)) & 3) as usize;
        let bits = match src.value {
            Value::Thread => self.id[c],
            Value::Group => self.group[c],
            Value::Local => self.local[c],
            Value::Lane => self.index,
            Value::Temp(r) => self.temps[4 * r + c],
            Value::Constant(slot, r) => cb
                .get(slot)
                .and_then(|words| words.get(4 * r + c))
                .copied()
                .unwrap_or(0),
            Value::Literal(v) => v[c],
        };
        src.modifier.apply(bits)
    }

    fn dot(&self, step: &Step, cb: &[&[u32]]) -> Option<u32> {
        let mut sum = None;
        for i in 0..(step.opcode - 13) as usize {
            let a = self.read(step.args[0], i, cb);
            let b = self.read(step.args[1], i, cb);
            let term = float_op(56, a, b, 0)?;
            sum = Some(match sum {
                None => term,
                Some(prev) => float_op(0, prev, term, 0)?,
            });
        }
        sum
    }

    fn image(&self, p: &Compute, step: &Step, work: &mut Dispatch) -> Option<[u32; 4]> {
        let read = |arg: usize, i| self.read(step.args[arg], i, work.constants);
        let array = p.textures[step.slot]?;
        let uv = |arg| [0, 1].map(|i| f32::from_bits(read(arg, i)));
        let query = match step.opcode {
            45 => TextureRead::Load([
                read(0, 0).wrapping_add_signed(i32::from(step.texel_offset[0])),
                read(0, 1).wrapping_add_signed(i32::from(step.texel_offset[1])),
                if array { read(0, 2) } else { 0 },
                read(0, 3),
            ]),
            61 => TextureRead::Dimensions(read(0, 0)),
            72 | 73 => TextureRead::Sample {
                sampler: step.sampler,
                reference: None,
                uv: uv(0),
                slice: if array {
                    f32::from_bits(read(0, 2))
                } else {
                    0.
                },
                offset: step.texel_offset,
                lod: if step.opcode == 72 {
                    Lod::Explicit(f32::from_bits(read(1, 0)))
                } else {
                    Lod::Gradients {
                        dx: uv(1),
                        dy: uv(2),
                        bias: 0.,
                    }
                },
            },
            _ => return None,
        };
        let mut v = (work.texture)(step.slot, query);
        if step.opcode == 61 {
            v = super::super::dimensions(v, step.info_mode);
        }
        Some(v.map(f32::to_bits))
    }

    fn phase(&mut self, p: &Compute, work: &mut Dispatch, mut pc: usize, end: usize) -> Option<()> {
        while pc < end {
            self.budget = self.budget.checked_sub(1)?;
            work.budget = work.budget.checked_sub(1)?;
            let step = &p.steps[pc];
            pc += 1;
            let scalar = || self.read(step.args[0], 0, work.constants);
            match step.opcode {
                2 | 18 | 22 => {
                    pc = step.target;
                    continue;
                }
                3 | 31 => {
                    let condition = (scalar() != 0) == step.nonzero;
                    if condition == (step.opcode == 3) {
                        pc = step.target;
                    }
                    continue;
                }
                21 | 48 => continue,
                // The decoder rules out any subsequent barrier, so this
                // phase also ends the invocation.
                62 => return Some(()),
                166 | 168 => {
                    let start = step.index(scalar())?;
                    for c in 0..step.mask.count_ones() as usize {
                        let value = self.read(step.args[1], c, work.constants);
                        if step.shared {
                            *work.shared.get_mut(start + c)? = value;
                        } else if let Some(dst) = work.output.get_mut(start + c) {
                            *dst = value;
                        }
                    }
                    continue;
                }
                _ => {}
            }
            // Read all sources before writing the destination. A swizzle
            // can otherwise consume a component overwritten by this step.
            let base = step.dest * 4;
            let mut result: [u32; 4] = self.temps[base..base + 4].try_into().ok()?;
            let mut second = [0; 4];
            let image = if matches!(step.opcode, 45 | 61 | 72 | 73) {
                Some(self.image(p, step, work)?)
            } else {
                None
            };
            let dot = if matches!(step.opcode, 15..=17) {
                Some(self.dot(step, work.constants)?)
            } else {
                None
            };
            for (c, value) in result.iter_mut().enumerate() {
                if step.mask & (1 << c) == 0 {
                    continue;
                }
                if let Some(bits) = dot {
                    *value = bits;
                } else if let Some(texel) = image {
                    *value = texel[((step.swizzle >> (2 * c)) & 3) as usize];
                } else if matches!(step.opcode, 165 | 167) {
                    let word = step.index(scalar())? + ((step.swizzle >> (2 * c)) & 3) as usize;
                    *value = if step.shared {
                        *work.shared.get(word)?
                    } else {
                        work.inputs[step.slot].get(word).copied().unwrap_or(0)
                    };
                } else {
                    let [a, b, d] = step.args.map(|src| self.read(src, c, work.constants));
                    *value = match step.opcode {
                        1 => a & b,
                        30 => a.wrapping_add(b),
                        32 => u32::from(a == b).wrapping_neg(),
                        33 => u32::from(a as i32 >= b as i32).wrapping_neg(),
                        34 => u32::from((a as i32) < b as i32).wrapping_neg(),
                        35 | 82 => a.wrapping_mul(b).wrapping_add(d),
                        36 => (a as i32).max(b as i32) as u32,
                        37 => (a as i32).min(b as i32) as u32,
                        38 | 78 | 81 => {
                            let (first, other) = integer_pair(step.opcode, a, b);
                            second[c] = other;
                            if step.discard_first { other } else { first }
                        }
                        39 => u32::from(a != b).wrapping_neg(),
                        40 => a.wrapping_neg(),
                        41 => a.wrapping_shl(b),
                        42 => (a as i32).wrapping_shr(b) as u32,
                        54 => a,
                        55 => {
                            if a != 0 {
                                b
                            } else {
                                d
                            }
                        }
                        59 => !a,
                        60 => a | b,
                        79 => u32::from(a < b).wrapping_neg(),
                        80 => u32::from(a >= b).wrapping_neg(),
                        83 => a.max(b),
                        84 => a.min(b),
                        85 => a.wrapping_shr(b),
                        87 => a ^ b,
                        op => float_op(op, a, b, d)?,
                    };
                }
                if step.saturate {
                    *value = saturate(*value);
                }
            }
            self.temps[base..base + 4].copy_from_slice(&result);
            if let Some(index) = step.second {
                for (c, word) in second.into_iter().enumerate() {
                    if step.mask & (1 << c) != 0 {
                        self.temps[index * 4 + c] = word;
                    }
                }
            }
        }
        Some(())
    }
}

// DXBC orders products high then low, division quotient then remainder.
fn integer_pair(op: u32, a: u32, b: u32) -> (u32, u32) {
    let product = match op {
        38 => (i64::from(a as i32) * i64::from(b as i32)) as u64,
        81 => u64::from(a) * u64::from(b),
        78 if b == 0 => return (u32::MAX, u32::MAX),
        78 => return (a / b, a % b),
        _ => unreachable!(),
    };
    ((product >> 32) as u32, product as u32)
}

// Keep register contents as bits. Only floating-point instructions
// flush subnormals, preserving their sign. MOV and buffer I/O are exact.
fn flush(bits: u32) -> u32 {
    if bits & 0x7f80_0000 == 0 {
        bits & 0x8000_0000
    } else {
        bits
    }
}

fn saturate(bits: u32) -> u32 {
    let v = f32::from_bits(flush(bits));
    if v.is_nan() || v <= 0.0 {
        0
    } else {
        v.min(1.0).to_bits()
    }
}

// Use the magnitude so that values rounded to zero retain their sign.
// All finite binary32 values starting at 2^23 are already integral.
fn integral(op: u32, bits: u32) -> u32 {
    let sign = bits & 0x80000000;
    let magnitude = bits & 0x7fffffff;
    if magnitude >= 0x4b000000 {
        return bits;
    }
    let v = f32::from_bits(magnitude);
    let whole = v as u32;
    let fraction = v - whole as f32;
    let increment = match op {
        64 => fraction > 0.5 || fraction == 0.5 && whole & 1 != 0,
        65 => sign != 0 && fraction != 0.,
        66 => sign == 0 && fraction != 0.,
        _ => false,
    };
    sign | ((whole + u32::from(increment)) as f32).to_bits()
}

fn float_op(op: u32, a: u32, b: u32, c: u32) -> Option<u32> {
    let x = f32::from_bits(flush(a));
    let y = f32::from_bits(flush(b));
    let truth = |v: bool| u32::from(v).wrapping_neg();
    let result = match op {
        0 => x + y,
        14 => x / y,
        24 => return Some(truth(x == y)),
        // Rust's saturating casts truncate toward zero and map NaN to zero.
        27 => return Some(x as i32 as u32),
        28 => return Some(x as u32),
        29 => return Some(truth(x >= y)),
        43 => a as i32 as f32,
        49 => return Some(truth(x < y)),
        // Use the unfused MAD path and flush the intermediate product.
        50 => f32::from_bits(flush((x * y).to_bits())) + f32::from_bits(flush(c)),
        51 => x.min(y),
        52 => x.max(y),
        56 => x * y,
        57 => return Some(truth(x != y)),
        64..=67 => return Some(integral(op, flush(a))),
        86 => a as f32,
        _ => return None,
    };
    Some(flush(result.to_bits()))
}

#[cfg(test)]
#[test]
fn float_rules() {
    let one = 1f32.to_bits();
    let neg_zero = (-0f32).to_bits();
    let nan = f32::NAN.to_bits();
    assert_eq!(saturate(nan), 0);
    assert_eq!(saturate(f32::INFINITY.to_bits()), one);
    assert_eq!(saturate(f32::NEG_INFINITY.to_bits()), 0);
    for mode in 64..=67 {
        assert_eq!(float_op(mode, 0x80000001, 0, 0), Some(neg_zero));
        assert!(f32::from_bits(float_op(mode, nan, 0, 0).unwrap()).is_nan());
    }
    assert_eq!(float_op(0, one, one, 0), Some(2f32.to_bits()));
    assert_eq!(
        float_op(14, one, neg_zero, 0),
        Some(f32::NEG_INFINITY.to_bits())
    );
    assert_eq!(float_op(24, nan, nan, 0), Some(0));
    assert_eq!(float_op(57, nan, nan, 0), Some(u32::MAX));
    assert_eq!(float_op(29, neg_zero, 0, 0), Some(u32::MAX));
    assert_eq!(float_op(49, one, nan, 0), Some(0));
    assert_eq!(float_op(51, nan, one, 0), Some(one));
    assert_eq!(float_op(52, one, nan, 0), Some(one));
    assert_eq!(float_op(56, 0x80000001, one, 0), Some(neg_zero));
    assert_eq!(
        float_op(56, 0x80800000, 0.5f32.to_bits(), 0),
        Some(neg_zero)
    );
    assert_eq!(float_op(50, one, one, one), Some(2f32.to_bits()));
}

impl Step {
    fn index(&self, address: u32) -> Option<usize> {
        if self.stride == 0 {
            if address % 4 != 0 {
                return None;
            }
            Some((address / 4) as usize)
        } else {
            Some(address as usize * self.stride as usize + self.offset as usize)
        }
    }
}

impl Compute {
    #[cfg(test)]
    pub fn dispatch<const N: usize>(
        &self,
        groups: [u32; 2],
        constants: &[&[u32]],
        inputs: [&[u32]; N],
        output: &mut [u32],
    ) -> Option<()> {
        let slots = core::array::from_fn(|i| inputs.get(i).copied().unwrap_or(&[]));
        self.dispatch_images(groups, constants, slots, output, |_, _| [0.; 4])
    }

    pub fn dispatch_images(
        &self,
        groups: [u32; 2],
        constants: &[&[u32]],
        inputs: [&[u32]; INPUTS],
        output: &mut [u32],
        mut texture: impl FnMut(usize, TextureRead) -> Vector,
    ) -> Option<()> {
        let [nx, ny] = groups;
        let size = self.width * self.height;
        if nx > 65535 || ny > 65535 || (nx * ny).checked_mul(size)? > 1 << 20 {
            return None;
        }
        if nx == 0 || ny == 0 {
            return Some(());
        }
        // Allocate once per dispatch. Each group owns at most 768 lanes
        // and 16 bytes of shared storage per lane.
        let mut lanes = Vec::new();
        lanes.try_reserve_exact(size as usize).ok()?;
        for index in 0..size {
            lanes.push(Lane {
                index,
                id: [0; 3],
                group: [0; 3],
                local: [index % self.width, index / self.width, 0],
                temps: [0; TEMPS * 4],
                budget: 0,
            });
        }
        let words = size as usize * self.shared_stride as usize;
        let mut shared = Vec::new();
        shared.try_reserve_exact(words).ok()?;
        shared.resize(words, 0);
        let mut work = Dispatch {
            constants,
            inputs,
            texture: &mut texture,
            output,
            shared,
            budget: 1 << 25,
        };
        for gy in 0..ny {
            for gx in 0..nx {
                work.shared.fill(0);
                for lane in &mut lanes {
                    lane.group = [gx, gy, 0];
                    lane.id = [
                        gx * self.width + lane.local[0],
                        gy * self.height + lane.local[1],
                        0,
                    ];
                    lane.budget = 4096;
                    // The decoder validates definite initialization of all
                    // temporary components, including at control-flow joins.
                }
                let mut start = 0;
                for end in 0..=self.steps.len() {
                    if end == self.steps.len() || self.steps[end].opcode == 190 {
                        for lane in &mut lanes {
                            lane.phase(self, &mut work, start, end)?;
                        }
                        start = end + 1;
                    }
                }
            }
        }
        Some(())
    }
}
