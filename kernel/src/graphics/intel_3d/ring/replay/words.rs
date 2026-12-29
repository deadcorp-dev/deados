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
        let mut prefix = true;
        let floating = matches!(p[pos + 1] & 0xffff, 0x77bd | 0x7fbd);
        while count < 8 && p[pos] != 0x00800001 {
            let op = &p[pos..];
            let lhs = op[2];
            let reg = match lhs {
                0x008d0180 => {
                    prefix = false;
                    0x21800000
                }
                0x008d01c0 if prefix && src.len() == 512 => 0x21c00000,
                _ => return Err(Shader),
            };
            let field = op[1] & 0xffff;
            if floating != matches!(field, 0x77bd | 0x7fbd) {
                return Err(Shader);
            }
            if op[..4] == [0x00800008, 0x22800c21, lhs, 16] {
                let k = op[7];
                let form = match (op[5], k) {
                    (0x22800c21, _) => 0x0c21,
                    (0x22800421, 0x008d01c0) if !prefix => {
                        paired = true;
                        0x0421
                    }
                    _ => return Err(Shader),
                };
                if op[4..20]
                    != [
                        0x00800041,
                        0x22800000 | form,
                        0x008d0280,
                        k,
                        0x00800009,
                        0x22800c21,
                        0x008d0280,
                        16,
                        0x00800041,
                        reg | form,
                        lhs,
                        k,
                        0x00800040,
                        reg | 0x0421,
                        lhs,
                        0x008d0280,
                    ]
                {
                    return Err(Shader);
                }
                pos += 20;
            } else {
                if op[1] != reg | field {
                    return Err(Shader);
                }
                match (op[0], field, op[3]) {
                    (0x00800040 | 0x00800041, 0x7fbd, _)
                    | (0x00800005..=0x00800007 | 0x00800040, 0x0c21, _)
                    | (0x00800005..=0x00800007 | 0x00800040, 0x0421, 0x008d0100)
                    | (0x00800008 | 0x00800009, 0x0c21, 0..=31) => (),
                    (0x00800040 | 0x00800041, 0x77bd, 0x008d01c0)
                    | (0x00800005..=0x00800007 | 0x00800040, 0x0421, 0x008d01c0)
                        if !prefix =>
                    {
                        paired = true
                    }
                    _ => return Err(Shader),
                }
                pos += 4;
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
        let mut second = if self.src.len() == 512 {
            self.src[i + 1]
        } else {
            0
        };
        let mut high = 0u32;
        for op in self.code.chunks_exact(4) {
            let lhs = match op[2] {
                0x008d0280 => high,
                0x008d01c0 => second,
                _ => value,
            };
            let field = op[1] & 0xffff;
            let rhs = match (field, op[3]) {
                (0x0421, 0x008d0100) => self.base + 16 * y + x,
                (0x0421 | 0x77bd, 0x008d01c0) => second,
                (0x0421, _) => high,
                (_, v) => v,
            };
            let result = match op[0] & 127 {
                5 => lhs & rhs,
                6 => lhs | rhs,
                7 => lhs ^ rhs,
                8 => lhs >> rhs,
                9 => lhs << rhs,
                64 | 65 if matches!(field, 0x77bd | 0x7fbd) => {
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
            match op[1] >> 16 {
                0x2280 => high = result,
                0x21c0 => second = result,
                _ => value = result,
            }
        }
        value
    }
}
