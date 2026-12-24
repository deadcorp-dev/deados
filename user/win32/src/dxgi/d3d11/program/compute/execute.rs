//! Immediate CPU dispatch. Each lane follows its own path through a phase.
//! Only unconditional barriers divide phases, so branch targets cannot
//! cross a rendezvous.
use super::super::arithmetic::{
    compare, dot, flush, integer, integer_mad, integer_pair, min_max, root, rounding, saturate,
};
use super::super::{Lod, TextureRead, Vector, cube, transcendental};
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
    fn read(&self, src: Operand, component: usize, p: &Compute, cb: &[&[u32]]) -> u32 {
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
            Value::IndexedImmediate { base, temp } => p
                .immediate
                .get(base.wrapping_add(self.temps[temp]) as usize)
                .map_or(0, |row| row[c].to_bits()),
            Value::Literal(v) => v[c],
        };
        src.modifier.apply(bits)
    }

    fn image(&self, p: &Compute, step: &Step, work: &mut Dispatch) -> Option<[u32; 4]> {
        let read = |arg: usize, i| self.read(step.args[arg], i, p, work.constants);
        let kind = p.textures[step.slot]?;
        let float = |arg, i| f32::from_bits(read(arg, i));
        let query = match step.opcode {
            45 => {
                let [x, y, slice] = kind.load_position(|i| read(0, i), step.texel_offset);
                TextureRead::Load([x, y, slice, read(0, 3)])
            }
            61 => TextureRead::Dimensions(read(0, 0)),
            72 | 73 => {
                let coord = cube::Location::new(kind, |i| float(0, i));
                TextureRead::Sample {
                    sampler: step.sampler,
                    reference: None,
                    uv: coord.uv,
                    slice: coord.slice,
                    face: coord.face,
                    offset: step.texel_offset,
                    lod: if step.opcode == 72 {
                        Lod::Explicit(f32::from_bits(read(1, 0)))
                    } else {
                        Lod::Gradients {
                            dx: coord.gradient(|i| float(1, i)),
                            dy: coord.gradient(|i| float(2, i)),
                            bias: 0.,
                        }
                    },
                }
            }
            _ => return None,
        };
        let mut v = (work.texture)(step.slot, query);
        if step.opcode == 61 {
            v = super::super::dimensions(v, step.info_mode, kind);
        }
        Some(v.map(f32::to_bits))
    }

    fn phase(&mut self, p: &Compute, work: &mut Dispatch, mut pc: usize, end: usize) -> Option<()> {
        while pc < end {
            self.budget = self.budget.checked_sub(1)?;
            work.budget = work.budget.checked_sub(1)?;
            let step = &p.steps[pc];
            pc += 1;
            let scalar = || self.read(step.args[0], 0, p, work.constants);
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
                        let value = self.read(step.args[1], c, p, work.constants);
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
                Some(dot(step.opcode, |i| {
                    (
                        self.read(step.args[0], i, p, work.constants),
                        self.read(step.args[1], i, p, work.constants),
                    )
                }))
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
                    let [a, b, d] = step.args.map(|src| self.read(src, c, p, work.constants));
                    *value = match step.opcode {
                        1 | 30 | 32..=34 | 36 | 37 | 39 | 41 | 42 | 60 | 79 | 80 | 83..=85 | 87 => {
                            integer(step.opcode, a, b)
                        }
                        35 | 82 => integer_mad(a, b, d),
                        38 | 78 | 81 => {
                            let (first, other) = integer_pair(step.opcode, a, b);
                            second[c] = other;
                            if step.discard_first { other } else { first }
                        }
                        40 => a.wrapping_neg(),
                        54 => a,
                        55 => {
                            if a != 0 {
                                b
                            } else {
                                d
                            }
                        }
                        59 => !a,
                        77 => {
                            let (sin, cos) = transcendental::sincos(a);
                            second[c] = cos.to_bits();
                            if step.discard_first {
                                second[c]
                            } else {
                                sin.to_bits()
                            }
                        }
                        op => float_op(op, a, b, d)?,
                    };
                }
                if step.saturate {
                    *value = saturate(*value);
                    if step.second.is_some() {
                        second[c] = saturate(second[c]);
                    }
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

fn float_op(op: u32, a: u32, b: u32, c: u32) -> Option<u32> {
    let x = f32::from_bits(flush(a));
    let y = f32::from_bits(flush(b));
    let result = match op {
        0 => x + y,
        14 => x / y,
        24 | 29 | 49 | 57 => return Some(compare(op, a, b)),
        25 => transcendental::exp2(a),
        47 => transcendental::log2(a),
        // Rust's saturating casts truncate toward zero and map NaN to zero.
        27 => return Some(x as i32 as u32),
        28 => return Some(x as u32),
        43 => a as i32 as f32,
        // Use the unfused MAD path and flush the intermediate product.
        50 => f32::from_bits(flush((x * y).to_bits())) + f32::from_bits(flush(c)),
        51 | 52 => min_max(op, a, b),
        56 => x * y,
        26 | 64..=67 => rounding(op, a),
        68 | 75 => root(op, a),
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
            // An out-of-range record must stay out of range on i386.
            // Leave room for the four component indices in the caller.
            Some(
                (address as usize)
                    .saturating_mul(self.stride as usize)
                    .saturating_add(self.offset as usize)
                    .min(usize::MAX - 3),
            )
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
        texture: impl FnMut(usize, TextureRead) -> Vector,
    ) -> Option<()> {
        self.dispatch_grid(
            [groups[0], groups[1], 1],
            constants,
            inputs,
            output,
            texture,
        )
    }

    pub fn valid_grid(&self, groups: [u32; 3]) -> bool {
        groups.iter().all(|&n| n <= 65535)
            && (groups.contains(&0)
                || groups
                    .into_iter()
                    .try_fold(self.width * self.height * self.depth, u32::checked_mul)
                    .is_some_and(|n| n <= 1 << 20))
    }

    pub fn dispatch_grid(
        &self,
        groups: [u32; 3],
        constants: &[&[u32]],
        inputs: [&[u32]; INPUTS],
        output: &mut [u32],
        mut texture: impl FnMut(usize, TextureRead) -> Vector,
    ) -> Option<()> {
        let [nx, ny, nz] = groups;
        let size = self.width * self.height * self.depth;
        if !self.valid_grid(groups) {
            return None;
        }
        if groups.contains(&0) {
            return Some(());
        }
        // Allocate once per dispatch. SV_GroupIndex increases first
        // across X, then Y, then Z. Each group gets fresh shared data.
        let mut lanes = Vec::new();
        lanes.try_reserve_exact(size as usize).ok()?;
        for index in 0..size {
            lanes.push(Lane {
                index,
                id: [0; 3],
                group: [0; 3],
                local: [
                    index % self.width,
                    index / self.width % self.height,
                    index / (self.width * self.height),
                ],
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
        for gz in 0..nz {
            for gy in 0..ny {
                for gx in 0..nx {
                    work.shared.fill(0);
                    for lane in &mut lanes {
                        lane.group = [gx, gy, gz];
                        lane.id = [
                            gx * self.width + lane.local[0],
                            gy * self.height + lane.local[1],
                            gz * self.depth + lane.local[2],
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
        }
        Some(())
    }
}
