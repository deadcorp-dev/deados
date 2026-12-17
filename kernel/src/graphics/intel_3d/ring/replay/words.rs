//! Independent decoding of the fixed word sampler and bounded ALU stream.
use super::{Error, Shader};
pub(super) struct Program<'a> {
    base: u32,
    src: &'a [u32],
    code: &'a [u32],
}

impl<'a> Program<'a> {
    pub(super) fn decode(p: &'a [u32], src: &'a [u32]) -> Result<Self, Error> {
        let base = p[35];
        if base >= 1 << 20
            || base & 255 != 0
            || p[..56]
                != [
                    0x00800040, 0x20406d29, 0x00480028, 0x10101010, 0x00800040, 0x20606d29,
                    0x0048002a, 0x11001100, 0x00800001, 0x2080013d, 0x008d0040, 0, 0x00800001,
                    0x20c0013d, 0x008d0060, 0, 0x00800001, 0x21000121, 0x008d0060, 0, 0x00800009,
                    0x21000c21, 0x008d0100, 4, 0x00800001, 0x21400121, 0x008d0040, 0, 0x00800040,
                    0x21000421, 0x008d0100, 0x008d0140, 0x00800040, 0x21000c21, 0x008d0100, base,
                    0x00800041, 0x20807fbd, 0x008d0080, 0x3d800000, 0x00800041, 0x20c07fbd,
                    0x008d00c0, 0x3d800000, 0x00800040, 0x20407fbe, 0x008d0080, 0x3d000000,
                    0x00800040, 0x20807fbe, 0x008d00c0, 0x3d000000, 0x02800031, 0x21800cdd, 64,
                    0x08820001,
                ]
        {
            return Err(Shader);
        }
        let mut pos = 56;
        let mut count = 0;
        let mut paired = false;
        let floating = matches!(p[pos + 1], 0x218077bd | 0x21807fbd);
        while count < 8 && p[pos] != 0x00800001 {
            let op = &p[pos..];
            if floating != matches!(op[1], 0x218077bd | 0x21807fbd) {
                return Err(Shader);
            }
            match op[..4] {
                [0x00800040 | 0x00800041, 0x21807fbd, 0x008d0180, _] => pos += 4,
                [0x00800040 | 0x00800041, 0x218077bd, 0x008d0180, 0x008d01c0] => {
                    paired = true;
                    pos += 4;
                }
                [0x00800008, 0x22800c21, 0x008d0180, 16] => {
                    let k = op[7];
                    let (hi, lo) = match (op[5], k) {
                        (0x22800c21, _) => (0x22800c21, 0x21800c21),
                        (0x22800421, 0x008d01c0) => {
                            paired = true;
                            (0x22800421, 0x21800421)
                        }
                        _ => return Err(Shader),
                    };
                    if op[4..20]
                        != [
                            0x00800041, hi, 0x008d0280, k, 0x00800009, 0x22800c21, 0x008d0280, 16,
                            0x00800041, lo, 0x008d0180, k, 0x00800040, 0x21800421, 0x008d0180,
                            0x008d0280,
                        ]
                    {
                        return Err(Shader);
                    }
                    pos += 20;
                }
                [
                    0x00800005..=0x00800007 | 0x00800040,
                    0x21800c21,
                    0x008d0180,
                    _,
                ]
                | [
                    0x00800005..=0x00800007 | 0x00800040,
                    0x21800421,
                    0x008d0180,
                    0x008d0100,
                ]
                | [0x00800008 | 0x00800009, 0x21800c21, 0x008d0180, 0..=31] => pos += 4,
                [
                    0x00800005..=0x00800007 | 0x00800040,
                    0x21800421,
                    0x008d0180,
                    0x008d01c0,
                ] => {
                    paired = true;
                    pos += 4;
                }
                _ => return Err(Shader),
            }
            count += 1;
        }
        if paired != (src.len() == 512)
            || count == 0
            || p[pos..pos + 20]
                != [
                    0x00800001, 0x20400022, 0x008d0180, 0, 0x00800001, 0x20800062, 0, 0,
                    0x00800001, 0x20c00062, 0, 0, 0x00800001, 0x21000062, 0, 0, 0x05800031,
                    0x20001cc8, 64, 0x90019000,
                ]
        {
            return Err(Shader);
        }
        Ok(Self {
            base,
            src,
            code: &p[56..pos],
        })
    }
    pub(super) fn run(&self, x: u32, y: u32) -> u32 {
        let i = (y.min(15) * 16 + x.min(15)) as usize * (self.src.len() / 256);
        let mut value = self.src[i];
        let mut high = 0u32;
        for op in self.code.chunks_exact(4) {
            let lhs = if op[2] == 0x008d0280 { high } else { value };
            let rhs = match (op[1], op[3]) {
                (0x21800421, 0x008d0100) => self.base + 16 * y + x,
                (0x21800421 | 0x22800421 | 0x218077bd, 0x008d01c0) => self.src[i + 1],
                (0x21800421, _) => high,
                (_, v) => v,
            };
            let result = match op[0] & 127 {
                5 => lhs & rhs,
                6 => lhs | rhs,
                7 => lhs ^ rhs,
                8 => lhs >> rhs,
                9 => lhs << rhs,
                64 | 65 if matches!(op[1], 0x218077bd | 0x21807fbd) => {
                    let a = f32::from_bits(lhs);
                    let b = f32::from_bits(rhs);
                    if op[0] == 0x00800040 {
                        (a + b).to_bits()
                    } else {
                        (a * b).to_bits()
                    }
                }
                64 => lhs.wrapping_add(rhs),
                65 => (lhs & 65535).wrapping_mul(rhs),
                _ => unreachable!(),
            };
            if matches!(op[1], 0x22800c21 | 0x22800421) {
                high = result;
            } else {
                value = result;
            }
        }
        value
    }
}
