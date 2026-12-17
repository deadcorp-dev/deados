//! Independent word transforms via a one-to-one integer sampler
//! and render target. All payload registers and send descriptors are fixed.
mod float;
use super::{Batch, Probe, SAMPLER, START, TEXELS, TEXTURE, positions};

pub(super) const PROGRAM: u32 = 0x300;
const _: () = assert!(TEXELS + 16 * 16 * 8 <= 4096);
const _: () = assert!(START + 48 <= PROGRAM && PROGRAM + (14 + 8 * 5 + 5 + 8) * 16 <= SAMPLER);

#[derive(Clone, Copy)]
pub(super) struct Map<'a> {
    base: u32,
    ops: &'a [[u32; 2]],
    values: &'a [u32; 256],
    second: Option<&'a [u32; 256]>,
}

impl<'a> Batch<'a> {
    pub fn words(base: u32, operations: &'a [[u32; 2]; 8], values: &'a [u32; 256]) -> Option<Self> {
        Self::word_map(base, operations, values, None)
    }
    pub fn word_pair(
        base: u32,
        operations: &'a [[u32; 2]; 8],
        values: &'a [u32; 256],
        second: &'a [u32; 256],
    ) -> Option<Self> {
        Self::word_map(base, operations, values, Some(second))
    }
    fn word_map(
        base: u32,
        operations: &'a [[u32; 2]; 8],
        values: &'a [u32; 256],
        second: Option<&'a [u32; 256]>,
    ) -> Option<Self> {
        // Upper-left 16x16 is fully covered. Extra fragments are checked
        // against the same clamped fetch and discarded on unpack.
        const TRI: [[i32; 2]; 3] = [[0, 0], [32 * 256, 0], [0, 32 * 256]];
        let mut batch = Self::raster(&TRI)?;
        let n = operations.iter().position(|v| *v == [0, 0]).unwrap_or(8);
        if n == 0
            || operations[n..].iter().any(|v| *v != [0, 0])
            || base % 256 != 0
            || base >= 1 << 20
        {
            return None;
        }
        let ops = &operations[..n];
        if ops.iter().any(|op| op[0] & 512 != 0) != second.is_some() {
            return None;
        }
        // Bit 7 distinguishes float ADD from the zero terminator.
        // Never allow an integer step to forge a floating-point operand.
        let floating = ops[0][0] & 128 != 0;
        for &[kind, value] in ops {
            if floating != (kind & 128 != 0) {
                return None;
            }
            match kind {
                128 | 184 => (),
                640 | 696 if value == 0 => (),
                1 | 30 | 60 | 82 | 87 => (),
                41 | 85 if value < 32 => (),
                257 | 286 | 316 | 343 if value == 0 => (),
                513 | 542 | 572 | 594 | 599 if value == 0 => (),
                _ => return None,
            }
        }
        batch.texels = Some((values, false));
        let map = Map {
            base,
            ops,
            values,
            second,
        };
        if floating {
            // Validate every distinct texel before the ring is touched.
            // Outlying fragments clamp to the same 16 by 16 inputs.
            for index in 0..256 {
                map.evaluate(index, 0)?;
            }
        }
        batch.words = Some(map);
        Some(batch)
    }
}

impl Map<'_> {
    pub(super) fn paired(self) -> bool {
        self.second.is_some()
    }
    pub(super) fn apply(self, pixel: usize) -> u32 {
        let (x, y) = (pixel % 64, pixel / 64);
        let index = y.min(15) * 16 + x.min(15);
        // All float lanes passed admission and their inputs are immutable.
        self.evaluate(index, (16 * y + x) as u32).unwrap()
    }

    fn evaluate(self, index: usize, thread: u32) -> Option<u32> {
        let mut v = self.values[index];
        for &[kind, k] in self.ops {
            let rhs = if kind & 512 != 0 {
                self.second.unwrap()[index]
            } else if kind & 256 != 0 {
                self.base + thread
            } else {
                k
            };
            v = match kind & 255 {
                1 => v & rhs,
                30 => v.wrapping_add(rhs),
                41 => v << rhs,
                60 => v | rhs,
                82 => v.wrapping_mul(rhs),
                85 => v >> rhs,
                87 => v ^ rhs,
                128 | 184 => float::binary(v, rhs, kind & 255 == 184)?,
                _ => unreachable!(),
            };
        }
        Some(v)
    }

    pub(super) fn emit(self, probe: &mut Probe) {
        // SNB PRM vol. 4 part 1, surface format 0xd7. Blending disabled.
        for surface in [super::super::RT, TEXTURE] {
            probe.data(surface, &[(1 << 29) | (0xd7 << 18)]);
        }
        if let Some(second) = self.second {
            // R32G32_UINT supplies g12:g13 and g14:g15 in one sampler
            // response. The two interleaved columns occupy exactly 2 KiB.
            probe.data(TEXTURE, &[(1 << 29) | (0x87 << 18)]);
            probe.data(TEXTURE + 12, &[127 << 3]);
            for (i, (&a, &b)) in self.values.iter().zip(second).enumerate() {
                probe.data(TEXELS + i as u32 * 8, &[a, b]);
            }
        }
        positions(probe, PROGRAM);
        let mut addr = PROGRAM + 64;
        let mut instruction = |op: [u32; 4]| {
            probe.data(addr, &op);
            addr += 16;
        };
        // g8:g9 = base + 16*y + x. Sample the normalized word center.
        instruction([0x00800001, 0x21000121, 0x008d0060, 0]);
        instruction([0x00800009, 0x21000c21, 0x008d0100, 4]);
        instruction([0x00800001, 0x21400121, 0x008d0040, 0]);
        instruction([0x00800040, 0x21000421, 0x008d0100, 0x008d0140]);
        instruction([0x00800040, 0x21000c21, 0x008d0100, self.base]);
        // (position + 0.5) / 16 in binary32, exact for every lane.
        instruction([0x00800041, 0x20807fbd, 0x008d0080, 0x3d800000]);
        instruction([0x00800041, 0x20c07fbd, 0x008d00c0, 0x3d800000]);
        instruction([0x00800040, 0x20407fbe, 0x008d0080, 0x3d000000]);
        instruction([0x00800040, 0x20807fbe, 0x008d00c0, 0x3d000000]);
        instruction([0x02800031, 0x21800cdd, 0x40, 0x08820001]);
        for &[kind, k] in self.ops {
            if kind & 128 != 0 {
                // SNB PRM vol. 4 part 2. Interpret the sampled dwords
                // as F without converting them. Keep even register pairs
                // g12:g13 and g14:g15, then store the result as raw bits.
                let opcode = if kind & 255 == 128 {
                    0x00800040
                } else {
                    0x00800041
                };
                let (dest, src) = if kind & 512 != 0 {
                    (0x218077bd, 0x008d01c0)
                } else {
                    (0x21807fbd, k)
                };
                instruction([opcode, dest, 0x008d0180, src]);
                continue;
            }
            let (field, src) = match kind >> 8 {
                0 => (0x0c21, k),
                1 => (0x0421, 0x008d0100),
                2 => (0x0421, 0x008d01c0),
                _ => unreachable!(),
            };
            let dest = 0x21800000 | field;
            let opcode = match kind & 255 {
                1 => 5,
                30 => 64,
                41 => 9,
                60 => 6,
                85 => 8,
                87 => 7,
                82 => {
                    // SNB PRM vol. 4 part 2, 8.3.31. UD MUL uses only the low
                    // half of src0. Restore the upper partial product modulo 2^32.
                    instruction([0x00800008, 0x22800c21, 0x008d0180, 16]);
                    instruction([0x00800041, 0x22800000 | field, 0x008d0280, src]);
                    instruction([0x00800009, 0x22800c21, 0x008d0280, 16]);
                    instruction([0x00800041, dest, 0x008d0180, src]);
                    instruction([0x00800040, 0x21800421, 0x008d0180, 0x008d0280]);
                    continue;
                }
                _ => unreachable!(),
            };
            instruction([0x00800000 | opcode, dest, 0x008d0180, src]);
        }
        // Only R is stored. Initialize the other message components too.
        instruction([0x00800001, 0x20400022, 0x008d0180, 0]);
        for dst in [0x20800062, 0x20c00062, 0x21000062] {
            instruction([0x00800001, dst, 0, 0]);
        }
        instruction([0x05800031, 0x20001cc8, 64, 0x90019000]);
        for _ in 0..8 {
            instruction([0x7e, 0, 0, 0]);
        }
    }
}
