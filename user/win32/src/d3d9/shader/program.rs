//! Shader model 2 vertex and pixel instructions. Validate token spans, register files
//! and initialized components once, before a draw can touch the target.
//! See d3d9types.h and Microsoft's vs_2_0 and ps_2_0 assembly references.
use alloc::vec::Vec;
pub(crate) type Vector = [f32; 4];
pub(crate) type PixelConstants = [Vector; 32];
pub(crate) type VertexConstants = [Vector; 256];
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Semantic {
    Position,
    Normal,
    Color(u8),
    Texcoord(u8),
}

fn semantic(token: u32) -> Result<Semantic, Error> {
    // D3DSP_DCL_USAGE and D3DSP_DCL_USAGEINDEX. Keep the semantic
    // separate from v# so the declaration need not follow register order.
    if token & !0x000f000f != 0x80000000 {
        return Err(Invalid);
    }
    match (token & 15, ((token >> 16) & 15) as u8) {
        (0, 0) => Ok(Semantic::Position),
        (3, 0) => Ok(Semantic::Normal),
        (10, i @ 0..=1) => Ok(Semantic::Color(i)),
        (5, i @ 0..=7) => Ok(Semantic::Texcoord(i)),
        _ => Err(Invalid),
    }
}
const TEMP: usize = 12;
const OUT: usize = TEMP;
const DCL: u32 = 31;
const DEF: u32 = 81;
const TEXLD: u32 = 66;
const END: u32 = 0xffff;
const COMMENT: u32 = 0xfffe;
const MAX_WORDS: usize = 65536;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Error {
    Invalid,
    Memory,
}
use Error::{Invalid, Memory};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Read {
    pub(crate) coord: usize,
    pub(crate) slot: usize,
}

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

#[inline(always)]
fn vadd(a: Vector, b: Vector) -> Vector {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        let va = core::mem::transmute::<Vector, __m128>(a);
        let vb = core::mem::transmute::<Vector, __m128>(b);
        core::mem::transmute::<__m128, Vector>(_mm_add_ps(va, vb))
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
    }
}

#[inline(always)]
fn vsub(a: Vector, b: Vector) -> Vector {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        let va = core::mem::transmute::<Vector, __m128>(a);
        let vb = core::mem::transmute::<Vector, __m128>(b);
        core::mem::transmute::<__m128, Vector>(_mm_sub_ps(va, vb))
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]]
    }
}

#[inline(always)]
fn vmul(a: Vector, b: Vector) -> Vector {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        let va = core::mem::transmute::<Vector, __m128>(a);
        let vb = core::mem::transmute::<Vector, __m128>(b);
        core::mem::transmute::<__m128, Vector>(_mm_mul_ps(va, vb))
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]]
    }
}

#[inline(always)]
fn vmad(a: Vector, b: Vector, c: Vector) -> Vector {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        let va = core::mem::transmute::<Vector, __m128>(a);
        let vb = core::mem::transmute::<Vector, __m128>(b);
        let vc = core::mem::transmute::<Vector, __m128>(c);
        core::mem::transmute::<__m128, Vector>(_mm_add_ps(_mm_mul_ps(va, vb), vc))
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        [
            a[0] * b[0] + c[0],
            a[1] * b[1] + c[1],
            a[2] * b[2] + c[2],
            a[3] * b[3] + c[3],
        ]
    }
}

#[inline(always)]
fn vneg(a: Vector) -> Vector {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        let va = core::mem::transmute::<Vector, __m128>(a);
        core::mem::transmute::<__m128, Vector>(_mm_xor_ps(va, _mm_set1_ps(-0.0)))
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        [-a[0], -a[1], -a[2], -a[3]]
    }
}

#[inline(always)]
fn vsat(a: Vector) -> Vector {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        let va = core::mem::transmute::<Vector, __m128>(a);
        let clamped = _mm_min_ps(_mm_max_ps(va, _mm_setzero_ps()), _mm_set1_ps(1.0));
        core::mem::transmute::<__m128, Vector>(clamped)
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        [
            a[0].clamp(0.0, 1.0),
            a[1].clamp(0.0, 1.0),
            a[2].clamp(0.0, 1.0),
            a[3].clamp(0.0, 1.0),
        ]
    }
}

pub(crate) struct Program<const VERTEX: bool> {
    pub(crate) words: Vec<u32>,
    code: Vec<Instruction>,
    defs: Vec<Vector>,
    pub(crate) inputs: [Option<Semantic>; 16],
    pub(crate) outputs: [u8; 4],
    pub(crate) reads: [Option<Read>; 2],
}

#[derive(Clone, Copy)]
enum Op {
    Mov,
    Add,
    Sub,
    Mad,
    Mul,
    Dot3,
    Dot4,
    Min,
    Max,
    Sample(usize),
}

struct Instruction {
    op: Op,
    dest: usize,
    mask: u8,
    saturate: bool,
    inputs: [Source; 3],
}

#[derive(Clone, Copy)]
enum Register {
    Temp(usize),
    Input(Semantic),
    Constant(usize),
    Defined(usize),
}
#[derive(Clone, Copy)]
struct Source {
    register: Register,
    swizzle: u8,
    negate: bool,
}

impl Source {
    #[inline(always)]
    fn apply(self, vector: Vector) -> Vector {
        let v = if self.swizzle == 0xe4 {
            vector
        } else {
            let s = self.swizzle;
            [
                vector[(s & 3) as usize],
                vector[((s >> 2) & 3) as usize],
                vector[((s >> 4) & 3) as usize],
                vector[((s >> 6) & 3) as usize],
            ]
        };
        if self.negate { vneg(v) } else { v }
    }
}

fn register(token: u32) -> Result<(u32, usize), Error> {
    // Parameter bit set, no relative addressing or reserved bits.
    if token & 0x8000_e000 != 0x8000_0000 {
        return Err(Invalid);
    }
    Ok((
        ((token >> 28) & 7) | ((token >> 8) & 24),
        (token & 0x7ff) as usize,
    ))
}

fn source<const VERTEX: bool>(
    token: u32,
    mask: u8,
    temps: &[u8; TEMP],
    color: u8,
    inputs: &[Option<Semantic>; 16],
    def_slots: &[Option<usize>],
) -> Result<Source, Error> {
    let swizzle = (token >> 16) as u8;
    let mut read = 0u8;
    for i in 0..4 {
        if mask & (1 << i) != 0 {
            read |= 1 << ((swizzle >> (i * 2)) & 3);
        }
    }
    let register = match register(token)? {
        (0, i) if i < TEMP && read & !temps[i] == 0 => Register::Temp(i),
        (1, i) if VERTEX && i < 16 => Register::Input(inputs[i].ok_or(Invalid)?),
        (1, 0) if !VERTEX && read & !color == 0 => Register::Input(Semantic::Color(0)),
        (2, i) if i < Program::<VERTEX>::LIMIT => match def_slots.get(i).copied().flatten() {
            Some(slot) => Register::Defined(slot),
            None => Register::Constant(i),
        },
        _ => return Err(Invalid),
    };
    let modifier = (token >> 24) & 15;
    if modifier > 1 {
        return Err(Invalid);
    }
    Ok(Source {
        register,
        swizzle,
        negate: modifier == 1,
    })
}

impl<const VERTEX: bool> Program<VERTEX> {
    pub(crate) const LIMIT: usize = if VERTEX { 256 } else { 32 };
    pub(crate) fn compile(mut tokens: impl Iterator<Item = u32>) -> Result<Self, Error> {
        let mut words = Vec::new();
        let mut code = Vec::new();
        let mut defs = Vec::new();
        let mut def_slots: Vec<Option<usize>> = Vec::new();
        let mut declarations = [None; 16];
        let mut temps = [0; TEMP];
        let mut color = 0;
        let mut uv = [false; 2];
        let mut sampler = [false; 16];
        let mut reads = [None; 2];
        let mut outputs = [0u8; 4];
        let mut arithmetic = 0;
        let version = if VERTEX { 0xfffe0200 } else { 0xffff0200 };
        if tokens.next() != Some(version) {
            return Err(Invalid);
        }
        words.try_reserve(128).map_err(|_| Memory)?;
        words.push(version);
        loop {
            let token = tokens.next().ok_or(Invalid)?;
            let op = token & 0xffff;
            let comment = op == COMMENT;
            let length = if comment {
                ((token >> 16) & 0x7fff) as usize
            } else {
                if token & 0xf0ff0000 != 0 {
                    return Err(Invalid);
                }
                ((token >> 24) & 15) as usize
            };
            if words.len() + 1 + length > MAX_WORDS {
                return Err(Invalid);
            }
            words.try_reserve(1 + length).map_err(|_| Memory)?;
            words.push(token);
            let start = words.len();
            for _ in 0..length {
                words.push(tokens.next().ok_or(Invalid)?);
            }
            let args = &words[start..];
            if comment {
                continue;
            }
            // The first output is oPos for vertices and oC0 for pixels.
            if token == END && outputs[0] == 15 {
                return Ok(Self {
                    words,
                    code,
                    defs,
                    inputs: declarations,
                    outputs,
                    reads,
                });
            }
            if !VERTEX && outputs[0] != 0 {
                return Err(Invalid);
            }
            if op == DCL && length == 2 && code.is_empty() {
                if VERTEX {
                    let usage = semantic(args[0])?;
                    let i = (args[1] & 15) as usize;
                    if args[1] & !15 != 0x900f0000
                        || declarations[i].is_some()
                        || declarations.contains(&Some(usage))
                    {
                        return Err(Invalid);
                    }
                    declarations[i] = Some(usage);
                    continue;
                }
                match (args[0], args[1] & !0x000f0000, (args[1] >> 16) as u8 & 15) {
                    (0x80000000, 0x90000000, mask) if color == 0 && mask != 0 => color = mask,
                    (0x80000000, t @ 0xb0000000..=0xb0000001, 3 | 15) => {
                        if core::mem::replace(&mut uv[(t & 1) as usize], true) {
                            return Err(Invalid);
                        }
                    }
                    (0x90000000, s @ 0xa0000800..=0xa000080f, 15) => {
                        if core::mem::replace(&mut sampler[(s & 15) as usize], true) {
                            return Err(Invalid);
                        }
                    }
                    _ => return Err(Invalid),
                }
                continue;
            }
            if op == DEF && length == 5 && code.is_empty() {
                let i = (args[0] & 255) as usize;
                if args[0] & !255 != 0xa00f0000 || i >= Self::LIMIT {
                    return Err(Invalid);
                }
                if i >= def_slots.len() {
                    def_slots
                        .try_reserve(i + 1 - def_slots.len())
                        .map_err(|_| Memory)?;
                    def_slots.resize(i + 1, None);
                }
                if def_slots[i].is_some() {
                    return Err(Invalid);
                }
                let slot = defs.len();
                defs.try_reserve(1).map_err(|_| Memory)?;
                defs.push(core::array::from_fn(|j| f32::from_bits(args[j + 1])));
                def_slots[i] = Some(slot);
                continue;
            }
            let (op, arity) = match op {
                1 => (Op::Mov, 1),
                2 => (Op::Add, 2),
                3 => (Op::Sub, 2),
                4 => (Op::Mad, 3),
                5 => (Op::Mul, 2),
                8 => (Op::Dot3, 2),
                9 => (Op::Dot4, 2),
                10 => (Op::Min, 2),
                11 => (Op::Max, 2),
                TEXLD if !VERTEX && length == 3 => {
                    // ps_2_0 direct reads require unmodified coordinates and sampler.
                    let coord = (args[1] & 1) as usize;
                    let slot = (args[2] & 15) as usize;
                    if args[1] & !1 != 0xb0e40000
                        || args[2] & !15 != 0xa0e40800
                        || !uv[coord]
                        || !sampler[slot]
                    {
                        return Err(Invalid);
                    }
                    let i = reads.iter().position(Option::is_none).ok_or(Invalid)?;
                    reads[i] = Some(Read { coord, slot });
                    (Op::Sample(i), 2)
                }
                _ => return Err(Invalid),
            };
            if length != arity + 1 {
                return Err(Invalid);
            }
            let dst = args[0];
            let mask = ((dst >> 16) & 15) as u8;
            let saturate = dst & 0x00100000 != 0;
            if mask == 0 || dst & 0x0fe00000 != 0 || (VERTEX && saturate) {
                return Err(Invalid);
            }
            let dest = match register(dst)? {
                (0, i) if i < TEMP => i,
                (4, 0) if VERTEX => OUT,
                (5, 0) if VERTEX => OUT + 1,
                (6, i @ 0..=1) if VERTEX => OUT + 2 + i,
                (8, 0) if !VERTEX && mask == 15 && matches!(op, Op::Mov) => OUT,
                _ => return Err(Invalid),
            };
            let mut inputs = [Source {
                register: Register::Temp(0),
                swizzle: 0xe4,
                negate: false,
            }; 3];
            if matches!(op, Op::Sample(_)) {
                if mask != 15 {
                    return Err(Invalid);
                }
            } else {
                arithmetic += 1;
                if arithmetic > if VERTEX { 256 } else { 64 } {
                    return Err(Invalid);
                }
                let read = match op {
                    Op::Dot3 => 7,
                    Op::Dot4 => 15,
                    _ => mask,
                };
                for i in 0..arity {
                    inputs[i] = source::<VERTEX>(
                        args[i + 1],
                        read,
                        &temps,
                        color,
                        &declarations,
                        &def_slots,
                    )?;
                }
            }
            if dest >= OUT {
                outputs[dest - OUT] |= mask;
            } else {
                temps[dest] |= mask;
            }
            code.try_reserve(1).map_err(|_| Memory)?;
            code.push(Instruction {
                op,
                dest,
                mask,
                saturate,
                inputs,
            });
        }
    }

    #[inline]
    fn evaluate(
        &self,
        constants: &[Vector],
        input: impl Fn(Semantic) -> Vector,
        samples: [Vector; 2],
    ) -> [Vector; 4] {
        let mut temps = [[0.0; 4]; TEMP + 4];
        for inst in &self.code {
            let read = |s: Source| -> Vector {
                let vector = match s.register {
                    Register::Temp(i) => temps[i],
                    Register::Input(semantic) => input(semantic),
                    Register::Constant(i) => constants[i],
                    Register::Defined(i) => self.defs[i],
                };
                s.apply(vector)
            };
            let result: Vector = match inst.op {
                Op::Sample(i) => samples[i],
                Op::Mov => read(inst.inputs[0]),
                Op::Add => vadd(read(inst.inputs[0]), read(inst.inputs[1])),
                Op::Sub => vsub(read(inst.inputs[0]), read(inst.inputs[1])),
                Op::Mul => vmul(read(inst.inputs[0]), read(inst.inputs[1])),
                Op::Mad => vmad(
                    read(inst.inputs[0]),
                    read(inst.inputs[1]),
                    read(inst.inputs[2]),
                ),
                Op::Dot3 => {
                    let p = vmul(read(inst.inputs[0]), read(inst.inputs[1]));
                    [p[0] + p[1] + p[2]; 4]
                }
                Op::Dot4 => {
                    let p = vmul(read(inst.inputs[0]), read(inst.inputs[1]));
                    [p[0] + p[1] + p[2] + p[3]; 4]
                }
                Op::Min => {
                    let (a, b) = (read(inst.inputs[0]), read(inst.inputs[1]));
                    [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].min(b[2]),
                        a[3].min(b[3]),
                    ]
                }
                Op::Max => {
                    let (a, b) = (read(inst.inputs[0]), read(inst.inputs[1]));
                    [
                        a[0].max(b[0]),
                        a[1].max(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ]
                }
            };
            let dst = &mut temps[inst.dest];
            if inst.mask == 15 {
                *dst = if inst.saturate { vsat(result) } else { result };
            } else {
                let out = if inst.saturate { vsat(result) } else { result };
                let m = inst.mask;
                if m & 1 != 0 {
                    dst[0] = out[0];
                }
                if m & 2 != 0 {
                    dst[1] = out[1];
                }
                if m & 4 != 0 {
                    dst[2] = out[2];
                }
                if m & 8 != 0 {
                    dst[3] = out[3];
                }
            }
        }
        [temps[OUT], temps[OUT + 1], temps[OUT + 2], temps[OUT + 3]]
    }
}

impl Program<true> {
    pub(crate) fn vertex(
        &self,
        constants: &VertexConstants,
        input: impl Fn(Semantic) -> Vector,
    ) -> [Vector; 4] {
        self.evaluate(constants, input, [[0.0; 4]; 2])
    }
}

impl Program<false> {
    /// FXC may split ps_2_0 swizzled operations into masked scalar
    /// writes. Read all sources before merging the destination lanes.
    pub(crate) fn pixel_expression(
        &self,
        constants: &PixelConstants,
    ) -> Option<deados_softgl::PixelExpr> {
        use deados_softgl::{PixelExpr, PixelOp};
        let mut temps: [Option<PixelExpr>; TEMP + 1] = [None; TEMP + 1];
        for inst in &self.code {
            if inst.saturate {
                return None;
            }
            let read = |s: Source| match s.register {
                Register::Temp(i) => {
                    let v = temps[i]?.swizzle(s.swizzle);
                    if s.negate { v.negated() } else { Some(v) }
                }
                Register::Constant(i) => Some(PixelExpr::constant(s.apply(constants[i]))),
                Register::Defined(i) => Some(PixelExpr::constant(s.apply(self.defs[i]))),
                _ => None,
            };
            let [a, b, c] = inst.inputs;
            let value = match inst.op {
                Op::Sample(i) => PixelExpr::sample(i),
                Op::Mov => read(a)?,
                Op::Mul => read(a)?.binary(PixelOp::Mul, read(b)?)?,
                Op::Add => read(a)?.binary(PixelOp::Add, read(b)?)?,
                Op::Sub => read(a)?.binary(PixelOp::Add, read(b)?.negated()?)?,
                Op::Mad => read(a)?
                    .binary(PixelOp::Mul, read(b)?)?
                    .binary(PixelOp::Add, read(c)?)?,
                _ => return None,
            };
            temps[inst.dest] = Some(value.masked(temps[inst.dest], inst.mask)?);
        }
        temps[OUT]
    }

    /// Keep decoded samples and shader output in linear light until the
    /// output merger. Both arguments and the return value use BGRA order.
    #[inline]
    pub(crate) fn shade_linear(
        &self,
        constants: &PixelConstants,
        diffuse: Vector,
        samples: [Vector; 2],
    ) -> Vector {
        let swap = |[b, g, r, a]: Vector| [r, g, b, a];
        let color = swap(diffuse);
        swap(self.evaluate(constants, |_| color, samples.map(swap))[0])
    }
}
