//! Shader Model 2 and 3 vertex and pixel instructions. Validate token spans, register files
//! and initialized components once, before a draw can touch the target.
//! See d3d9types.h and Microsoft's Direct3D 9 assembly references.
use alloc::vec::Vec;
#[path = "flow.rs"]
mod flow;
pub(crate) type Vector = [f32; 4];
pub(crate) type PixelConstants = Constants<{ Program::<false>::LIMIT }>;
pub(crate) type VertexConstants = Constants<{ Program::<true>::LIMIT }>;

pub(crate) struct Constants<const N: usize> {
    pub float: [Vector; N],
    pub integer: [[i32; 4]; 16],
    pub boolean: [i32; 16],
}

impl<const N: usize> Default for Constants<N> {
    fn default() -> Self {
        Self {
            float: [[0.; 4]; N],
            integer: [[0; 4]; 16],
            boolean: [0; 16],
        }
    }
}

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
const TEMP: usize = 32;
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
    pub(crate) model3: bool,
    input_masks: [u8; 4],
    code: Vec<Instruction>,
    has_loops: bool,
    defs: Vec<Vector>,
    relative_defs: Vec<Option<usize>>,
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
    Abs,
    Frc,
    Rcp,
    Rsq,
    Less,
    AtLeast,
    Dot2Add,
    Lerp,
    Select,
    Cross,
    Normalize,
    Distance,
    Sample(usize),
    Flow(flow::Step),
}

impl Op {
    fn arity(self) -> usize {
        match self {
            Self::Mov | Self::Abs | Self::Frc | Self::Rcp | Self::Rsq | Self::Normalize => 1,
            Self::Mad | Self::Lerp | Self::Select | Self::Dot2Add => 3,
            _ => 2,
        }
    }

    // Slot cost is independent of the DWORD count in the token.
    fn cost(self) -> usize {
        match self {
            Self::Normalize => 3,
            Self::Cross | Self::Dot2Add | Self::Lerp => 2,
            _ => 1,
        }
    }

    // Translate this mask through the source swizzle in source(). A scalar operation
    // can write any combination of lanes using just one initialized lane.
    fn reads(self, i: usize, mask: u8, token: u32) -> Result<u8, Error> {
        let swizzle = (token >> 16) as u8;
        Ok(match self {
            Self::Dot2Add if i != 2 => 3,
            Self::Rcp | Self::Rsq | Self::Dot2Add => {
                if !matches!(swizzle, 0 | 0x55 | 0xaa | 0xff) {
                    return Err(Invalid);
                }
                1
            }
            Self::Dot3 => 7,
            Self::Dot4 => 15,
            Self::Normalize => mask | 7,
            Self::Distance => mask & if i == 0 { 6 } else { 10 },
            Self::Cross => {
                if swizzle != 0xe4 || mask & 8 != 0 {
                    return Err(Invalid);
                }
                match mask {
                    1 => 6,
                    2 => 5,
                    4 => 3,
                    _ => 7,
                }
            }
            _ => mask,
        })
    }

    #[inline]
    fn arithmetic(self, read: impl Fn(usize) -> Vector) -> Vector {
        let a = read(0);
        match self {
            Self::Mov => a,
            Self::Add => vadd(a, read(1)),
            Self::Sub => vsub(a, read(1)),
            Self::Mul => vmul(a, read(1)),
            Self::Mad => vmad(a, read(1), read(2)),
            Self::Abs => a.map(f32::abs),
            Self::Frc => a.map(fraction),
            Self::Rcp => [1. / a[0]; 4],
            Self::Rsq => [reciprocal_root(a[0].abs()); 4],
            Self::Dot2Add => {
                let p = vmul(a, read(1));
                [p[0] + p[1] + read(2)[0]; 4]
            }
            Self::Dot3 => {
                let p = vmul(a, read(1));
                [p[0] + p[1] + p[2]; 4]
            }
            Self::Dot4 => {
                let p = vmul(a, read(1));
                [p[0] + p[1] + p[2] + p[3]; 4]
            }
            Self::Normalize => {
                let p = vmul(a, a);
                let length2 = p[0] + p[1] + p[2];
                let k = if length2 == 0. {
                    f32::MAX
                } else {
                    reciprocal_root(length2)
                };
                vmul(a, [k; 4])
            }
            Self::Cross => {
                let b = read(1);
                [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                    0.,
                ]
            }
            Self::Distance => {
                let b = read(1);
                [1., a[1] * b[1], a[2], b[3]]
            }
            Self::Lerp => {
                let c = read(2);
                vmad(a, vsub(read(1), c), c)
            }
            Self::Select => {
                let (b, c) = (read(1), read(2));
                core::array::from_fn(|i| if a[i] >= 0. { b[i] } else { c[i] })
            }
            Self::Less | Self::AtLeast => {
                let b = read(1);
                core::array::from_fn(|i| {
                    let pass = if matches!(self, Self::Less) {
                        a[i] < b[i]
                    } else {
                        a[i] >= b[i]
                    };
                    if pass { 1. } else { 0. }
                })
            }
            Self::Min => {
                let b = read(1);
                core::array::from_fn(|i| a[i].min(b[i]))
            }
            Self::Max => {
                let b = read(1);
                core::array::from_fn(|i| a[i].max(b[i]))
            }
            Self::Sample(_) | Self::Flow(_) => unreachable!(),
        }
    }
}

fn fraction(x: f32) -> f32 {
    // At 2^23 every finite binary32 value is integral. Keep the
    // truncating conversion inside its range even for very large inputs.
    if !x.is_finite() {
        return f32::NAN;
    }
    if x.abs() >= 8_388_608. {
        return 0.;
    }
    let part = x - (x as i32) as f32;
    if part < 0. { part + 1. } else { part }
}

fn reciprocal_root(x: f32) -> f32 {
    // SAFETY: SSE is in the baseline for both Windows targets. The
    // rounded root and division keep the precision required by RSQ.
    let root = unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(x))) };
    1. / root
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
    Relative(usize),
}
#[derive(Clone, Copy)]
struct Source {
    register: Register,
    swizzle: u8,
    negate: bool,
    absolute: bool,
}

impl Source {
    const UNUSED: Self = Self {
        register: Register::Temp(0),
        swizzle: 0xe4,
        negate: false,
        absolute: false,
    };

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
        let v = if self.absolute { v.map(f32::abs) } else { v };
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

// The rasterizer carries position, one color and two 2D coordinates.
// SM3 names them on both sides of the link. A register number has
// meaning only in its own stage. Packed semantics are unsupported.
#[derive(Default)]
struct Varyings {
    slots: [Option<usize>; 12],
    masks: [u8; 4],
}

impl Varyings {
    fn declare(&mut self, vertex: bool, usage: Semantic, token: u32) -> Result<(), Error> {
        let (file, index) = register(token)?;
        let mask = ((token >> 16) & 15) as u8;
        let (expected, limit) = if vertex { (6, 12) } else { (1, 10) };
        if file != expected || index >= limit || token & 0x0ff00000 != 0 || mask == 0 {
            return Err(Invalid);
        }
        let slot = match usage {
            Semantic::Position if vertex && mask == 15 => 0,
            Semantic::Color(0) => 1,
            Semantic::Texcoord(i @ 0..=1) => 2 + i as usize,
            _ => return Err(Invalid),
        };
        if self.slots[index].is_some() || self.masks[slot] != 0 {
            return Err(Invalid);
        }
        self.slots[index] = Some(slot);
        self.masks[slot] = mask;
        Ok(())
    }

    fn slot(&self, index: usize, mask: u8) -> Result<usize, Error> {
        let slot = self.slots.get(index).copied().flatten().ok_or(Invalid)?;
        if mask & !self.masks[slot] != 0 {
            return Err(Invalid);
        }
        Ok(slot)
    }
}

/// Check the stage pair before texture preparation or target ownership
/// changes. Only software vertex processing can feed an older pixel
/// shader from vs_3_0. All supported output semantics have FVF forms.
pub(crate) fn linked(
    vertex: Option<&Program<true>>,
    pixel: Option<&Program<false>>,
    software: bool,
) -> bool {
    match (vertex.filter(|v| v.model3), pixel.filter(|p| p.model3)) {
        (Some(v), Some(p)) => p
            .input_masks
            .iter()
            .zip(v.outputs)
            .all(|(&read, written)| read & !written == 0),
        (Some(_), None) => software && pixel.is_some(),
        (None, Some(_)) => false,
        (None, None) => true,
    }
}

fn source<const VERTEX: bool>(
    token: u32,
    mask: u8,
    temps: &[u8; TEMP],
    model3: bool,
    varyings: &Varyings,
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
        (0, i) if i < TEMP && read & !temps[i] == 0 && temps[i] != 0 => Register::Temp(i),
        (1, i) if VERTEX && i < 16 => Register::Input(inputs[i].ok_or(Invalid)?),
        (1, i) if !VERTEX && varyings.slot(i, read)? == 1 => Register::Input(Semantic::Color(0)),
        (2, i) if i < Program::<VERTEX>::constant_limit(model3) => {
            match def_slots.get(i).copied().flatten() {
                Some(slot) => Register::Defined(slot),
                None => Register::Constant(i),
            }
        }
        _ => return Err(Invalid),
    };
    let modifier = (token >> 24) & 15;
    if modifier > 1 && !(model3 && matches!(modifier, 11 | 12)) {
        return Err(Invalid);
    }
    Ok(Source {
        register,
        swizzle,
        negate: matches!(modifier, 1 | 12),
        absolute: modifier >= 11,
    })
}

impl<const VERTEX: bool> Program<VERTEX> {
    // The device bank is shared across shader changes. The ps_2_0
    // decoder still only permits c0..c31, including local DEF targets.
    pub(crate) const LIMIT: usize = if VERTEX { 256 } else { 224 };
    fn constant_limit(model3: bool) -> usize {
        if VERTEX || model3 { Self::LIMIT } else { 32 }
    }
    pub(crate) fn compile(mut tokens: impl Iterator<Item = u32>) -> Result<Self, Error> {
        let mut words = Vec::new();
        let mut code = Vec::new();
        let mut defs = Vec::new();
        let mut def_slots: Vec<Option<usize>> = Vec::new();
        let mut declarations = [None; 16];
        let mut flow = flow::Builder::default();
        let mut writes = flow::Writes::default();
        let mut varyings = Varyings::default();
        let mut uv = [false; 2];
        let mut sampler = [false; 16];
        let mut reads = [None; 2];
        let mut slots = 0;
        let version = tokens.next().ok_or(Invalid)?;
        let stage = if VERTEX { 0xfffe0000 } else { 0xffff0000 };
        let model3 = version == (stage | 0x0300);
        if !model3 && version != (stage | 0x0200) {
            return Err(Invalid);
        }
        let temp_limit = if model3 { TEMP } else { 12 };
        let slot_limit = if model3 {
            512
        } else if VERTEX {
            256
        } else {
            64
        };
        words.try_reserve(128).map_err(|_| Memory)?;
        words.push(version);
        loop {
            let token = tokens.next().ok_or(Invalid)?;
            let op = token & 0xffff;
            let comment = op == COMMENT;
            let length = if comment {
                ((token >> 16) & 0x7fff) as usize
            } else {
                let control = if model3 && matches!(op, 41 | 45) {
                    0x00070000
                } else {
                    0
                };
                if token & (0xf0ff0000 & !control) != 0 {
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
            if token == END && writes.outputs[0] == 15 && flow.complete() {
                return Ok(Self {
                    words,
                    model3,
                    input_masks: if VERTEX { [0; 4] } else { varyings.masks },
                    code,
                    defs,
                    relative_defs: if VERTEX && flow.has_loops {
                        def_slots
                    } else {
                        Vec::new()
                    },
                    inputs: declarations,
                    outputs: writes.outputs,
                    has_loops: flow.has_loops,
                    reads,
                });
            }
            if model3 && flow::opcode(op) {
                flow.decode(
                    token,
                    args,
                    &mut code,
                    &mut slots,
                    &mut writes,
                    |token, temps| {
                        source::<VERTEX>(
                            token,
                            1,
                            temps,
                            true,
                            &varyings,
                            &declarations,
                            &def_slots,
                        )
                    },
                )?;
                if slots > slot_limit {
                    return Err(Invalid);
                }
                continue;
            }
            if !VERTEX && !model3 && writes.outputs[0] != 0 {
                return Err(Invalid);
            }
            if op == DCL && length == 2 && code.is_empty() {
                let file = register(args[1])?.0;
                if model3 && ((VERTEX && file == 6) || (!VERTEX && file == 1)) {
                    varyings.declare(VERTEX, semantic(args[0])?, args[1])?;
                    continue;
                }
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
                    (0x80000000, 0x90000000, _) if !model3 => {
                        varyings.declare(false, Semantic::Color(0), args[1])?;
                    }
                    (0x80000000, t @ 0xb0000000..=0xb0000001, 3 | 15) if !model3 => {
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
                if args[0] & !255 != 0xa00f0000 || i >= Self::constant_limit(model3) {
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
            let op = match op {
                1 => Op::Mov,
                2 => Op::Add,
                3 => Op::Sub,
                4 => Op::Mad,
                5 => Op::Mul,
                6 => Op::Rcp,
                7 => Op::Rsq,
                8 => Op::Dot3,
                9 => Op::Dot4,
                10 => Op::Min,
                11 => Op::Max,
                12 if VERTEX => Op::Less,
                13 if VERTEX => Op::AtLeast,
                17 if VERTEX => Op::Distance,
                18 => Op::Lerp,
                19 => Op::Frc,
                33 => Op::Cross,
                35 => Op::Abs,
                36 => Op::Normalize,
                88 if !VERTEX => Op::Select,
                90 if !VERTEX => Op::Dot2Add,
                TEXLD if !VERTEX && length == 3 => {
                    // Direct, unswizzled 2D reads. Resolve the semantic
                    // before choosing either the CPU or device sampler.
                    let coord = if model3 {
                        if args[1] & !15 != 0x90e40000 {
                            return Err(Invalid);
                        }
                        varyings
                            .slot((args[1] & 15) as usize, 3)?
                            .checked_sub(2)
                            .ok_or(Invalid)?
                    } else {
                        let i = (args[1] & 1) as usize;
                        if args[1] & !1 != 0xb0e40000 || !uv[i] {
                            return Err(Invalid);
                        }
                        i
                    };
                    let slot = (args[2] & 15) as usize;
                    if args[2] & !15 != 0xa0e40800 || !sampler[slot] {
                        return Err(Invalid);
                    }
                    let i = reads.iter().position(Option::is_none).ok_or(Invalid)?;
                    reads[i] = Some(Read { coord, slot });
                    Op::Sample(i)
                }
                _ => return Err(Invalid),
            };
            let arity = op.arity();
            if length < arity + 1 {
                return Err(Invalid);
            }
            let dst = args[0];
            let mask = ((dst >> 16) & 15) as u8;
            let saturate = dst & 0x00100000 != 0;
            if mask == 0 || dst & 0x0fe00000 != 0 || (VERTEX && !model3 && saturate) {
                return Err(Invalid);
            }
            let dest = match register(dst)? {
                (0, i) if i < temp_limit => i,
                (6, i) if VERTEX && model3 => OUT + varyings.slot(i, mask)?,
                (4, 0) if VERTEX && !model3 => OUT,
                (5, 0) if VERTEX && !model3 => OUT + 1,
                (6, i @ 0..=1) if VERTEX && !model3 => OUT + 2 + i,
                (8, 0) if !VERTEX && (model3 || (mask == 15 && matches!(op, Op::Mov))) => OUT,
                _ => return Err(Invalid),
            };
            let mut inputs = [Source::UNUSED; 3];
            // Model 3 charges texture and arithmetic instructions to
            // the same budget. Model 2 has a separate texture limit.
            let sample = matches!(op, Op::Sample(_));
            if model3 || !sample {
                slots += op.cost();
                if slots > slot_limit {
                    return Err(Invalid);
                }
            }
            if sample {
                if !model3 && mask != 15 {
                    return Err(Invalid);
                }
            } else {
                let mut operands = args[1..].iter();
                for i in 0..arity {
                    let arg = *operands.next().ok_or(Invalid)?;
                    // A relative source carries a second parameter token.
                    // Accept only c[aL + offset] inside a vertex LOOP.
                    let relative = arg & 0x2000 != 0;
                    if relative
                        && (!VERTEX
                            || !model3
                            || !flow.indexed()
                            || operands.next() != Some(&0xf0e40800))
                    {
                        return Err(Invalid);
                    }
                    inputs[i] = source::<VERTEX>(
                        arg & !0x2000,
                        op.reads(i, mask, arg)?,
                        &writes.temps,
                        model3,
                        &varyings,
                        &declarations,
                        &def_slots,
                    )?;
                    if relative {
                        if !matches!(
                            inputs[i].register,
                            Register::Constant(_) | Register::Defined(_)
                        ) {
                            return Err(Invalid);
                        }
                        inputs[i].register = Register::Relative((arg & 0x7ff) as usize);
                    }
                    if matches!(op, Op::Cross | Op::Normalize)
                        && (dest >= OUT
                            || matches!(inputs[i].register, Register::Temp(t) if t==dest))
                    {
                        return Err(Invalid);
                    }
                }
                if operands.next().is_some() {
                    return Err(Invalid);
                }
            }
            if dest >= OUT {
                writes.outputs[dest - OUT] |= mask;
            } else {
                writes.temps[dest] |= mask;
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

    pub(crate) fn bounded<const N: usize>(&self, constants: &Constants<N>) -> bool {
        !self.has_loops || flow::bounded(&self.code, constants)
    }

    #[inline]
    fn evaluate<const N: usize>(
        &self,
        constants: &Constants<N>,
        input: impl Fn(Semantic) -> Vector,
        samples: [Vector; 2],
    ) -> [Vector; 4] {
        let mut temps = [[0.0; 4]; TEMP + 4];
        let mut cursor = flow::Cursor::default();
        loop {
            let read = |s: Source, address: i32| -> Vector {
                let vector = match s.register {
                    Register::Temp(i) => temps[i],
                    Register::Input(semantic) => input(semantic),
                    Register::Constant(i) => constants.float[i],
                    Register::Defined(i) => self.defs[i],
                    Register::Relative(base) => {
                        let i = (base as i32 + address) as usize;
                        match self.relative_defs.get(i).copied().flatten() {
                            Some(slot) => self.defs[slot],
                            None => constants.float.get(i).copied().unwrap_or([0.; 4]),
                        }
                    }
                };
                s.apply(vector)
            };
            let Some(inst) = cursor
                .next(&self.code, constants, |s| Some(read(s, 0)[0]))
                .expect("all operands are available in the interpreter")
            else {
                break;
            };
            let result = match inst.op {
                Op::Sample(i) => samples[i],
                op => op.arithmetic(|i| read(inst.inputs[i], cursor.address)),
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

/// One factor can use the RGBA interpolation planes independently of
/// both texture coordinate pairs. Constants stay in shader channel order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tint {
    Diffuse(u8),
    Constant(Vector),
}

impl Tint {
    pub(crate) fn rgba(self, color: Vector) -> Vector {
        match self {
            Self::Constant(value) => value,
            Self::Diffuse(mask) => {
                core::array::from_fn(|i| color[usize::from(mask >> (2 * i) & 3)])
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Modulation {
    Single(Tint),
    /// Multiply this TEXLD result first. The other sample enters last.
    Before(usize, Tint),
    After(Tint),
}

impl Program<false> {
    /// Match full-channel products with one color input. The program
    /// may reuse a TEXLD destination as the MUL accumulator or write
    /// oC0 directly. Track each value before overwriting its destination.
    pub(crate) fn modulation(&self, constants: &PixelConstants) -> Option<Modulation> {
        #[derive(Clone, Copy)]
        enum Value {
            Sample(usize),
            Color(Tint),
            Tinted(usize, Tint),
            Pair,
            Result(Modulation),
        }
        use Value::*;
        let mut temps = [None; TEMP + 1];
        let mut cursor = flow::Cursor::default();
        loop {
            let read = |s: Source| match s.register {
                Register::Temp(i) => match temps[i]? {
                    Color(Tint::Constant(v)) => Some(Color(Tint::Constant(s.apply(v)))),
                    value if s.swizzle == 0xe4 && !s.negate && !s.absolute => Some(value),
                    _ => None,
                },
                Register::Input(Semantic::Color(0)) if !s.negate && !s.absolute => {
                    Some(Color(Tint::Diffuse(s.swizzle)))
                }
                Register::Constant(i) => Some(Color(Tint::Constant(s.apply(constants.float[i])))),
                Register::Defined(i) => Some(Color(Tint::Constant(s.apply(self.defs[i])))),
                _ => None,
            };
            let Some(inst) = cursor
                .next(&self.code, constants, |s| match read(s)? {
                    Color(Tint::Constant(value)) => Some(value[0]),
                    _ => None,
                })
                .ok()?
            else {
                break;
            };
            if inst.mask != 15 || inst.saturate {
                return None;
            }
            // Full-register expressions with only constant operands
            // can be evaluated once per draw. Keep sample-dependent
            // arithmetic subject to the device's exact product rules.
            if !matches!(inst.op, Op::Sample(_)) {
                let mut operands = [[0.; 4]; 3];
                let uniform = (0..inst.op.arity()).all(|i| {
                    if let Some(Color(Tint::Constant(v))) = read(inst.inputs[i]) {
                        operands[i] = v;
                        true
                    } else {
                        false
                    }
                });
                if uniform {
                    let v = inst.op.arithmetic(|i| operands[i]);
                    temps[inst.dest] = Some(Color(Tint::Constant(v)));
                    continue;
                }
            }
            let [a, b, _] = inst.inputs;
            let value = match inst.op {
                Op::Sample(i) => Sample(i),
                Op::Mov => read(a)?,
                Op::Mul => match (read(a)?, read(b)?) {
                    (Sample(i), Color(k)) | (Color(k), Sample(i)) => Tinted(i, k),
                    (Sample(i), Sample(j)) if i != j => Pair,
                    (Tinted(i, k), Sample(j)) | (Sample(j), Tinted(i, k)) if i != j => {
                        Result(Modulation::Before(i, k))
                    }
                    (Pair, Color(k)) | (Color(k), Pair) => Result(Modulation::After(k)),
                    _ => return None,
                },
                _ => return None,
            };
            temps[inst.dest] = Some(value);
        }
        let (draw, factor) = match temps[OUT]? {
            Sample(0) if self.reads[1].is_none() => {
                return Some(Modulation::Single(Tint::Constant([1.; 4])));
            }
            Tinted(0, k) if self.reads[1].is_none() => (Modulation::Single(k), k),
            Result(m @ (Modulation::Before(_, k) | Modulation::After(k))) => (m, k),
            _ => return None,
        };
        if let Tint::Constant(value) = factor
            && !value
                .iter()
                .all(|&x| x == 0. || x.is_normal() && (0.0..=1.0).contains(&x))
        {
            return None;
        }
        Some(draw)
    }

    /// FXC may split ps_2_0 swizzled operations into masked scalar
    /// writes. Read all sources before merging the destination lanes.
    pub(crate) fn pixel_expression(
        &self,
        constants: &PixelConstants,
    ) -> Option<deados_softgl::PixelExpr> {
        use deados_softgl::{PixelExpr, PixelOp};
        let mut temps: [Option<PixelExpr>; TEMP + 1] = [None; TEMP + 1];
        let mut cursor = flow::Cursor::default();
        while let Some(inst) = cursor
            .next(&self.code, constants, |s| {
                let v = match s.register {
                    Register::Constant(i) => constants.float[i],
                    Register::Defined(i) => self.defs[i],
                    _ => return None,
                };
                Some(s.apply(v)[0])
            })
            .ok()?
        {
            if inst.saturate {
                return None;
            }
            let read = |s: Source| match s.register {
                Register::Temp(i) if !s.absolute => {
                    let v = temps[i]?.swizzle(s.swizzle);
                    if s.negate { v.negated() } else { Some(v) }
                }
                Register::Constant(i) => Some(PixelExpr::constant(s.apply(constants.float[i]))),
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
