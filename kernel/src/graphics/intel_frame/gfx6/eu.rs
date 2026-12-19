//! Sandy Bridge EU instructions for the fixed fragment programs.
//! SNB PRM vol. 4 part 2: native 128-bit instructions, align1 only.
//! Field positions follow the PRM layout (also in Mesa's elk_inst.h).
//! No caller data ever becomes an instruction: every program is fixed.

/// Hardware register types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Ud = 0,
    D = 1,
    Uw = 2,
    F = 7,
}

const ARF: u32 = 0;
const GRF: u32 = 1;
const MRF: u32 = 2;
const IMM: u32 = 3;

#[derive(Clone, Copy, Debug)]
pub struct Reg {
    file: u32,
    nr: u32,
    /// Byte offset within the register.
    sub: u32,
    ty: Ty,
    /// Encoded vertical stride, width and horizontal stride.
    region: [u32; 3],
    negate: bool,
    value: u32,
}

/// A float GRF read as `<8;8,1>` or written with stride one.
pub const fn g(nr: u32) -> Reg {
    Reg {
        file: GRF,
        nr,
        sub: 0,
        ty: Ty::F,
        region: [4, 3, 1],
        negate: false,
        value: 0,
    }
}

/// A float message register, written with stride one.
pub const fn m(nr: u32) -> Reg {
    Reg { file: MRF, ..g(nr) }
}

/// One float broadcast to every channel: `<0;1,0>`.
pub const fn scalar(nr: u32, float: u32) -> Reg {
    Reg {
        sub: float * 4,
        region: [0, 0, 0],
        ..g(nr)
    }
}

pub const fn null() -> Reg {
    Reg {
        file: ARF,
        ty: Ty::Uw,
        ..g(0)
    }
}

pub const fn imm(bits: u32) -> Reg {
    Reg {
        file: IMM,
        region: [0, 0, 0],
        value: bits,
        ..g(0)
    }
}

impl Reg {
    pub const fn neg(self) -> Self {
        Self {
            negate: !self.negate,
            ..self
        }
    }
    pub const fn ty(self, ty: Ty) -> Self {
        Self { ty, ..self }
    }
}

pub const MOV: u32 = 0x01;
pub const SEND: u32 = 0x31;
/// SEND after the thread's dependencies clear: the WM marks a pixel
/// shader dependent on earlier threads that cover the same pixels.
pub const SENDC: u32 = 0x32;
pub const MATH: u32 = 0x38;
pub const ADD: u32 = 0x40;
pub const MUL: u32 = 0x41;
pub const PLN: u32 = 0x5a;
pub const NOP: u32 = 0x7e;

/// Shared function IDs carried in the SEND condition-modifier field.
pub const SAMPLER: u32 = 2;
pub const RENDER: u32 = 5;
/// MATH function INV in the same field.
pub const INV: u32 = 1;

fn source(r: Reg) -> u32 {
    r.sub
        | r.nr << 5
        | u32::from(r.negate) << 14
        | r.region[2] << 16
        | r.region[1] << 18
        | r.region[0] << 21
}

/// Encode one instruction. `width` is 8 or 16, `quarter` selects the
/// second SIMD8 half of a SIMD16 operand.
pub fn encode(
    op: u32,
    width: u32,
    quarter: u32,
    saturate: bool,
    function: u32,
    dst: Reg,
    src0: Reg,
    src1: Option<Reg>,
) -> [u32; 4] {
    let exec = if width == 16 { 4 } else { 3 };
    let w0 = op | quarter << 12 | exec << 21 | function << 24 | u32::from(saturate) << 31;
    // A one-source MATH names a float null src1, as Mesa encodes it.
    let none = if op == MATH { src0.ty as u32 } else { 0 };
    let (file1, ty1) = src1.map_or((ARF, none), |r| (r.file, r.ty as u32));
    let w1 = dst.file
        | (dst.ty as u32) << 2
        | src0.file << 5
        | (src0.ty as u32) << 7
        | file1 << 10
        | ty1 << 12
        | dst.sub << 16
        | dst.nr << 21
        | 1 << 29;
    let w2 = if src0.file == IMM { 0 } else { source(src0) };
    let w3 = match src1 {
        _ if src0.file == IMM => src0.value,
        Some(r) if r.file == IMM => r.value,
        Some(r) => source(r),
        None => 0,
    };
    [w0, w1, w2, w3]
}

/// Sequential program text in 16-byte instructions.
pub struct Asm<'a> {
    out: &'a mut [u32],
    at: usize,
}

impl<'a> Asm<'a> {
    pub fn new(out: &'a mut [u32]) -> Self {
        Self { out, at: 0 }
    }
    fn put(&mut self, words: [u32; 4]) {
        self.out[self.at..self.at + 4].copy_from_slice(&words);
        self.at += 4;
    }
    pub fn mov(&mut self, sat: bool, dst: Reg, src: Reg) {
        self.put(encode(MOV, 16, 0, sat, 0, dst, src, None));
    }
    pub fn add(&mut self, sat: bool, dst: Reg, a: Reg, b: Reg) {
        self.put(encode(ADD, 16, 0, sat, 0, dst, a, Some(b)));
    }
    pub fn mul(&mut self, sat: bool, dst: Reg, a: Reg, b: Reg) {
        self.put(encode(MUL, 16, 0, sat, 0, dst, a, Some(b)));
    }
    /// SNB PRM vol. 4 part 2, PLN: src0.0 * u + src0.1 * v + src0.3,
    /// with u and v in an even-aligned register pair per SIMD8 half.
    pub fn pln(&mut self, sat: bool, dst: Reg, setup: Reg, bary: Reg) {
        self.put(encode(PLN, 16, 0, sat, 0, dst, setup, Some(bary)));
    }
    /// SNB MATH takes SIMD8 operands: invert each half separately.
    pub fn inv(&mut self, dst: u32, src: u32) {
        for half in 0..2 {
            self.put(encode(
                MATH,
                8,
                half,
                false,
                INV,
                g(dst + half),
                g(src + half),
                None,
            ));
        }
    }
    pub fn send(&mut self, function: u32, dst: Reg, mrf: u32, descriptor: u32) {
        self.message(SEND, function, dst, mrf, descriptor);
    }
    /// Render target writes must wait for earlier pixel shader threads on
    /// the same pixels, or a later primitive's color can land first.
    pub fn sendc(&mut self, function: u32, dst: Reg, mrf: u32, descriptor: u32) {
        self.message(SENDC, function, dst, mrf, descriptor);
    }
    fn message(&mut self, op: u32, function: u32, dst: Reg, mrf: u32, descriptor: u32) {
        let src = Reg {
            ty: Ty::D,
            region: [0, 0, 0],
            ..m(mrf)
        };
        let desc = imm(descriptor).ty(if function == RENDER { Ty::D } else { Ty::Ud });
        self.put(encode(op, 16, 0, false, function, dst, src, Some(desc)));
    }
    /// The instruction prefetcher may read past the final SEND.
    pub fn pad(&mut self) {
        for _ in 0..8 {
            self.put([NOP, 0, 0, 0]);
        }
    }
}

/// SIMD16 SAMPLE from binding table entry 1 with sampler 0. U and V come
/// from m2:m5 without a header, RGBA returns in eight registers.
pub const SAMPLE: u32 = 4 << 25 | 8 << 20 | 2 << 16 | 1;
/// SIMD16 single-source render target write to binding table entry 0 from
/// m2:m9, last render target, end of thread.
pub const WRITE: u32 = 1 << 31 | 8 << 25 | 12 << 13 | 1 << 12;

#[cfg(test)]
mod tests {
    use super::*;

    // Encodings that already ran on the HP 8460p (intel_3d::batch).
    #[test]
    fn matches_known_instructions() {
        let one = 1.0f32.to_bits();
        assert_eq!(
            encode(MOV, 16, 0, false, 0, m(2), imm(one), None),
            [0x0080_0001, 0x2040_03fe, 0, one]
        );
        assert_eq!(
            encode(MUL, 16, 0, false, 0, g(8), g(4), Some(imm(5))),
            [0x0080_0041, 0x2100_7fbd, 0x008d_0080, 5]
        );
        assert_eq!(
            encode(ADD, 16, 0, false, 0, g(8), g(8), Some(g(10))),
            [0x0080_0040, 0x2100_77bd, 0x008d_0100, 0x008d_0140]
        );
        let mut words = [0; 8];
        Asm::new(&mut words).inv(26, 24);
        assert_eq!(
            words,
            [
                0x0160_0038,
                0x2340_73bd,
                0x008d_0300,
                0,
                0x0160_1038,
                0x2360_73bd,
                0x008d_0320,
                0
            ]
        );
        let mut words = [0; 4];
        Asm::new(&mut words).send(SAMPLER, g(12), 2, SAMPLE);
        assert_eq!(words, [0x0280_0031, 0x2180_0cdd, 0x40, 0x0882_0001]);
        Asm::new(&mut words).send(RENDER, null(), 2, WRITE);
        assert_eq!(words, [0x0580_0031, 0x2000_1cc8, 0x40, 0x9001_9000]);
        Asm::new(&mut words).sendc(RENDER, null(), 2, WRITE);
        assert_eq!(words, [0x0580_0032, 0x2000_1cc8, 0x40, 0x9001_9000]);
    }

    #[test]
    fn plane_and_negated_sources() {
        // pln(16) g10<1>F g7.4<0;1,0>F g2<8;8,1>F
        assert_eq!(
            encode(PLN, 16, 0, true, 0, g(10), scalar(7, 4), Some(g(2))),
            [0x8080_005a, 0x2140_77bd, 7 << 5 | 16, 0x008d_0040]
        );
        let [_, _, _, w3] = encode(ADD, 16, 0, false, 0, g(40), g(20), Some(g(30).neg()));
        assert_eq!(w3, 0x008d_0000 | 30 << 5 | 1 << 14);
    }
}
