//! Bounded Shader Model 4.x interpreter. Decode the public DXBC container,
//! signature records and tokenized instructions once at shader creation.
//! Graphics preserves integer bits in float4 lanes until an explicit conversion.
#[path = "program/arithmetic.rs"]
mod arithmetic;
#[path = "program/compute.rs"]
mod compute;
#[path = "program/cube.rs"]
pub(super) mod cube;
#[path = "program/loops.rs"]
mod loops;
#[path = "program/transcendental.rs"]
mod transcendental;
#[path = "pipeline/vertex.rs"]
pub(super) mod vertex;
use alloc::vec::Vec;
use arithmetic::{
    Modifier, compare, dot, dot_mask, integer, integer_mad, integer_pair, min_max, root, rounding,
    saturate,
};
pub(super) use compute::{Compute, INPUTS};

#[derive(Debug)]
pub(super) enum ShaderError {
    Invalid,
    Memory,
}
use vertex::{BufferKind, TypedBuffer};
pub(super) type Vector = [f32; 4];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TextureKind {
    Flat,
    Array,
    Cube,
    CubeArray,
}

impl TextureKind {
    pub fn is_cube(self) -> bool {
        matches!(self, Self::Cube | Self::CubeArray)
    }

    fn coordinate_mask(self) -> u8 {
        match self {
            Self::Flat => 3,
            Self::Array | Self::Cube => 7,
            Self::CubeArray => 15,
        }
    }
}

pub(super) const GRAPHICS_SLOTS: usize = u128::BITS as usize;
pub(super) const SAMPLERS: usize = u16::BITS as usize;
pub(super) const CBUFFERS: usize = 14;
const CONSTANT_VECTORS: usize = 4096;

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
fn vdiv(a: Vector, b: Vector) -> Vector {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        let va = core::mem::transmute::<Vector, __m128>(a);
        let vb = core::mem::transmute::<Vector, __m128>(b);
        core::mem::transmute::<__m128, Vector>(_mm_div_ps(va, vb))
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        [a[0] / b[0], a[1] / b[1], a[2] / b[2], a[3] / b[3]]
    }
}

#[inline(always)]
fn vflush(v: Vector) -> Vector {
    v.map(|x| f32::from_bits(arithmetic::flush(x.to_bits())))
}

#[inline(always)]
fn vand(a: Vector, b: Vector) -> Vector {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    unsafe {
        let va = core::mem::transmute::<Vector, __m128>(a);
        let vb = core::mem::transmute::<Vector, __m128>(b);
        core::mem::transmute::<__m128, Vector>(_mm_and_ps(va, vb))
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        [
            f32::from_bits(a[0].to_bits() & b[0].to_bits()),
            f32::from_bits(a[1].to_bits() & b[1].to_bits()),
            f32::from_bits(a[2].to_bits() & b[2].to_bits()),
            f32::from_bits(a[3].to_bits() & b[3].to_bits()),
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
fn apply_swizzle(v: Vector, swizzle: u8) -> Vector {
    if swizzle == 0xe4 {
        v
    } else {
        [
            v[(swizzle & 3) as usize],
            v[((swizzle >> 2) & 3) as usize],
            v[((swizzle >> 4) & 3) as usize],
            v[((swizzle >> 6) & 3) as usize],
        ]
    }
}

#[inline(always)]
fn apply_source(v: Vector, s: Source) -> Vector {
    let out = apply_swizzle(v, s.swizzle);
    match s.modifier {
        Modifier::None => out,
        Modifier::Neg => vneg(out),
        m => out.map(|v| f32::from_bits(m.apply(v.to_bits()))),
    }
}

#[inline(always)]
fn write_masked(dst: &mut Vector, value: Vector, mask: u8) {
    if mask == 15 {
        *dst = value;
    } else {
        if mask & 1 != 0 {
            dst[0] = value[0];
        }
        if mask & 2 != 0 {
            dst[1] = value[1];
        }
        if mask & 4 != 0 {
            dst[2] = value[2];
        }
        if mask & 8 != 0 {
            dst[3] = value[3];
        }
    }
}

pub(super) enum Lod {
    Explicit(f32),
    Gradients {
        dx: [f32; 2],
        dy: [f32; 2],
        bias: f32,
    },
}

pub(super) enum TextureRead {
    // Return numeric dimensions. RESINFO converts and swizzles them
    // after the lookup, including for a null binding.
    Dimensions(u32),
    Load([u32; 4]),
    LoadSample([u32; 3], u32),
    Samples,
    Sample {
        sampler: usize,
        reference: Option<f32>,
        uv: [f32; 2],
        // The array index is independent of the projected cube face.
        slice: f32,
        face: usize,
        offset: [i8; 2],
        lod: Lod,
    },
}
// RESINFO mode conversion precedes the resource swizzle. The layer
// count and mip count are never reciprocated, even for an array.
fn dimensions(size: Vector, mode: u8) -> Vector {
    match mode {
        1 => [1. / size[0], 1. / size[1], size[2], size[3]],
        2 => size.map(|v| f32::from_bits(v as u32)),
        _ => size,
    }
}

// VS input/output and GS input expand from 16 to 32 at SM4.1. GS output
// and PS input already have 32 registers at SM4.0. Each pixel color
// register maps directly to the same output-merger slot in both models.
pub(super) const IO_REGISTERS: usize = 32;
pub(super) const RENDER_TARGETS: usize = 8;
pub(super) type Registers = [Vector; IO_REGISTERS];
pub(super) const ZERO: Registers = [[0.; 4]; IO_REGISTERS];

// A graphics constant operand fits in Source::index. Its upper four bits
// select the buffer and the low twelve select a 16-byte vector.
const _: () = assert!(CBUFFERS * CONSTANT_VECTORS <= u16::MAX as usize + 1);
pub(super) type ConstantBuffers<'a> = [&'a [Vector]; CBUFFERS];

pub(super) trait ConstantSource {
    fn constant(&self, address: u16) -> Vector;
}

impl ConstantSource for ConstantBuffers<'_> {
    #[inline]
    fn constant(&self, address: u16) -> Vector {
        let address = address as usize;
        // The shader declaration can be larger than the bound resource.
        self[address / CONSTANT_VECTORS]
            .get(address % CONSTANT_VECTORS)
            .copied()
            .unwrap_or([0.; 4])
    }
}

// The standalone shader comparisons supply only a small b0.
impl<const N: usize> ConstantSource for [Vector; N] {
    fn constant(&self, address: u16) -> Vector {
        self.get(address as usize).copied().unwrap_or([0.; 4])
    }
}

#[derive(Default, Copy, Clone, PartialEq, Eq)]
pub(super) struct Semantic {
    pub name: [u8; 32],
    pub index: u32,
    pub system: u32,
    component: u8,
    mask: u8,
}

const TARGET_INDEX: u32 = 4;
const VIEWPORT_INDEX: u32 = 5;
const VERTEX_ID: u32 = 6;
const PRIMITIVE_ID: u32 = 7;
const INSTANCE_ID: u32 = 8;
const FRONT_FACE: u32 = 9;
const SAMPLE_INDEX: u32 = 10;
const TARGET_NAME: &[u8] = b"SV_RENDERTARGETARRAYINDEX";
const VIEWPORT_NAME: &[u8] = b"SV_VIEWPORTARRAYINDEX";
const PRIMITIVE_NAME: &[u8] = b"SV_PRIMITIVEID";

// FXC can pack scalar system values in one register. Their
// components stay independent for linkage, declarations and stream output.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Channel {
    pub reg: u8,
    pub lane: u8,
}

impl Channel {
    fn mask(self) -> u8 {
        1 << self.lane
    }

    pub(super) fn read(self, registers: &[Vector]) -> u32 {
        registers[self.reg as usize][self.lane as usize].to_bits()
    }

    pub(super) fn broadcast(self, pixels: &mut [Registers; 4], value: u32) {
        for pixel in pixels {
            pixel[self.reg as usize][self.lane as usize] = f32::from_bits(value);
        }
    }
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct Signature {
    // Keep the first field of each register directly accessible to the
    // input assembler and rasterizer. Between stages, up to three more
    // semantics can share its remaining components.
    pub values: [Option<Semantic>; IO_REGISTERS],
    // Most signatures have no extra fields. Store only the ones present.
    packed: Vec<(usize, Semantic)>,
    // One bit per PS register containing ordinary constant-interpolation
    // fields. Rasterizer-generated channels are written separately.
    pub flat: u32,
    pub layer: Option<Channel>,
    pub viewport: Option<Channel>,
    // The GS reads a dedicated vPrim register. Its output and the PS
    // input instead use one component of an ordinary register.
    pub primitive: Option<Channel>,
    pub vprim: bool,
    // Rasterizer-generated inputs do not require a matching output in
    // the preceding stage, even when it uses the same register number.
    pub front: Option<Channel>,
    pub sample: Option<Channel>,
    // oMask and oDepth are independent scalars outside the color registers.
    pub coverage: bool,
    pub depth: bool,
}

impl Signature {
    fn fields(&self, reg: usize) -> impl Iterator<Item = &Semantic> {
        self.values[reg].iter().chain(
            self.packed
                .iter()
                .filter_map(move |(r, s)| (*r == reg).then_some(s)),
        )
    }

    fn field(&self, name: [u8; 32], index: u32) -> Option<(usize, &Semantic)> {
        (0..IO_REGISTERS).find_map(|reg| {
            self.fields(reg)
                .find(|s| s.name == name && s.index == index)
                .map(|s| (reg, s))
        })
    }

    // Declarations can read a subset of a field. In particular FXC
    // can emit separate dcl_input_ps instructions for vN.x and vN.w.
    fn input_field(&self, reg: usize, system: u32, mask: u8) -> Option<&Semantic> {
        self.fields(reg)
            .find(|s| s.system == system && mask & !s.mask == 0)
    }

    // The assembler and GS put the leading vertex first, including on
    // odd strip triangles. Preserve the bits before the clipper can
    // replace that vertex or wireframe can select a different edge.
    pub(super) fn apply_flat(&self, vertices: &mut [Registers; 3]) {
        let mut mask = self.flat;
        while mask != 0 {
            let r = mask.trailing_zeros() as usize;
            vertices[1][r] = vertices[0][r];
            vertices[2][r] = vertices[0][r];
            mask &= mask - 1;
        }
    }

    pub(super) fn links(&self, outputs: &Self, from_geometry: bool) -> bool {
        (self.layer.is_none() || self.layer == outputs.layer)
            && (self.viewport.is_none() || self.viewport == outputs.viewport)
            && (!from_geometry || self.primitive.is_none() || self.primitive == outputs.primitive)
            && (0..IO_REGISTERS).all(|reg| {
                self.fields(reg)
                    .all(|input| outputs.fields(reg).any(|o| o == input))
            })
    }

    fn masks(&self) -> [u8; IO_REGISTERS] {
        let mut masks = core::array::from_fn(|r| self.fields(r).fold(0, |m, s| m | s.mask));
        for c in [self.layer, self.viewport, self.primitive]
            .into_iter()
            .flatten()
        {
            masks[c.reg as usize] |= c.mask();
        }
        masks
    }

    fn index_mask(&self, reg: usize, system: u32) -> Option<u8> {
        let c = match system {
            TARGET_INDEX => self.layer?,
            VIEWPORT_INDEX => self.viewport?,
            _ => return None,
        };
        (reg == c.reg as usize).then_some(c.mask())
    }

    // Stream-output components are relative to the named semantic.
    pub(super) fn stream_field(&self, name: [u8; 32], index: u32) -> Option<(usize, u8, u8)> {
        if index == 0 {
            let channel = match name.split(|b| *b == 0).next()? {
                TARGET_NAME => self.layer,
                VIEWPORT_NAME => self.viewport,
                PRIMITIVE_NAME => self.primitive,
                _ => None,
            };
            if let Some(c) = channel {
                return Some((c.reg as usize, c.lane, 1));
            }
        }
        let (reg, s) = self.field(name, index)?;
        Some((
            reg,
            s.mask.trailing_zeros() as u8,
            s.mask.count_ones() as u8,
        ))
    }
}

// Reserve a distinct source kind for each geometry input vertex. Kinds
// 6 and 7 already denote an immediate literal and SV_PrimitiveID.
const GS_INPUT: u8 = 8;
const INDEXED_CONSTANT: u8 = 3;
const INDEXED_IMMEDIATE: u8 = 4;

#[derive(Clone, Copy, Default)]
struct Source {
    kind: u8,
    index: u16,
    swizzle: u8,
    modifier: Modifier,
    // Both indexed constant sources read this temporary component.
    relative: Channel,
}

impl Source {
    fn indexed(self, temps: &[Vector], constants: &impl ConstantSource) -> Vector {
        // Add in the vector index dimension only. An out-of-range element
        // must never carry into the next slot or truncate to a valid index.
        let base = u32::from(self.index) % CONSTANT_VECTORS as u32;
        let element = base.wrapping_add(self.relative.read(temps));
        if element >= CONSTANT_VECTORS as u32 {
            return [0.; 4];
        }
        constants.constant(self.index - base as u16 + element as u16)
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Destination {
    #[default]
    Temp,
    Output,
    Coverage,
    Depth,
}

pub(super) struct ShaderOutputs<const N: usize> {
    pub registers: [Registers; N],
    pub coverage: [u32; N],
    pub depth: [f32; N],
    pub discarded: [bool; N],
}

#[derive(Clone, Copy, Default)]
struct Instruction {
    op: u8,
    test_nonzero: bool,
    saturate: bool,
    destination: Destination,
    mask: u8,
    index: u8,
    // Two-output instructions keep the first live destination above. If both
    // are live they share the write mask and must name distinct registers.
    second: Option<(Destination, u8)>,
    discard_first: bool,
    src: [Source; 3],
    // Relative first index of a geometry shader MOV source.
    vertex_index: Option<Channel>,
    // A switch and its labels form a backwards chain, independent of
    // instruction positions in enclosing and nested switches.
    next_label: Option<u16>,
    case_value: u32,
    resource: u8,
    sampler: u8,
    resource_swizzle: u8,
    resinfo_mode: u8,
    offset: [i8; 2],
}

impl Instruction {
    fn targets(&self) -> impl Iterator<Item = (Destination, usize)> {
        core::iter::once((self.destination, self.index))
            .chain(self.second)
            .map(|(kind, index)| (kind, usize::from(index)))
    }
}

const CODE_LIMIT: usize = 4096;
const TEMP_LIMIT: usize = 32;
const BRANCH_LIMIT: usize = 16;
// The embedded table and up to three literals per instruction share u16
// indices. Switch targets also fit without using the no-target sentinel.
const _: () = assert!(CONSTANT_VECTORS + CODE_LIMIT * 3 < u16::MAX as usize);

#[derive(Clone, Copy, Default)]
struct Writes {
    temps: [u8; TEMP_LIMIT],
    varying: [u8; TEMP_LIMIT],
    outputs: [u8; IO_REGISTERS],
    coverage: bool,
    depth: bool,
    emitted: u32,
    stopped: bool,
}

impl Writes {
    // Only paths that reach the join contribute to definite writes
    // and the remaining geometry vertex budget.
    fn join(self, other: Self) -> Self {
        if self.stopped {
            return other;
        }
        if other.stopped {
            return self;
        }
        Self {
            temps: core::array::from_fn(|i| self.temps[i] & other.temps[i]),
            varying: core::array::from_fn(|i| self.varying[i] | other.varying[i]),
            outputs: core::array::from_fn(|i| self.outputs[i] & other.outputs[i]),
            coverage: self.coverage && other.coverage,
            depth: self.depth && other.depth,
            emitted: self.emitted.max(other.emitted),
            stopped: false,
        }
    }

    fn varies(&self, source: Source, mask: u8, inputs: &Signature) -> bool {
        let i = source.index as usize;
        match source.kind {
            0 => self.varying[i] & compute::components(mask, source.swizzle) != 0,
            1 => inputs.values[i].is_some() && inputs.flat & (1 << i) == 0,
            INDEXED_CONSTANT | INDEXED_IMMEDIATE => {
                self.varying[source.relative.reg as usize] & source.relative.mask() != 0
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum BlockKind {
    #[default]
    If,
    Loop {
        body: usize,
    },
    Switch {
        start: usize,
    },
}

impl BlockKind {
    fn accepts_jump(self, is_break: bool) -> bool {
        match self {
            Self::If => false,
            Self::Loop { .. } => true,
            Self::Switch { .. } => is_break,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Block {
    kind: BlockKind,
    entry: Writes,
    // The true arm of an IF or all BREAK paths out of a loop or switch.
    exits: Option<Writes>,
    outer_varying: bool,
}

impl Block {
    fn add_exit(&mut self, writes: Writes) {
        if !writes.stopped {
            self.exits = Some(self.exits.map_or(writes, |prev| prev.join(writes)));
        }
    }
}

// A single-sample declaration uses 1. SM 4.1 also permits 0 for a
// Texture2DMS whose sample count is determined by the bound view.
struct SampleCounts([u8; GRAPHICS_SLOTS]);

impl Default for SampleCounts {
    fn default() -> Self {
        Self([1; GRAPHICS_SLOTS])
    }
}

#[derive(Default)]
pub(super) struct Program {
    pub inputs: Signature,
    pub outputs: Signature,
    // Vertices per input and output primitive. Only geometry shaders
    // declare these, independent of the maximum vertices per invocation.
    pub input_vertices: usize,
    pub output_vertices: usize,
    pub may_discard: bool,
    // A bit per input register. Perspective correction is independent
    // of the evaluation point (center, centroid or sample).
    pub sample_varyings: u32,
    pub centroid_varyings: u32,
    pub screen_linear: u32,
    // Ordinary PS inputs actually read, excluding unused signature fields.
    pub varyings: u32,
    // Only a declared pixel input needs the rasterizer's screen-space
    // position. FXC can keep an unused SV_Position in the signature.
    pub pixel_position: Option<usize>,
    pub position: usize,
    pub constants: u16,
    pub buffers: u128,
    signed_buffers: u128,
    unsigned_buffers: u128,
    pub textures: u128,
    pub comparison_textures: u128,
    pub samplers: u16,
    pub comparison_samplers: u16,
    arrays: u128,
    cubes: u128,
    counts: SampleCounts,
    temps: usize,
    // The immediate constant buffer precedes ordinary instruction literals.
    // Bound relative reads to that prefix even when later literals exist.
    immediate_count: usize,
    literals: Vec<Vector>,
    code: Vec<Instruction>,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn signature(
    data: &[u8],
    stage: u8,
    input: bool,
    model: u32,
    error: &mut ShaderError,
) -> Option<Signature> {
    let limit = match (stage, input, model) {
        (0, false, _) => RENDER_TARGETS,
        (1, _, 0x40) | (2, true, 0x40) => 16,
        _ => IO_REGISTERS,
    };
    let mut result = Signature::default();
    let mut occupied = [0u8; IO_REGISTERS];
    let count = word(data, 0)? as usize;
    // At most one field per lane, plus vPrim or the two scalar PS outputs.
    if count > limit * 4 + 2 || word(data, 4)? != 8 {
        return None;
    }
    for i in 0..count {
        let start = 8 + i * 24;
        let offset = word(data, start)? as usize;
        if offset < 8 + count * 24 {
            return None;
        }
        let text = data.get(offset..)?;
        let len = text.iter().take(32).position(|&b| b == 0)?;
        if len == 0 || !text[..len].is_ascii() {
            return None;
        }
        let mut name = [0; 32];
        name[..len].copy_from_slice(&text[..len]);
        name.make_ascii_uppercase();
        let component = u8::try_from(word(data, start + 12)?).ok()?;
        let sem = Semantic {
            name,
            index: word(data, start + 4)?,
            system: word(data, start + 8)?,
            component,
            mask: word(data, start + 20)? as u8,
        };
        let reg = word(data, start + 16)? as usize;
        let mask = sem.mask;
        if &name[..len] == PRIMITIVE_NAME && sem.system != PRIMITIVE_ID {
            return None;
        }
        // The GS signature assigns vPrim no per-vertex register.
        if stage == 2 && input && sem.system == PRIMITIVE_ID {
            if &name[..len] != PRIMITIVE_NAME
                || sem.index != 0
                || component != 1
                || reg != u32::MAX as usize
                || mask != 1
                || result.vprim
            {
                return None;
            }
            result.vprim = true;
            continue;
        }
        // FXC assigns both scalar pixel outputs register UINT_MAX in OSGN.
        let scalar_output = match &name[..len] {
            b"SV_COVERAGE" => Some((&mut result.coverage, 1)),
            b"SV_DEPTH" => Some((&mut result.depth, 3)),
            _ => None,
        };
        if let Some((present, ty)) = scalar_output {
            if stage != 0
                || input
                || sem.index != 0
                || sem.system != 0
                || reg != u32::MAX as usize
                || component != ty
                || mask != 1
                || *present
            {
                return None;
            }
            *present = true;
            continue;
        }
        let used = occupied[..limit].get_mut(reg)?;
        let scalar: Option<&[u8]> = match (stage, input, sem.system) {
            (1, true, VERTEX_ID) => Some(b"SV_VERTEXID"),
            (1, true, INSTANCE_ID) => Some(b"SV_INSTANCEID"),
            (2, false, TARGET_INDEX) | (0, true, TARGET_INDEX) => Some(TARGET_NAME),
            (2, false, VIEWPORT_INDEX) | (0, true, VIEWPORT_INDEX) => Some(VIEWPORT_NAME),
            (2, false, PRIMITIVE_ID) | (0, true, PRIMITIVE_ID) => Some(PRIMITIVE_NAME),
            (0, true, FRONT_FACE) => Some(b"SV_ISFRONTFACE"),
            (0, true, SAMPLE_INDEX) => Some(b"SV_SAMPLEINDEX"),
            (
                _,
                _,
                TARGET_INDEX | VIEWPORT_INDEX | VERTEX_ID | PRIMITIVE_ID | INSTANCE_ID | FRONT_FACE
                | SAMPLE_INDEX,
            ) => {
                return None;
            }
            _ => None,
        };
        let varying = sem.system == 0 && matches!((stage, input), (1, false) | (2, _) | (0, true));
        if let Some(expected) = scalar {
            if component != 1
                || sem.index != 0
                || &name[..len] != expected
                || mask > 8
                || !mask.is_power_of_two()
            {
                return None;
            }
        } else if stage == 1 && input {
            // UINT32, SINT32 and FLOAT32 vertex inputs occupy the low
            // lanes of separate registers. The IA format supplies the bits.
            if !matches!(component, 1..=3) || sem.system != 0 || !matches!(mask, 1 | 3 | 7 | 15) {
                return None;
            }
        } else if varying {
            // Ordinary VS/GS outputs and GS/PS inputs occupy a contiguous
            // range within one register, possibly starting above x.
            if !matches!(component, 1..=3)
                || !(1..=15).contains(&mask)
                || !matches!(mask >> mask.trailing_zeros(), 1 | 3 | 7 | 15)
            {
                return None;
            }
        } else if component != 3 || mask != 15 {
            return None;
        }
        // FXC can pack a generated scalar beside ordinary flat fields.
        // Their interpolation modes are checked at declaration time.
        if *used & mask != 0 {
            return None;
        }
        *used |= mask;
        if matches!(
            sem.system,
            TARGET_INDEX | VIEWPORT_INDEX | PRIMITIVE_ID | FRONT_FACE | SAMPLE_INDEX
        ) {
            let c = Channel {
                reg: reg as u8,
                lane: mask.trailing_zeros() as u8,
            };
            let index = match sem.system {
                TARGET_INDEX => &mut result.layer,
                VIEWPORT_INDEX => &mut result.viewport,
                PRIMITIVE_ID => &mut result.primitive,
                FRONT_FACE => &mut result.front,
                _ => &mut result.sample,
            };
            if index.replace(c).is_some() {
                return None;
            }
        } else {
            if scalar.is_some() && mask != 1 || result.field(sem.name, sem.index).is_some() {
                return None;
            }
            if result.values[reg].is_none() {
                result.values[reg] = Some(sem);
            } else {
                // Disjoint, nonempty masks bound the total to four fields per register.
                if result.packed.try_reserve(1).is_err() {
                    *error = ShaderError::Memory;
                    return None;
                }
                result.packed.push((reg, sem));
            }
        }
    }
    Some(result)
}

#[derive(Default)]
struct ConstantDeclarations {
    sizes: [usize; CBUFFERS],
    dynamic: u16,
    immediate_count: usize,
}

// CUSTOMDATA, class DCL_IMMEDIATE_CONSTANT_BUFFER. Unlike ordinary
// instructions its second word is the total word count including both headers.
const IMMEDIATE_BUFFER: u32 = 0x1835;

struct Tokens<'a>(&'a [u8]);
impl<'a> Tokens<'a> {
    fn instruction(&mut self) -> Option<(u32, Tokens<'a>)> {
        let token = self.next()?;
        if token & 0x7ff == 53 {
            if token != IMMEDIATE_BUFFER {
                return None;
            }
            let words = (self.next()? as usize).checked_sub(2)?;
            if words == 0 || words % 4 != 0 || words / 4 > CONSTANT_VECTORS {
                return None;
            }
            let (data, rest) = self.0.split_at_checked(words * 4)?;
            self.0 = rest;
            return Some((token, Tokens(data)));
        }
        Some((token, self.operands(((token >> 24) & 0x7f) as usize)?))
    }

    fn immediate_data(mut self, error: &mut ShaderError) -> Option<Vec<Vector>> {
        let mut data = Vec::new();
        if data.try_reserve_exact(self.0.len() / 16).is_err() {
            *error = ShaderError::Memory;
            return None;
        }
        while !self.0.is_empty() {
            let words = [self.next()?, self.next()?, self.next()?, self.next()?];
            data.push(words.map(f32::from_bits));
        }
        Some(data)
    }
    // A single SAMPLE_CONTROLS token for a 2D texture. Only
    // the signed four-bit U and V fields may be populated.
    fn texel_offset(&mut self, token: u32) -> Option<[i8; 2]> {
        if token >> 31 == 0 {
            return Some([0; 2]);
        }
        let controls = self.next()?;
        if !matches!(token & 0x7ff, 45 | 46 | 69..=74) || controls & !(0xff << 9) != 1 {
            return None;
        }
        Some([9, 13].map(|shift| (((controls >> shift) as i8) << 4) >> 4))
    }
    fn operands(&mut self, n: usize) -> Option<Tokens<'a>> {
        // A SAMPLE_D with a texel offset and two literal float4 gradients
        // alone needs 20 words. The opcode decoder consumes every operand.
        if !(1..=23).contains(&n) {
            return None;
        }
        let args = Tokens(self.0.get(..(n - 1) * 4)?);
        self.0 = &self.0[(n - 1) * 4..];
        Some(args)
    }
    fn next(&mut self) -> Option<u32> {
        let value = word(self.0, 0)?;
        self.0 = &self.0[4..];
        Some(value)
    }
    fn register(&mut self) -> Option<usize> {
        let i = self.next()? as usize;
        (i < IO_REGISTERS).then_some(i)
    }

    fn declare_constants(&mut self, constants: &mut [usize; CBUFFERS]) -> Option<usize> {
        if self.next()? != 0x208e46 {
            return None;
        }
        let slot = self.next()? as usize;
        let count = constants.get_mut(slot)?;
        let size = self.next()? as usize;
        if *count != 0 || size > CONSTANT_VECTORS {
            return None;
        }
        // A declared size of zero means unknown length (D3D11.3 §22.3.3).
        // Validate indices against the shader limit and reads against the binding.
        *count = if size == 0 { CONSTANT_VECTORS } else { size };
        Some(slot)
    }

    fn relative_temp(&mut self, temps: &[u8]) -> Option<Channel> {
        let token = self.next()?;
        let reg = self.next()? as usize;
        let lane = ((token >> 4) & 3) as u8;
        if token & !0x30 != 0x10000a || *temps.get(reg)? & (1 << lane) == 0 {
            return None;
        }
        Some(Channel {
            reg: reg as u8,
            lane,
        })
    }

    fn vector_index(
        &mut self,
        count: usize,
        representation: u32,
        temps: &[u8],
    ) -> Option<(usize, Option<Channel>)> {
        // Both buffer types accept immediate32, relative or their sum.
        let base = match representation {
            0 | 3 => self.next()? as usize,
            2 => 0,
            _ => return None,
        };
        if base >= count {
            return None;
        }
        let relative = if representation == 0 {
            None
        } else {
            Some(self.relative_temp(temps)?)
        };
        Some((base, relative))
    }

    fn constant_operand(
        &mut self,
        constants: &ConstantDeclarations,
        slot: usize,
        representation: u32,
        temps: &[u8],
        relative: &mut Channel,
    ) -> Option<(u8, usize)> {
        let (base, selector) =
            self.vector_index(*constants.sizes.get(slot)?, representation, temps)?;
        let index = slot * CONSTANT_VECTORS + base;
        let Some(selector) = selector else {
            return Some((2, index));
        };
        if constants.dynamic & (1 << slot) == 0 {
            return None;
        }
        *relative = selector;
        Some((INDEXED_CONSTANT, index))
    }

    fn immediate_operand(
        &mut self,
        constants: &ConstantDeclarations,
        token: u32,
        temps: &[u8],
        relative: &mut Channel,
    ) -> Option<(u8, usize)> {
        let (base, selector) = self.vector_index(constants.immediate_count, token >> 22, temps)?;
        if let Some(selector) = selector {
            *relative = selector;
            Some((INDEXED_IMMEDIATE, base))
        } else {
            // A fixed element is an ordinary literal for all fast paths.
            Some((6, base))
        }
    }

    // Predicates and scalar texture operands select exactly one component.
    fn scalar_source(
        &mut self,
        input_vertices: usize,
        input: &[u8; IO_REGISTERS],
        temps: &[u8],
        constants: &ConstantDeclarations,
        literals: &mut Vec<Vector>,
    ) -> Option<Source> {
        let token = self.next()?;
        let component = ((token >> 4) & 3) as u8;
        let mut relative = Channel::default();
        let (kind, index) = match token & !0x30 {
            0x4001 if token == 0x4001 => {
                let i = literals.len();
                literals.push([f32::from_bits(self.next()?); 4]);
                (6, i)
            }
            0x20800a | 0x420800a | 0x620800a => {
                let slot = self.next()? as usize;
                self.constant_operand(constants, slot, token >> 25, temps, &mut relative)?
            }
            0x10900a | 0x90900a | 0xd0900a => {
                self.immediate_operand(constants, token, temps, &mut relative)?
            }
            0x20100a => {
                let vertex = self.next()? as usize;
                let reg = self.register()?;
                if vertex >= input_vertices || input[reg] & (1 << component) == 0 {
                    return None;
                }
                (GS_INPUT + vertex as u8, reg)
            }
            0x10000a | 0x10100a if input_vertices == 0 || token & 0x1000 == 0 => {
                let i = self.next()? as usize;
                let is_input = token & 0x1000 != 0;
                let initialized = if is_input {
                    *input.get(i)?
                } else {
                    *temps.get(i)?
                };
                if initialized & (1 << component) == 0 {
                    return None;
                }
                (u8::from(is_input), i)
            }
            _ => return None,
        };
        Some(Source {
            kind,
            index: index as u16,
            swizzle: component,
            modifier: Modifier::None,
            relative,
        })
    }
}

fn container<'a>(
    blob: &'a [u8],
    stage: u8,
    level: u32,
    error: &mut ShaderError,
) -> Option<(Signature, Signature, Tokens<'a>, u32)> {
    if blob.get(..4)? != b"DXBC" || word(blob, 20)? != 1 || word(blob, 24)? as usize != blob.len() {
        return None;
    }
    let count = word(blob, 28)? as usize;
    if count > 32 {
        return None;
    }
    let (mut inputs, mut outputs, mut code) = (None, None, None);
    let mut ranges = [(0, 0); 32];
    for i in 0..count {
        let at = word(blob, 32 + i * 4)? as usize;
        let end = at + 8 + word(blob, at + 4)? as usize;
        if at < 32 + count * 4 || at % 4 != 0 || ranges[..i].iter().any(|&(a, b)| at < b && end > a)
        {
            return None;
        }
        ranges[i] = (at, end);
        let data = blob.get(at + 8..end)?;
        match &blob[at..at + 4] {
            b"ISGN" if inputs.is_none() => inputs = Some(data),
            b"OSGN" if outputs.is_none() => outputs = Some(data),
            b"SHDR" if stage != 5 && code.is_none() => code = Some(data),
            b"SHEX" if stage == 5 && code.is_none() => code = Some(data),
            b"RDEF" | b"STAT" | b"SDBG" | b"SPDB" => {}
            _ => return None,
        }
    }
    let code = code?;
    let mut stream = Tokens(code);
    let version = stream.next()?;
    if version >> 16 != u32::from(stage)
        || !matches!(
            (level, version & 0xffff),
            (0xa000, 0x40) | (0xa100, 0x40 | 0x41)
        )
        || stream.next()? as usize * 4 != code.len()
    {
        return None;
    }
    let model = version & 0xffff;
    let inputs = signature(inputs?, stage, true, model, error)?;
    let outputs = signature(outputs?, stage, false, model, error)?;
    Some((inputs, outputs, stream, model))
}

impl Program {
    // Only search the labels belonging to this switch, even when it
    // encloses another switch. None denotes DEFAULT in any position.
    fn label(&self, mut next: Option<u16>, key: Option<u32>) -> Option<usize> {
        while let Some(index) = next {
            let pc = usize::from(index);
            let ins = &self.code[pc];
            if (ins.op == 6).then_some(ins.case_value) == key {
                return Some(pc);
            }
            next = ins.next_label;
        }
        None
    }

    pub fn sample_frequency(&self) -> bool {
        self.inputs.sample.is_some() || self.sample_varyings != 0
    }

    // The single-sample shortcuts only interpolate perspective varyings.
    // Flat inputs must retain their exact bits through shading.
    pub fn perspective_inputs_only(&self) -> bool {
        self.inputs.flat == 0
            && self.inputs.layer.is_none()
            && self.inputs.viewport.is_none()
            && self.inputs.primitive.is_none()
            && self.inputs.front.is_none()
            && !self.sample_frequency()
            && self.screen_linear == 0
    }

    fn set_interpolation(&mut self, r: usize, mode: u32) {
        if matches!(mode, 3 | 5) {
            self.centroid_varyings |= 1 << r;
        } else if matches!(mode, 6 | 7) {
            self.sample_varyings |= 1 << r;
        }
        if matches!(mode, 4 | 5 | 7) {
            self.screen_linear |= 1 << r;
        }
    }

    // Triangles use two screen offsets and lines use a distance along
    // the segment. Both select the evaluation point per input register.
    pub fn interpolation_point<T>(&self, reg: usize, center: T, centroid: T, sample: T) -> T {
        if self.sample_varyings & (1 << reg) != 0 {
            sample
        } else if self.centroid_varyings & (1 << reg) != 0 {
            centroid
        } else {
            center
        }
    }

    pub fn is_array(&self, slot: usize) -> bool {
        self.arrays & (1u128 << slot) != 0
    }

    fn texture_kind(&self, slot: usize) -> TextureKind {
        match (self.cubes & (1u128 << slot) != 0, self.is_array(slot)) {
            (false, false) => TextureKind::Flat,
            (false, true) => TextureKind::Array,
            (true, false) => TextureKind::Cube,
            (true, true) => TextureKind::CubeArray,
        }
    }

    pub fn accepts_buffer(&self, slot: usize, kind: BufferKind) -> bool {
        let bit = 1u128 << slot;
        self.buffers & bit != 0
            && kind
                == if self.signed_buffers & bit != 0 {
                    BufferKind::Sint
                } else if self.unsigned_buffers & bit != 0 {
                    BufferKind::Uint
                } else {
                    BufferKind::Float
                }
    }

    pub fn accepts_texture(&self, slot: usize, kind: TextureKind, samples: u32) -> bool {
        let count = u32::from(self.counts.0[slot]);
        self.texture_kind(slot) == kind && (count == samples || count == 0 && samples > 1)
    }

    #[cfg(test)]
    pub fn parse(blob: &[u8], stage: u8) -> Option<Self> {
        Self::parse_for_level(blob, stage, 0xa100)
    }

    // The standalone triangle comparison and host tests use this option
    // interface. Device creation reports out-of-memory separately.
    #[allow(dead_code)]
    pub fn parse_for_level(blob: &[u8], stage: u8, level: u32) -> Option<Self> {
        Self::try_parse_for_level(blob, stage, level).ok()
    }

    pub fn try_parse_for_level(blob: &[u8], stage: u8, level: u32) -> Result<Self, ShaderError> {
        let mut error = ShaderError::Invalid;
        Self::decode(blob, stage, level, &mut error).ok_or(error)
    }

    fn decode(blob: &[u8], stage: u8, level: u32, error: &mut ShaderError) -> Option<Self> {
        if stage > 2 {
            return None;
        }
        let (inputs, outputs, mut stream, model) = container(blob, stage, level, error)?;
        if (inputs.sample.is_some() || outputs.coverage) && model != 0x41 {
            return None;
        }
        let mut program = Self {
            inputs,
            outputs,
            ..Self::default()
        };
        let geometry = stage == 2;
        let vertex = stage == 1;
        // FXC can declare the input register arrays before dcl_inputPrimitive.
        let mut array_vertices = 0;
        let mut limit = 0;
        let mut has_emit = false;
        let mut blocks = [Block::default(); BRANCH_LIMIT];
        let mut has_loop = false;
        let mut nesting = 0usize;
        let mut varying_flow = false;
        let mut varying_return = false;
        if stage != 0 {
            program.position = program
                .outputs
                .values
                .iter()
                .position(|s| s.is_some_and(|s| s.system == 1))?;
        } else {
            for (reg, entry) in program.outputs.values.iter().enumerate() {
                if let Some(s) = entry {
                    if s.name.split(|b| *b == 0).next()? != b"SV_TARGET"
                        || s.index != reg as u32
                        || s.system != 0
                    {
                        return None;
                    }
                }
            }
        }

        let mut input = [0u8; IO_REGISTERS];
        let mut interpolation = [0; IO_REGISTERS];
        let mut output = [0u8; IO_REGISTERS];
        let mut writes = Writes::default();
        let mut constants = ConstantDeclarations::default();
        let mut vprim_declared = false;
        let mut coverage_declared = false;
        let mut depth_declared = false;
        let required = program.outputs.masks();
        let mut temps = 0;
        let mut max_depth = 0;
        loop {
            let (token, mut args) = stream.instruction()?;
            if token == IMMEDIATE_BUFFER {
                if !program.code.is_empty() || !program.literals.is_empty() {
                    return None;
                }
                program.literals = args.immediate_data(error)?;
                constants.immediate_count = program.literals.len();
                continue;
            }
            let opcode = token & 0x7ff;
            let extended = token >> 31 != 0;
            let offset = args.texel_offset(token)?;
            let flags = (token >> 11) & 0x1fff;
            let float_comparison = matches!(opcode, 24 | 29 | 49 | 57);
            let comparison = float_comparison || matches!(opcode, 32..=34 | 39 | 79 | 80);
            let bitwise = matches!(opcode, 1 | 41 | 42 | 59 | 60 | 85 | 87);
            let arithmetic = matches!(opcode, 30 | 35..=38 | 40 | 78 | 81..=84);
            let saturatable = matches!(opcode,
                0 | 14..=17 | 25 | 26 | 47 | 50..=52 | 54..=56 | 64..=68 | 75 | 77
            );
            if flags != 0
                && !(saturatable && flags == 4)
                && !(matches!(opcode, 3 | 8 | 13 | 31 | 63) && flags == 0x80)
                && !(opcode == 61 && flags <= 2)
                && !(opcode == 111 && flags == 1)
                && !(opcode == 88 && matches!(flags & 31, 4 | 9))
                && !(matches!(opcode, 89 | 90) && flags == 1)
                && !(matches!(opcode, 98..=100) && flags == 1)
                && !(opcode == 100 && (matches!(flags, 4 | 5) || model == 0x41 && flags == 7))
                && !(opcode == 98 && model == 0x41 && matches!(flags, 6 | 7))
                && !(geometry && matches!((opcode, flags), (93, 1..=3 | 6 | 7) | (92, 1 | 3 | 5)))
                && !matches!(
                    (opcode, flags),
                    (106, 1) | (98, 2..=5) | (88, 1 | 3 | 6 | 8 | 10)
                )
            {
                return None;
            }
            let pc = program.code.len();
            let declaration = opcode >= 88 && opcode != 111;
            if declaration && pc != 0 {
                return None;
            }
            if pc != 0 && program.code[pc - 1].op == 76 && !matches!(opcode, 6 | 10 | 23) {
                return None;
            }
            // The final RET terminates decoding and has no interpreter slot.
            // Reserve all possible pushes before decoding the operands.
            if !declaration && !(opcode == 62 && stream.0.is_empty()) {
                if pc == CODE_LIMIT {
                    return None;
                }
                if program.code.try_reserve(1).is_err() || program.literals.try_reserve(3).is_err()
                {
                    *error = ShaderError::Memory;
                    return None;
                }
            }
            let mut instr = Instruction {
                op: opcode as u8,
                ..Instruction::default()
            };
            // RET and RETC can end an invocation here. Geometry outputs
            // are checked at each EMIT instead.
            if matches!(opcode, 62 | 63)
                && !geometry
                && (writes.outputs != required
                    || writes.coverage != program.outputs.coverage
                    || writes.depth != program.outputs.depth)
            {
                return None;
            }
            match opcode {
                106 => {} // global flags, allowRefactoring
                88 => {
                    if args.next()? != 0x107000 {
                        return None;
                    }
                    let slot = args.next()?;
                    let bit = 1u128.checked_shl(slot)?;
                    let returns = args.next()?;
                    if (program.buffers | program.textures) & bit != 0 {
                        return None;
                    }
                    match flags {
                        1 => {
                            match returns {
                                0x3333 => program.signed_buffers |= bit,
                                0x4444 => program.unsigned_buffers |= bit,
                                0x5555 => {}
                                _ => return None,
                            }
                            program.buffers |= bit;
                        }
                        _ if returns != 0x5555 => return None,
                        3 => program.textures |= bit,
                        6 | 8 | 10 => {
                            if flags == 10 && model != 0x41 {
                                return None;
                            }
                            program.textures |= bit;
                            if flags != 8 {
                                program.cubes |= bit;
                            }
                            if flags != 6 {
                                program.arrays |= bit;
                            }
                        }
                        _ if matches!(flags & 31, 4 | 9) => {
                            let count = flags >> 5;
                            if !matches!(count, 0 | 2 | 4 | 8 | 16)
                                || model == 0x40 && (count == 0 || stage != 0)
                            {
                                return None;
                            }
                            program.textures |= bit;
                            if flags & 31 == 9 {
                                program.arrays |= bit;
                            }
                            program.counts.0[slot as usize] = count as u8;
                        }
                        _ => return None,
                    }
                }
                90 => {
                    if args.next()? != 0x106000 {
                        return None;
                    }
                    let slot = args.next()?;
                    if slot as usize >= SAMPLERS || program.samplers & (1 << slot) != 0 {
                        return None;
                    }
                    program.samplers |= 1 << slot;
                    if flags == 1 {
                        program.comparison_samplers |= 1 << slot;
                    }
                }
                89 => {
                    let slot = args.declare_constants(&mut constants.sizes)?;
                    program.constants |= 1 << slot;
                    if flags == 1 {
                        constants.dynamic |= 1 << slot;
                    }
                }
                104 => {
                    temps = args.next()? as usize;
                    if temps > TEMP_LIMIT {
                        return None;
                    }
                }
                93 if geometry && program.input_vertices == 0 => {
                    program.input_vertices = match flags {
                        1..=3 => flags as usize,
                        6 => 4, // line with adjacency
                        7 => 6, // triangle with adjacency
                        _ => return None,
                    };
                }
                92 if geometry && program.output_vertices == 0 => {
                    program.output_vertices = match flags {
                        1 => 1, // point list
                        3 => 2, // line strip
                        5 => 3, // triangle strip
                        _ => return None,
                    };
                }
                94 if geometry && limit == 0 => {
                    limit = args.next()?;
                    if !(1..=12).contains(&limit) {
                        return None;
                    }
                }
                95 if geometry && args.0.len() == 4 => {
                    if args.next()? != 0xb000 || !program.inputs.vprim || vprim_declared {
                        return None;
                    }
                    vprim_declared = true;
                }
                95 | 97 if geometry => {
                    let operand = args.next()?;
                    let count = args.next()? as usize;
                    if operand & !0xf0 != 0x201002
                        || operand & 0xf0 == 0
                        || !matches!(count, 1..=4 | 6)
                        || array_vertices != 0 && array_vertices != count
                    {
                        return None;
                    }
                    array_vertices = count;
                    let r = args.register()?;
                    let system = if opcode == 97 {
                        if args.next()? != 1 {
                            return None;
                        }
                        1
                    } else {
                        0
                    };
                    let mask = ((operand >> 4) & 15) as u8;
                    program.inputs.input_field(r, system, mask)?;
                    if input[r] & mask != 0 {
                        return None;
                    }
                    input[r] |= mask;
                }
                9 | 19 | 20
                    if geometry
                        && program.input_vertices != 0
                        && program.output_vertices != 0
                        && limit > 0 =>
                {
                    if opcode != 9 {
                        if writes.emitted >= limit || writes.outputs != required {
                            return None;
                        }
                        has_emit |= !writes.stopped;
                        writes.emitted += 1;
                        writes.outputs = [0; IO_REGISTERS];
                    }
                }
                96 if vertex => {
                    // dcl_input_sgv vN.x, vertexID or instanceID
                    if args.next()? != 0x101012 {
                        return None;
                    }
                    let r = args.register()?;
                    let system = args.next()?;
                    if !matches!(system, VERTEX_ID | INSTANCE_ID)
                        || program.inputs.values[r]?.system != system
                        || input[r] != 0
                    {
                        return None;
                    }
                    input[r] = 1;
                }
                95 | 98 if !geometry => {
                    let operand = args.next()?;
                    // FXC can declare only the components consumed by a dot
                    // product, even for an ordinary float4 signature.
                    if (vertex && opcode != 95)
                        || (!vertex && (opcode != 98 || !matches!(flags, 1..=7)))
                        || operand & !0xf0 != 0x101002
                        || operand & 0xf0 == 0
                    {
                        return None;
                    }
                    let r = args.register()?;
                    let mask = ((operand >> 4) & 15) as u8;
                    let field = program.inputs.input_field(r, 0, mask)?;
                    if input[r] & mask != 0
                        || input[r] != 0 && (vertex || interpolation[r] != flags)
                        || !vertex && field.component != 3 && flags != 1
                    {
                        return None;
                    }
                    input[r] |= mask;
                    interpolation[r] = flags;
                    if !vertex {
                        program.varyings |= 1 << r;
                    }
                    if flags == 1 {
                        program.inputs.flat |= 1 << r;
                    }
                    program.set_interpolation(r, flags);
                }
                99 if stage == 0 && flags == 1 => {
                    // dcl_input_ps_sgv constant vN.component
                    let operand = args.next()?;
                    let r = args.register()?;
                    let c = match args.next()? {
                        PRIMITIVE_ID => program.inputs.primitive?,
                        FRONT_FACE => program.inputs.front?,
                        SAMPLE_INDEX if model == 0x41 => program.inputs.sample?,
                        _ => return None,
                    };
                    if r != c.reg as usize
                        || operand != (0x101002 | (u32::from(c.mask()) << 4))
                        || input[r] & c.mask() != 0
                        || !matches!(interpolation[r], 0 | 1)
                    {
                        return None;
                    }
                    interpolation[r] = 1;
                    input[r] |= c.mask();
                }
                100 if stage == 0 && matches!(flags, 4 | 5 | 7) => {
                    // dcl_input_ps_siv linear noperspective [centroid/sample],
                    // vN.mask, position. Only the declared components are readable.
                    let operand = args.next()?;
                    let r = args.register()?;
                    let mask = ((operand >> 4) & 15) as u8;
                    let semantic = program.inputs.values[r]?;
                    if args.next()? != 1
                        || semantic.system != 1
                        || semantic.index != 0
                        || semantic.name.split(|b| *b == 0).next()? != b"SV_POSITION"
                        || operand & !0xf0 != 0x101002
                        || mask == 0
                        || input[r] != 0
                        || program.pixel_position.is_some()
                    {
                        return None;
                    }
                    input[r] = mask;
                    program.pixel_position = Some(r);
                    program.set_interpolation(r, flags);
                }
                100 if stage == 0 && flags == 1 => {
                    // dcl_input_ps_siv constant vN.component, system value
                    let operand = args.next()?;
                    let r = args.register()?;
                    let mask = program.inputs.index_mask(r, args.next()?)?;
                    if operand != (0x101002 | (u32::from(mask) << 4))
                        || input[r] & mask != 0
                        || !matches!(interpolation[r], 0 | 1)
                    {
                        return None;
                    }
                    interpolation[r] = 1;
                    input[r] |= mask;
                }
                // Scalar outputs have no register index. The declaration
                // for oDepth carries a component count, unlike oMask.
                101 if args.0.len() == 4 => match args.next()? {
                    0xf000 if program.outputs.coverage && !coverage_declared => {
                        coverage_declared = true
                    }
                    0xc001 if program.outputs.depth && !depth_declared => depth_declared = true,
                    _ => return None,
                },
                102 if geometry => {
                    // dcl_output_sgv oN.component, primitiveID
                    let c = program.outputs.primitive?;
                    let operand = args.next()?;
                    let r = args.register()?;
                    if args.next()? != PRIMITIVE_ID
                        || r != c.reg as usize
                        || operand != (0x102002 | (u32::from(c.mask()) << 4))
                        || output[r] & c.mask() != 0
                    {
                        return None;
                    }
                    output[r] |= c.mask();
                }
                101 | 103 => {
                    let operand = args.next()?;
                    let r = args.register()?;
                    let system = if opcode == 103 { args.next()? } else { 0 };
                    let mask = ((operand >> 4) & 15) as u8;
                    let valid = match system {
                        0 if opcode == 101 => program
                            .outputs
                            .fields(r)
                            .any(|s| s.system == 0 && s.mask == mask),
                        1 if stage != 0 => r == program.position && mask == 15,
                        TARGET_INDEX | VIEWPORT_INDEX if geometry => {
                            program.outputs.index_mask(r, system)? == mask
                        }
                        _ => false,
                    };
                    if !valid || operand & !0xf0 != 0x102002 || output[r] & mask != 0 {
                        return None;
                    }
                    output[r] |= mask;
                }
                48 => {
                    *blocks.get_mut(nesting)? = Block {
                        kind: BlockKind::Loop { body: pc + 1 },
                        outer_varying: varying_flow,
                        ..Block::default()
                    };
                    nesting += 1;
                    has_loop = true;
                    // Loop exits make the entire body varying (D3D11 16.8.1).
                    varying_flow = true;
                    if geometry {
                        // EMIT invalidates outputs on the next iteration.
                        writes.outputs = [0; IO_REGISTERS];
                    }
                }
                22 => {
                    nesting = nesting.checked_sub(1)?;
                    let block = &blocks[nesting];
                    let BlockKind::Loop { body } = block.kind else {
                        return None;
                    };
                    writes = block.exits.unwrap_or(Writes {
                        stopped: true,
                        ..writes
                    });
                    // Even an exit at the top can see writes from a previous pass.
                    for ins in &program.code[body..pc] {
                        for (kind, reg) in ins.targets() {
                            if kind == Destination::Temp {
                                writes.varying[reg] |= ins.mask;
                            }
                        }
                    }
                    varying_flow = block.outer_varying || varying_return;
                }
                6 | 10 => {
                    let block = blocks[..nesting].last()?;
                    let BlockKind::Switch { start } = block.kind else {
                        return None;
                    };
                    // Adjacent labels can share a body. Executable code
                    // cannot fall through to a subsequent label (D3D11 22.7.18).
                    if !writes.stopped && !matches!(program.code[pc - 1].op, 6 | 10 | 76) {
                        return None;
                    }
                    let key = if opcode == 6 {
                        if args.next()? != 0x4001 {
                            return None;
                        }
                        Some(args.next()?)
                    } else {
                        None
                    };
                    if program.label(program.code[start].next_label, key).is_some() {
                        return None;
                    }
                    instr.case_value = key.unwrap_or_default();
                    instr.next_label = program.code[start].next_label.replace(pc as u16);
                    writes = block.entry;
                }
                23 => {
                    nesting = nesting.checked_sub(1)?;
                    let block = &mut blocks[nesting];
                    let BlockKind::Switch { start } = block.kind else {
                        return None;
                    };
                    // Without DEFAULT an unmatched selector keeps the entry state.
                    if program
                        .label(program.code[start].next_label, None)
                        .is_none()
                    {
                        block.add_exit(block.entry);
                    }
                    if let Some(exits) = block.exits {
                        writes = writes.join(exits);
                    }
                    varying_flow = block.outer_varying || varying_return;
                }
                2 | 3 | 7 | 8 | 13 | 31 | 63 | 76 if opcode != 13 || stage == 0 => {
                    instr.test_nonzero = flags != 0;
                    instr.src[0] = if matches!(opcode, 2 | 7) {
                        Source::default()
                    } else if vprim_declared && args.0.len() == 4 {
                        if args.next()? != 0xb001 {
                            return None;
                        }
                        Source {
                            kind: 7,
                            ..Source::default()
                        }
                    } else {
                        args.scalar_source(
                            program.input_vertices,
                            &input,
                            &writes.temps[..temps],
                            &constants,
                            &mut program.literals,
                        )?
                    };
                    if matches!(opcode, 2 | 3 | 7 | 8) {
                        let is_break = matches!(opcode, 2 | 3);
                        let block = blocks[..nesting]
                            .iter_mut()
                            .rfind(|b| b.kind.accepts_jump(is_break))?;
                        if is_break {
                            block.add_exit(writes);
                        }
                        if matches!(opcode, 2 | 7) {
                            writes.stopped = true;
                        }
                    } else if opcode == 13 {
                        program.may_discard = true;
                    } else if matches!(opcode, 31 | 76) {
                        *blocks.get_mut(nesting)? = Block {
                            kind: if opcode == 31 {
                                BlockKind::If
                            } else {
                                BlockKind::Switch { start: pc }
                            },
                            entry: writes,
                            outer_varying: varying_flow,
                            ..Block::default()
                        };
                        nesting += 1;
                        varying_flow |= writes.varies(instr.src[0], 1, &program.inputs);
                    } else {
                        // A varying return affects the rest of main, even
                        // beyond its enclosing ENDIFs (D3D11 16.8.1).
                        varying_return |=
                            varying_flow || writes.varies(instr.src[0], 1, &program.inputs);
                        varying_flow |= varying_return;
                    }
                }
                18 | 21 => {
                    let index = nesting.checked_sub(1)?;
                    let branch = &mut blocks[index];
                    if branch.kind != BlockKind::If {
                        return None;
                    }
                    if opcode == 18 {
                        if branch.exits.replace(writes).is_some() {
                            return None;
                        }
                        writes = branch.entry;
                    } else {
                        // Without ELSE the false path keeps the entry state.
                        writes = writes.join(branch.exits.unwrap_or(branch.entry));
                        varying_flow = branch.outer_varying || varying_return;
                        nesting = index;
                    }
                }
                62 if !stream.0.is_empty() => {
                    writes.stopped = true;
                    varying_return |= varying_flow;
                }
                62 => {
                    // A discard-only PS can control depth and stencil
                    // without declaring any output register.
                    if !args.0.is_empty()
                        || nesting != 0
                        || stage == 0
                            && !program.may_discard
                            && !program.outputs.coverage
                            && !program.outputs.depth
                            && required == [0; IO_REGISTERS]
                        || geometry
                            && (!has_emit
                                || array_vertices != 0 && array_vertices != program.input_vertices)
                        || vertex
                            && program
                                .inputs
                                .values
                                .iter()
                                .zip(input)
                                .any(|(s, mask)| s.is_some_and(|s| s.system != 0) && mask != 1)
                    {
                        return None;
                    }
                    program.temps = temps;
                    if has_loop {
                        loops::validate(&program, limit, max_depth, error)?;
                    }
                    // FXC can retain unused semantics in ISGN. Generate
                    // only inputs declared in the instruction stream.
                    let declared = |c: &Channel| input[c.reg as usize] & c.mask() != 0;
                    program.inputs.primitive = program.inputs.primitive.filter(declared);
                    program.inputs.front = program.inputs.front.filter(declared);
                    program.inputs.sample = program.inputs.sample.filter(declared);
                    program.immediate_count = constants.immediate_count;
                    return Some(program);
                }
                0
                | 1
                | 11
                | 12
                | 14..=17
                | 24
                | 25
                | 26
                | 27
                | 28
                | 29
                | 30
                | 32..=43
                | 45
                | 46
                | 47
                | 49
                | 50
                | 51
                | 52
                | 54
                | 55
                | 56
                | 57
                | 59
                | 60
                | 61
                | 64..=75
                | 77..=87
                | 111 => {
                    if stage != 0 && matches!(opcode, 11 | 12 | 69 | 70 | 73 | 74) {
                        return None;
                    }
                    if opcode == 111 && model != 0x41 {
                        return None;
                    }
                    let target = |dest: u32, args: &mut Tokens<'_>| {
                        if dest == 0xf001 {
                            return (coverage_declared
                                && flags == 0
                                && (comparison
                                    || bitwise
                                    || arithmetic
                                    || matches!(opcode, 54 | 55)))
                            .then_some((Destination::Coverage, 0, 1));
                        }
                        if dest == 0xc001 {
                            let allowed = saturatable || matches!(opcode, 43 | 86);
                            return (depth_declared && allowed).then_some((
                                Destination::Depth,
                                0,
                                1,
                            ));
                        }
                        let r = args.next()? as usize;
                        let mask = ((dest >> 4) & 15) as u8;
                        if mask == 0 {
                            return None;
                        }
                        let destination = match dest & !0xf0 {
                            0x102002 if *output.get(r)? & mask == mask => Destination::Output,
                            0x100002 if r < temps => Destination::Temp,
                            _ => return None,
                        };
                        Some((destination, r, mask))
                    };
                    let dual = matches!(opcode, 38 | 77 | 78 | 81);
                    let mut dest = args.next()?;
                    let discard_first = dual && dest == 0xd000;
                    if discard_first {
                        dest = args.next()?;
                    }
                    let (destination, r, mask) = target(dest, &mut args)?;
                    let mut second = None;
                    if dual && !discard_first {
                        let other = args.next()?;
                        if other != 0xd000 {
                            let (kind, reg, other_mask) = target(other, &mut args)?;
                            if mask != other_mask || (kind, reg) == (destination, r) {
                                return None;
                            }
                            second = Some((kind, reg as u8));
                        }
                    }
                    instr.index = r as u8;
                    instr.destination = destination;
                    instr.second = second;
                    instr.discard_first = discard_first;
                    instr.mask = mask;
                    instr.saturate = saturatable && flags == 4;
                    instr.offset = offset;
                    let sources = match opcode {
                        111 => 0,
                        11
                        | 12
                        | 25..=28
                        | 40
                        | 43
                        | 45
                        | 47
                        | 54
                        | 59
                        | 61
                        | 64..=72
                        | 74
                        | 75
                        | 77
                        | 86 => 1,
                        35 | 50 | 55 | 73 | 82 => 3,
                        _ => 2,
                    };
                    let mut read_mask = match opcode {
                        111 => {
                            // SAMPLE_INFO returns (sample count,0,0,0).
                            // The rasterizer operand is not a texture view.
                            let operand = args.next()?;
                            let slot = args.next()?;
                            let bit = 1u128.checked_shl(slot)?;
                            if program.textures & bit == 0 || program.counts.0[slot as usize] == 1 {
                                return None;
                            }
                            instr.resource = slot as u8;
                            instr.resource_swizzle = match operand {
                                v if v & !0xff0 == 0x107006 => (v >> 4) as u8,
                                v if v & !0x30 == 0x10700a => ((v >> 4) & 3) as u8 * 0x55,
                                _ => return None,
                            };
                            instr.resinfo_mode = if flags == 1 { 2 } else { 0 };
                            0
                        }
                        45 | 61 => {
                            // LD and RESINFO both end in a swizzled resource.
                            // Only LD accepts buffers or address offsets.
                            let end = args.0.len().checked_sub(8)?;
                            let (address, resource) = args.0.split_at(end);
                            args = Tokens(address);
                            let operand = word(resource, 0)?;
                            let slot = word(resource, 4)?;
                            let bit = 1u128.checked_shl(slot)?;
                            if operand & !0xff0 != 0x107006
                                || (program.buffers | program.textures) & bit == 0
                                || (extended || opcode == 61) && program.buffers & bit != 0
                                || opcode == 45
                                    && (program.counts.0[slot as usize] != 1
                                        || program.cubes & bit != 0)
                            {
                                return None;
                            }
                            instr.resource = slot as u8;
                            instr.resource_swizzle = (operand >> 4) as u8;
                            if opcode == 61 {
                                instr.resinfo_mode = flags as u8;
                                1 // mip level
                            } else if program.arrays & bit != 0 {
                                0xf // x, y, slice, mip
                            } else if program.textures & bit != 0 {
                                0xb // x, y, mip
                            } else {
                                1 // buffer index
                            }
                        }
                        46 | 69..=74 => 3,
                        _ => dot_mask(opcode, mask),
                    };
                    for (i, s) in instr.src[..sources].iter_mut().enumerate() {
                        let mut operand = args.next()?;
                        if (matches!(destination, Destination::Coverage | Destination::Depth)
                            || matches!(
                                second,
                                Some((Destination::Coverage | Destination::Depth, _))
                            ))
                            && !matches!(opcode, 15..=17)
                            && operand != 0x4001
                            && operand & 15 != 10
                        {
                            return None;
                        }
                        if operand & 0x80000000 != 0 {
                            let modifier = args.next()?;
                            if matches!(opcode, 30 | 35..=38 | 43) && modifier == 0x41 {
                                s.modifier = Modifier::IntegerNeg;
                            } else {
                                s.modifier = Modifier::float(modifier)?;
                                // MOVC tests the unmodified bits of its first source.
                                let allowed = match opcode {
                                    55 => i != 0,
                                    _ => {
                                        saturatable || float_comparison || matches!(opcode, 27 | 28)
                                    }
                                };
                                if !allowed {
                                    return None;
                                }
                            }
                            operand &= 0x7fffffff;
                        }
                        let sample_index = opcode == 46 && i == 1;
                        if sample_index && model == 0x40 && operand != 0x4001 {
                            return None;
                        }
                        // RESINFO and LD_MS indices require a scalar.
                        if (opcode == 61 || sample_index) && operand != 0x4001 && operand & 15 != 10
                        {
                            return None;
                        }
                        if operand == 0xb001 && vprim_declared && opcode == 54 {
                            // MOV can copy vPrim directly to an output or temporary.
                            s.kind = 7;
                        } else if (vertex
                            || matches!(opcode, 27 | 28 | 43 | 86)
                            || arithmetic
                            || destination == Destination::Depth
                            || saturatable
                            || comparison
                            || bitwise
                            || matches!(opcode, 45 | 46 | 61 | 69..=74))
                            && matches!(operand, 0x4001 | 0x4002)
                        {
                            let mut literal = [0.; 4];
                            if operand == 0x4001 {
                                literal = [f32::from_bits(args.next()?); 4];
                            } else {
                                for lane in &mut literal {
                                    *lane = f32::from_bits(args.next()?);
                                }
                                s.swizzle = 0xe4;
                            }
                            s.kind = 6;
                            s.index = program.literals.len() as u16;
                            program.literals.push(literal);
                        } else {
                            let file = match operand & 15 {
                                6 => {
                                    s.swizzle = (operand >> 4) as u8;
                                    operand & !0xff0
                                }
                                10 if operand & 0xfc0 == 0 => {
                                    s.swizzle = ((operand >> 4) & 3) as u8 * 0x55;
                                    (operand & !0xfff) | 6
                                }
                                _ => return None,
                            };
                            // v[rN.component][register]. Only a proven input
                            // vertex index may be used, with no relative offset.
                            if file == 0xa01006 && geometry && opcode == 54 {
                                if !blocks[..nesting]
                                    .iter()
                                    .any(|b| matches!(b.kind, BlockKind::Loop { .. }))
                                {
                                    return None;
                                }
                                instr.vertex_index =
                                    Some(args.relative_temp(&writes.temps[..temps])?);
                            }
                            let used = compute::components(
                                if sample_index { 1 } else { read_mask },
                                s.swizzle,
                            );
                            let (kind, index) = match file {
                                0x100006 => {
                                    let idx = args.next()? as usize;
                                    if idx >= temps || writes.temps[idx] & used != used {
                                        return None;
                                    }
                                    (0, idx)
                                }
                                0x201006 => {
                                    let idx = args.next()? as usize;
                                    let reg = args.register()?;
                                    if idx >= program.input_vertices || input[reg] & used != used {
                                        return None;
                                    }
                                    (GS_INPUT + idx as u8, reg)
                                }
                                0xa01006 | 0x101006 => {
                                    let reg = args.register()?;
                                    if input[reg] & used != used {
                                        return None;
                                    }
                                    match file {
                                        0xa01006 if instr.vertex_index.is_some() => (GS_INPUT, reg),
                                        0x101006 if !geometry => (1, reg),
                                        _ => return None,
                                    }
                                }
                                0x208006 | 0x4208006 | 0x6208006 => {
                                    let slot = args.next()? as usize;
                                    args.constant_operand(
                                        &constants,
                                        slot,
                                        file >> 25,
                                        &writes.temps[..temps],
                                        &mut s.relative,
                                    )?
                                }
                                0x109006 | 0x909006 | 0xd09006 => args.immediate_operand(
                                    &constants,
                                    file,
                                    &writes.temps[..temps],
                                    &mut s.relative,
                                )?,
                                _ => return None,
                            };
                            s.kind = kind;
                            s.index = index as u16;
                        }
                        // SM 4.x applies one shift count to every component.
                        if matches!(opcode, 41 | 42 | 85)
                            && i == 1
                            && compute::components(15, s.swizzle).count_ones() != 1
                        {
                            return None;
                        }
                        // LD_MS and SAMPLE place the view after the address.
                        // Only the former expects a multisampled resource.
                        if i == 0 && matches!(opcode, 46 | 69..=74) {
                            let operand = args.next()?;
                            let slot = args.next()?;
                            if operand & !0xff0 != 0x107006
                                || program.textures & 1u128.checked_shl(slot)? == 0
                                || (program.counts.0[slot as usize] != 1) != (opcode == 46)
                            {
                                return None;
                            }
                            // The declaration follows the address. Recheck
                            // every extra coordinate now, including the W
                            // index of a cube array. Gradients never use W.
                            let kind = program.texture_kind(slot as usize);
                            if kind.is_cube() {
                                if extended {
                                    return None;
                                }
                                read_mask |= 4;
                            }
                            if kind != TextureKind::Flat {
                                let used = compute::components(kind.coordinate_mask(), s.swizzle);
                                let idx = s.index as usize;
                                if s.kind == 0 && writes.temps[idx] & used != used
                                    || (s.kind == 1 || s.kind >= GS_INPUT)
                                        && input[idx] & used != used
                                {
                                    return None;
                                }
                            }
                            instr.resource = slot as u8;
                            instr.resource_swizzle = (operand >> 4) as u8;
                            if opcode == 46 {
                                continue; // scalar sample index follows
                            }
                            if args.next()? != 0x106000 {
                                return None;
                            }
                            let sampler = args.next()?;
                            let bit = 1u16.checked_shl(sampler)?;
                            let comparison = matches!(opcode, 70 | 71);
                            if program.samplers & bit == 0
                                || (program.comparison_samplers & bit != 0) != comparison
                            {
                                return None;
                            }
                            if comparison {
                                // SAMPLE_C and SAMPLE_C_LZ compare the red
                                // component only and replicate the result.
                                if operand != 0x107006 {
                                    return None;
                                }
                                program.comparison_textures |= 1u128 << slot;
                            }
                            instr.sampler = sampler as u8;
                        }
                    }
                    if matches!(opcode, 70..=72 | 74) {
                        // The comparison reference, explicit LOD and bias
                        // all use a scalar following the two bindings.
                        instr.src[1] = args.scalar_source(
                            program.input_vertices,
                            &input,
                            &writes.temps[..temps],
                            &constants,
                            &mut program.literals,
                        )?;
                    }
                    // D3D11 16.8.2 forbids derivatives of a shader temporary
                    // under varying flow, including implicit texture gradients.
                    if varying_flow
                        && matches!(opcode, 11 | 12 | 69 | 70 | 74)
                        && matches!(instr.src[0].kind, 0 | INDEXED_CONSTANT | INDEXED_IMMEDIATE)
                    {
                        return None;
                    }
                    // Both results depend on the same pre-write source registers.
                    let varying = stage == 0
                        && (varying_flow
                            || instr.src[..sources]
                                .iter()
                                .any(|&s| writes.varies(s, read_mask, &program.inputs))
                            || matches!(opcode, 70..=72 | 74)
                                && writes.varies(instr.src[1], 1, &program.inputs)
                            || matches!(opcode, 46 | 69..=74)
                                && program.arrays & (1u128 << instr.resource) != 0
                                && writes.varies(
                                    instr.src[0],
                                    program
                                        .texture_kind(instr.resource as usize)
                                        .coordinate_mask(),
                                    &program.inputs,
                                ));
                    for (kind, r) in instr.targets() {
                        match kind {
                            Destination::Coverage => writes.coverage = true,
                            Destination::Depth => writes.depth = true,
                            Destination::Output => writes.outputs[r] |= mask,
                            Destination::Temp => {
                                writes.varying[r] =
                                    (writes.varying[r] & !mask) | if varying { mask } else { 0 };
                                writes.temps[r] |= mask;
                            }
                        }
                    }
                }
                _ => return None,
            }
            if !args.0.is_empty() {
                return None;
            }
            if !declaration {
                program.code.push(instr);
                max_depth = max_depth.max(nesting);
            }
        }
    }

    fn indexed_immediate(&self, source: Source, temps: &[Vector]) -> Vector {
        let index = source
            .relative
            .read(temps)
            .wrapping_add(u32::from(source.index));
        self.literals[..self.immediate_count]
            .get(index as usize)
            .copied()
            .unwrap_or([0.; 4])
    }

    pub fn vertex_inputs(&self, vertex: u32, instance: u32) -> Registers {
        let mut input = ZERO;
        for (reg, semantic) in input.iter_mut().zip(&self.inputs.values) {
            reg[0] = match semantic.map(|s| s.system) {
                Some(VERTEX_ID) => f32::from_bits(vertex),
                Some(INSTANCE_ID) => f32::from_bits(instance),
                _ => continue,
            };
        }
        input
    }

    pub fn run_vertex(
        &self,
        input: &Registers,
        constants: &impl ConstantSource,
        buffers: &[Option<TypedBuffer<'_>>],
        texture: impl Fn(usize, TextureRead) -> Vector,
    ) -> Registers {
        self.execute(
            [core::slice::from_ref(input)],
            0,
            constants,
            buffers,
            texture,
            |_, _| None,
            |_| {},
        )
        .registers[0]
    }

    #[cfg(test)]
    pub fn run(&self, input: &Registers, constants: &impl ConstantSource) -> Registers {
        self.run_quad(&[*input; 4], constants, |_, _| [0.; 4])[0]
    }

    /// Only input registers are invariant under earlier instructions.
    /// The interpreter still handles masks, resource swizzles and all
    /// consumers of each result, including dependent texture reads.
    pub fn sample_inputs<'a>(
        &'a self,
        vertices: &'a [Registers; 3],
    ) -> impl Iterator<Item = (usize, (usize, usize, [[f32; 2]; 3], [i8; 2]))> + 'a {
        self.code
            .iter()
            .enumerate()
            // Only prefetch samples reached by every invocation.
            .take_while(|(_, instr)| !matches!(instr.op, 31 | 48 | 62 | 63 | 76))
            .filter_map(move |(pc, instr)| {
                let uv = instr.src[0];
                let slot = instr.resource as usize;
                if instr.op != 69
                    || uv.kind != 1
                    || uv.modifier != Modifier::None
                    || self.texture_kind(slot) != TextureKind::Flat
                {
                    return None;
                }
                let coords = vertices.each_ref().map(|v| {
                    core::array::from_fn(|i| {
                        v[uv.index as usize][((uv.swizzle >> (i * 2)) & 3) as usize]
                    })
                });
                Some((pc, (slot, instr.sampler as usize, coords, instr.offset)))
            })
    }

    /// Trace the pixel program through masked writes to one output.
    /// Only sampler reads and draw constants may contribute. Preserve
    /// the pre-write register until all sources have been read.
    pub fn pixel_expression(
        &self,
        constants: &impl ConstantSource,
    ) -> Option<deados_softgl::PixelExpr> {
        use deados_softgl::{PixelExpr, PixelOp};
        if self.may_discard
            || self.outputs.coverage
            || self.outputs.depth
            || self.outputs.values[1..].iter().any(Option::is_some)
        {
            return None;
        }
        // The expression shortcut has a smaller scratch file. Wider
        // programs use the ordinary quad interpreter.
        if self.temps > 4 {
            return None;
        }
        let mut temps: [Option<PixelExpr>; 4] = [None; 4];
        let mut output = None;
        for (pc, op) in self.code.iter().enumerate() {
            if op.saturate {
                return None;
            }
            let read = |s: Source| {
                let v = match s.kind {
                    0 => temps[s.index as usize]?,
                    2 => PixelExpr::constant(constants.constant(s.index)),
                    6 => PixelExpr::constant(self.literals[s.index as usize]),
                    _ => return None,
                }
                .swizzle(s.swizzle);
                match s.modifier {
                    Modifier::None => Some(v),
                    Modifier::Neg => v.negated(),
                    _ => None,
                }
            };
            let [a, b, c] = op.src;
            let value = match op.op {
                69 => PixelExpr::sample(pc).swizzle(op.resource_swizzle),
                54 => read(a)?,
                0 => read(a)?.binary(PixelOp::Add, read(b)?)?,
                56 => read(a)?.binary(PixelOp::Mul, read(b)?)?,
                50 => read(a)?
                    .binary(PixelOp::Mul, read(b)?)?
                    .binary(PixelOp::Add, read(c)?)?,
                _ => return None,
            };
            if op.destination == Destination::Output {
                if op.index != 0 {
                    return None;
                }
                output = Some(value.masked(output, op.mask)?);
            } else {
                let dst = &mut temps[op.index as usize];
                *dst = Some(value.masked(*dst, op.mask)?);
            }
        }
        output
    }

    /// A single SAMPLE with direct coordinates, optionally followed by
    /// a neutral constant tint. Preserve the DXBC texture and sampler slots.
    pub fn texture_input(
        &self,
        vertices: &[Registers; 3],
        constants: &impl ConstantSource,
    ) -> Option<(usize, usize, [[f32; 2]; 3])> {
        let code = self.code.as_slice();
        let sample = code.first()?;
        let (0, (slot, sampler, coords, [0, 0])) = self.sample_inputs(vertices).next()? else {
            return None;
        };
        if sample.mask != 15
            || sample.resource_swizzle != 0xe4
            || self.outputs.values[1..].iter().any(Option::is_some)
        {
            return None;
        }
        match code {
            [_] if sample.destination == Destination::Output && sample.index == 0 => {}
            [_, mul]
                if sample.destination == Destination::Temp
                    && mul.destination == Destination::Output
                    && mul.index == 0
                    && mul.mask == 15
                    && !mul.saturate
                    && mul.op == 56 =>
            {
                let [a, b, _] = mul.src;
                let (t, k) = if a.kind == 0 { (a, b) } else { (b, a) };
                if t.kind != 0
                    || t.index != u16::from(sample.index)
                    || t.modifier != Modifier::None
                    || t.swizzle != 0xe4
                    || k.kind != 2
                    || k.modifier != Modifier::None
                    || constants.constant(k.index) != [1.; 4]
                {
                    return None;
                }
            }
            _ => return None,
        }
        Some((slot, sampler, coords))
    }

    /// Lower an opaque varying copy or uniform tint to per-vertex RGB.
    /// Multiplication by a normal power of two preserves the significand.
    /// The caller checks common W, blending and exact plane coefficients.
    pub fn affine(
        &self,
        vertices: &[Registers; 3],
        constants: &impl ConstantSource,
    ) -> Option<[Vector; 3]> {
        let [op] = self.code.as_slice() else {
            return None;
        };
        if op.destination != Destination::Output
            || op.index != 0
            || op.mask != 15
            || op.saturate
            || self.outputs.values[1..].iter().any(Option::is_some)
        {
            return None;
        }
        let [a, b, _] = op.src;
        let (source, factor) = match op.op {
            54 if a.kind == 1 => (a, [1.; 4]),
            56 => {
                let (input, k) = if a.kind == 1 { (a, b) } else { (b, a) };
                if input.kind != 1 {
                    return None;
                }
                let scale = apply_source(
                    match k.kind {
                        2 => constants.constant(k.index),
                        6 => self.literals[k.index as usize],
                        _ => return None,
                    },
                    k,
                );
                if !scale
                    .iter()
                    .all(|v| v.is_finite() && v.to_bits() & 0x7f_ffff == 0)
                {
                    return None;
                }
                (input, scale)
            }
            _ => return None,
        };
        // Absolute value can change the slope inside the triangle.
        if matches!(source.modifier, Modifier::Abs | Modifier::NegAbs) {
            return None;
        }
        Some(vertices.map(|v| {
            let value = apply_source(v[source.index as usize], source);
            core::array::from_fn(|i| value[i] * factor[i])
        }))
    }

    // Pixel lanes are top-left, top-right, bottom-left, bottom-right.
    #[cfg(test)]
    pub fn run_quad(
        &self,
        input: &[Registers; 4],
        constants: &impl ConstantSource,
        texture: impl Fn(usize, TextureRead) -> Vector,
    ) -> [Registers; 4] {
        self.run_sampled_quad(input, constants, texture, |_, _| None)
            .registers
    }

    #[cfg(test)]
    pub fn run_sampled_quad(
        &self,
        input: &[Registers; 4],
        constants: &impl ConstantSource,
        texture: impl Fn(usize, TextureRead) -> Vector,
        sampled: impl Fn(usize, usize) -> Option<Vector>,
    ) -> ShaderOutputs<4> {
        self.run_pixel(input, constants, &[], texture, sampled)
    }

    pub fn run_pixel(
        &self,
        input: &[Registers; 4],
        constants: &impl ConstantSource,
        buffers: &[Option<TypedBuffer<'_>>],
        texture: impl Fn(usize, TextureRead) -> Vector,
        sampled: impl Fn(usize, usize) -> Option<Vector>,
    ) -> ShaderOutputs<4> {
        self.execute(
            input.each_ref().map(core::slice::from_ref),
            0,
            constants,
            buffers,
            texture,
            sampled,
            |_| {},
        )
    }

    #[cfg(test)]
    pub fn triangles(
        &self,
        input: &[Registers; 3],
        primitive_id: u32,
        constants: &impl ConstantSource,
        draw: impl FnMut([Registers; 3]) -> Option<()>,
    ) -> Option<()> {
        self.run_geometry(input, primitive_id, constants, &[], |_, _| [0.; 4], draw)
    }

    pub fn run_geometry(
        &self,
        input: &[Registers],
        primitive_id: u32,
        constants: &impl ConstantSource,
        buffers: &[Option<TypedBuffer<'_>>],
        texture: impl Fn(usize, TextureRead) -> Vector,
        mut draw: impl FnMut([Registers; 3]) -> Option<()>,
    ) -> Option<()> {
        let input = input.get(..self.input_vertices)?;
        let mut last = [ZERO; 2];
        let mut count = 0;
        let mut result = Some(());
        self.execute(
            [input],
            primitive_id,
            constants,
            buffers,
            texture,
            |_, _| None,
            |event| {
                let Some(vertex) = event else {
                    count = 0;
                    return;
                };
                if result.is_none() {
                    return;
                }
                // A cut discards any incomplete strip prefix. Preserve the
                // leading vertex when reversing odd triangles for both SO
                // and rasterization. The caller uses the first output_vertices entries.
                match self.output_vertices {
                    1 => result = draw([vertex, ZERO, ZERO]),
                    2 if count >= 1 => result = draw([last[(count - 1) % 2], vertex, ZERO]),
                    3 if count >= 2 => {
                        result = if count % 2 == 0 {
                            draw([last[0], last[1], vertex])
                        } else {
                            draw([last[1], vertex, last[0]])
                        };
                    }
                    _ => {}
                }
                last[count % 2] = vertex;
                count += 1;
            },
        );
        result
    }

    // Vertex and geometry invocations use one lane. Pixel invocations
    // advance a whole quad together, including uncovered helper pixels.
    fn execute<const N: usize>(
        &self,
        input: [&[Registers]; N],
        primitive_id: u32,
        constants: &impl ConstantSource,
        buffers: &[Option<TypedBuffer<'_>>],
        texture: impl Fn(usize, TextureRead) -> Vector,
        sampled: impl Fn(usize, usize) -> Option<Vector>,
        mut emit: impl FnMut(Option<Registers>),
    ) -> ShaderOutputs<N> {
        // Keep the common four-register path small. Wider programs
        // share the same interpreter and never allocate inside a draw.
        let mut small;
        let mut wide;
        let mut temps: [&mut [Vector]; N] = if self.temps <= 4 {
            small = [[[0.; 4]; 4]; N];
            small.each_mut().map(|file| file.as_mut_slice())
        } else {
            wide = [[[0.; 4]; TEMP_LIMIT]; N];
            wide.each_mut().map(|file| file.as_mut_slice())
        };
        let mut outputs = [ZERO; N];
        let mut coverage = [u32::MAX; N];
        let mut depth = [0.; N];
        let mut discarded = [false; N];
        let mut active = [true; N];
        // A lane waiting at a loop or switch boundary must not be reactivated
        // by an intervening ELSE or ENDIF. Returned lanes never resume.
        let mut running = [true; N];
        let mut parents = [[false; N]; BRANCH_LIMIT];
        let mut nesting = 0;
        #[derive(Clone, Copy)]
        struct Frame<const N: usize> {
            // A loop repeats at its first instruction. A switch remembers
            // the selected label before any arm can change the selector.
            loop_body: usize,
            target: [u16; N],
            exited: [bool; N],
            continued: [bool; N],
        }
        let empty = Frame {
            loop_body: 0,
            target: [u16::MAX; N],
            exited: [false; N],
            continued: [false; N],
        };
        let mut frames = [empty; BRANCH_LIMIT];
        let mut frame_depth = 0;
        // loops::validate bounded every back edge at shader creation.
        let mut cursor = 0;
        while cursor < self.code.len() {
            let pc = cursor;
            cursor += 1;
            let instr = &self.code[pc];
            let op = instr.op;
            if op == 48 {
                frames[frame_depth] = Frame {
                    loop_body: cursor,
                    ..empty
                };
                frame_depth += 1;
                continue;
            }
            if matches!(op, 6 | 10) {
                let frame = &frames[frame_depth - 1];
                // Consecutive labels share the same body.
                for i in 0..N {
                    active[i] |= frame.target[i] == pc as u16;
                }
                continue;
            }
            if matches!(op, 22 | 23) {
                let frame = &mut frames[frame_depth - 1];
                if op == 22 {
                    for i in 0..N {
                        active[i] |= frame.continued[i];
                        running[i] |= frame.continued[i];
                    }
                    if active.contains(&true) {
                        frame.continued = [false; N];
                        cursor = frame.loop_body;
                        continue;
                    }
                }
                for i in 0..N {
                    active[i] |= frame.exited[i];
                    running[i] |= frame.exited[i];
                }
                frame_depth -= 1;
                continue;
            }
            if op == 18 {
                let parent = parents[nesting - 1];
                active = core::array::from_fn(|i| running[i] && parent[i] && !active[i]);
                continue;
            }
            if op == 21 {
                nesting -= 1;
                active = core::array::from_fn(|i| running[i] && parents[nesting][i]);
                continue;
            }
            if matches!(op, 9 | 19 | 20) {
                if !active[0] {
                    continue;
                }
                if op != 9 {
                    emit(Some(outputs[0]));
                }
                if op != 19 {
                    emit(None);
                }
                continue;
            }
            let [a, b, c] = instr.src;
            let dst_idx = instr.index as usize;
            let mask = instr.mask;
            let to_output = instr.destination == Destination::Output;

            // Fast vector arithmetic / move paths: hoist op dispatch outside pixel & lane loops
            // and write in-place since non-derivative ops only read this pixel's registers.
            if matches!(
                op,
                0 | 1 | 14..=17 | 24..=30 | 32..=43 | 47 | 49..=52 | 54..=57
                    | 59 | 60 | 64..=68 | 75 | 77..=87
            ) {
                let const_a = match (a.kind, instr.vertex_index) {
                    (2, _) => Some(apply_source(constants.constant(a.index), a)),
                    (GS_INPUT, Some(c)) => {
                        // Relative inputs are restricted to geometry MOV.
                        // Inactive paths have no proven vertex index.
                        if !active[0] {
                            continue;
                        }
                        let vertex = temps[0][c.reg as usize][c.lane as usize].to_bits() as usize;
                        Some(apply_source(input[0][vertex][a.index as usize], a))
                    }
                    (6, _) => Some(apply_source(self.literals[a.index as usize], a)),
                    (7, _) => Some(apply_source([f32::from_bits(primitive_id); 4], a)),
                    _ => None,
                };
                let const_b = match b.kind {
                    2 => Some(apply_source(constants.constant(b.index), b)),
                    6 => Some(apply_source(self.literals[b.index as usize], b)),
                    _ => None,
                };
                let const_c = match c.kind {
                    2 => Some(apply_source(constants.constant(c.index), c)),
                    6 => Some(apply_source(self.literals[c.index as usize], c)),
                    _ => None,
                };
                for pixel in 0..N {
                    if !active[pixel] {
                        continue;
                    }
                    let load = |s: Source, pre: Option<Vector>| -> Vector {
                        if let Some(v) = pre {
                            return v;
                        }
                        let raw = match s.kind {
                            0 => temps[pixel][s.index as usize],
                            1 => input[pixel][0][s.index as usize],
                            INDEXED_CONSTANT => s.indexed(temps[pixel], constants),
                            INDEXED_IMMEDIATE => self.indexed_immediate(s, temps[pixel]),
                            i => input[pixel][(i - GS_INPUT) as usize][s.index as usize],
                        };
                        apply_source(raw, s)
                    };
                    let float = |s, pre| vflush(load(s, pre));
                    let mut second = [0.; 4];
                    let value = match op {
                        54 => load(a, const_a),
                        55 => {
                            // MOVC tests every bit, including the sign of -0.
                            let test = load(a, const_a);
                            let yes = load(b, const_b);
                            let no = load(c, const_c);
                            core::array::from_fn(|i| {
                                if test[i].to_bits() != 0 {
                                    yes[i]
                                } else {
                                    no[i]
                                }
                            })
                        }
                        // Rust's saturating casts truncate toward zero and map NaN to zero.
                        27 => load(a, const_a).map(|v| f32::from_bits(v as i32 as u32)),
                        28 => load(a, const_a).map(|v| f32::from_bits(v as u32)),
                        43 => load(a, const_a).map(|v| v.to_bits() as i32 as f32),
                        86 => load(a, const_a).map(|v| v.to_bits() as f32),
                        0 => vflush(vadd(float(a, const_a), float(b, const_b))),
                        56 => vflush(vmul(float(a, const_a), float(b, const_b))),
                        50 => {
                            let product = vflush(vmul(float(a, const_a), float(b, const_b)));
                            vflush(vadd(product, float(c, const_c)))
                        }
                        14 => vflush(vdiv(float(a, const_a), float(b, const_b))),
                        15..=17 => {
                            let left = load(a, const_a);
                            let right = load(b, const_b);
                            let sum =
                                dot(u32::from(op), |i| (left[i].to_bits(), right[i].to_bits()));
                            [f32::from_bits(sum); 4]
                        }
                        51 | 52 => {
                            let left = load(a, const_a);
                            let right = load(b, const_b);
                            core::array::from_fn(|i| {
                                min_max(u32::from(op), left[i].to_bits(), right[i].to_bits())
                            })
                        }
                        25 => load(a, const_a).map(|v| transcendental::exp2(v.to_bits())),
                        47 => load(a, const_a).map(|v| transcendental::log2(v.to_bits())),
                        77 => {
                            let angles = load(a, const_a);
                            core::array::from_fn(|i| {
                                let (s, c) = transcendental::sincos(angles[i].to_bits());
                                second[i] = c;
                                if instr.discard_first { c } else { s }
                            })
                        }
                        26 | 64..=67 => {
                            load(a, const_a).map(|v| rounding(u32::from(op), v.to_bits()))
                        }
                        68 | 75 => load(a, const_a).map(|v| root(u32::from(op), v.to_bits())),
                        1 => vand(load(a, const_a), load(b, const_b)),
                        35 | 82 => {
                            let left = load(a, const_a);
                            let right = load(b, const_b);
                            let add = load(c, const_c);
                            core::array::from_fn(|i| {
                                f32::from_bits(integer_mad(
                                    left[i].to_bits(),
                                    right[i].to_bits(),
                                    add[i].to_bits(),
                                ))
                            })
                        }
                        38 | 78 | 81 => {
                            let left = load(a, const_a);
                            let right = load(b, const_b);
                            core::array::from_fn(|i| {
                                let (first, other) = integer_pair(
                                    u32::from(op),
                                    left[i].to_bits(),
                                    right[i].to_bits(),
                                );
                                second[i] = f32::from_bits(other);
                                if instr.discard_first {
                                    second[i]
                                } else {
                                    f32::from_bits(first)
                                }
                            })
                        }
                        40 => load(a, const_a).map(|v| f32::from_bits(v.to_bits().wrapping_neg())),
                        30 | 32..=34 | 36 | 37 | 39 | 41 | 42 | 60 | 79 | 80 | 83..=85 | 87 => {
                            let left = load(a, const_a);
                            let right = load(b, const_b);
                            core::array::from_fn(|i| {
                                f32::from_bits(integer(
                                    u32::from(op),
                                    left[i].to_bits(),
                                    right[i].to_bits(),
                                ))
                            })
                        }
                        24 | 29 | 49 | 57 => {
                            let left = load(a, const_a);
                            let right = load(b, const_b);
                            core::array::from_fn(|i| {
                                f32::from_bits(compare(
                                    u32::from(op),
                                    left[i].to_bits(),
                                    right[i].to_bits(),
                                ))
                            })
                        }
                        59 => load(a, const_a).map(|v| f32::from_bits(!v.to_bits())),
                        _ => unreachable!(),
                    };
                    // Do not write either result until both source vectors have been read.
                    let mut store = |kind, reg: usize, mut v: Vector| {
                        if instr.saturate {
                            v = v.map(|x| f32::from_bits(saturate(x.to_bits())));
                        }
                        match kind {
                            Destination::Coverage => coverage[pixel] = v[0].to_bits(),
                            Destination::Depth => depth[pixel] = v[0],
                            Destination::Output => write_masked(&mut outputs[pixel][reg], v, mask),
                            Destination::Temp => write_masked(&mut temps[pixel][reg], v, mask),
                        }
                    };
                    store(instr.destination, dst_idx, value);
                    if let Some((kind, reg)) = instr.second {
                        store(kind, usize::from(reg), second);
                    }
                }
                continue;
            }

            let raw = |pixel: usize, s: Source| -> Vector {
                match s.kind {
                    0 => temps[pixel][s.index as usize],
                    1 => input[pixel][0][s.index as usize],
                    2 => constants.constant(s.index),
                    INDEXED_CONSTANT => s.indexed(temps[pixel], constants),
                    INDEXED_IMMEDIATE => self.indexed_immediate(s, temps[pixel]),
                    6 => self.literals[s.index as usize],
                    i => input[pixel][(i - GS_INPUT) as usize][s.index as usize],
                }
            };
            let read_vec = |pixel, s| apply_source(raw(pixel, s), s);
            let read_lane = |pixel: usize, s: Source, lane: usize| -> f32 {
                let v = raw(pixel, s)[((s.swizzle >> (2 * lane)) & 3) as usize];
                f32::from_bits(s.modifier.apply(v.to_bits()))
            };

            if matches!(op, 2 | 3 | 7 | 8 | 13 | 31 | 62 | 63 | 76) {
                if op == 31 {
                    parents[nesting] = active;
                    nesting += 1;
                } else if op == 76 {
                    frames[frame_depth] = empty;
                    frame_depth += 1;
                }
                for pixel in 0..N {
                    if !active[pixel] {
                        continue;
                    }
                    let bits = || {
                        if a.kind == 7 {
                            primitive_id
                        } else {
                            read_lane(pixel, a, 0).to_bits()
                        }
                    };
                    if op == 76 {
                        let frame = &mut frames[frame_depth - 1];
                        let target = self
                            .label(instr.next_label, Some(bits()))
                            .or_else(|| self.label(instr.next_label, None));
                        if let Some(label) = target {
                            frame.target[pixel] = label as u16;
                        } else {
                            frame.exited[pixel] = true;
                            running[pixel] = false;
                        }
                        active[pixel] = false;
                        continue;
                    }
                    let pass = matches!(op, 2 | 7 | 62) || (bits() != 0) == instr.test_nonzero;
                    match op {
                        // Discarded lanes still supply derivatives after the join.
                        13 => discarded[pixel] |= pass,
                        31 => active[pixel] = pass,
                        _ if pass => {
                            match op {
                                2 | 3 => frames[frame_depth - 1].exited[pixel] = true,
                                7 | 8 => {
                                    // The decoder requires an enclosing loop for CONTINUE.
                                    let frame = frames[..frame_depth]
                                        .iter_mut()
                                        .rfind(|f| f.loop_body != 0)
                                        .unwrap();
                                    frame.continued[pixel] = true;
                                }
                                _ => {}
                            }
                            running[pixel] = false;
                            active[pixel] = false;
                        }
                        _ => {}
                    }
                }
                if matches!(op, 62 | 63) && frame_depth == 0 && !running.contains(&true) {
                    break;
                }
                continue;
            }
            if matches!(op, 11 | 12) {
                // DERIV_RTX and DERIV_RTY share one difference per quad.
                let neighbor = if op == 11 { 1 } else { 2 };
                let diff = vsub(read_vec(neighbor, a), read_vec(0, a));
                for pixel in 0..N {
                    if active[pixel] {
                        let dst = if to_output {
                            &mut outputs[pixel][dst_idx]
                        } else {
                            &mut temps[pixel][dst_idx]
                        };
                        write_masked(dst, diff, mask);
                    }
                }
                continue;
            }

            // Capture both differences before overwriting a source temp.
            // A previous texture read can itself supply the coordinates.
            let gradients = if matches!(op, 69 | 70 | 74) && N == 4 {
                let cube = self.texture_kind(instr.resource as usize).is_cube();
                [1, 2].map(|neighbor| {
                    let delta = |i| read_lane(neighbor, a, i) - read_lane(0, a, i);
                    [delta(0), delta(1), if cube { delta(2) } else { 0. }]
                })
            } else {
                [[0.; 3]; 2]
            };
            let values: [Vector; N] = core::array::from_fn(|pixel| {
                if !active[pixel] {
                    return [0.; 4];
                }
                let read = |s, lane| read_lane(pixel, s, lane);
                if op == 111 {
                    let size = texture(instr.resource as usize, TextureRead::Samples);
                    apply_swizzle(dimensions(size, instr.resinfo_mode), instr.resource_swizzle)
                } else if matches!(op, 45 | 46 | 61) {
                    let slot = instr.resource as usize;
                    let x = read(a, 0).to_bits();
                    let v = if op == 61 {
                        let size = texture(slot, TextureRead::Dimensions(x));
                        dimensions(size, instr.resinfo_mode)
                    } else if self.textures & (1u128 << slot) != 0 {
                        let [x, y] = [0, 1].map(|i| {
                            read(a, i)
                                .to_bits()
                                .wrapping_add_signed(i32::from(instr.offset[i]))
                        });
                        let slice = if self.is_array(slot) {
                            read(a, 2).to_bits()
                        } else {
                            0
                        };
                        let request = if op == 46 {
                            TextureRead::LoadSample([x, y, slice], read(b, 0).to_bits())
                        } else {
                            TextureRead::Load([x, y, slice, read(a, 3).to_bits()])
                        };
                        texture(slot, request)
                    } else {
                        buffers
                            .get(slot)
                            .and_then(|table| *table)
                            .map_or([0.; 4], |table| table.load(x))
                    };
                    apply_swizzle(v, instr.resource_swizzle)
                } else {
                    let value = sampled(pc, pixel).unwrap_or_else(|| {
                        let slot = instr.resource as usize;
                        let coord = cube::Location::new(self.texture_kind(slot), |i| read(a, i));
                        texture(
                            slot,
                            TextureRead::Sample {
                                sampler: instr.sampler as usize,
                                reference: matches!(op, 70 | 71).then(|| read(b, 0)),
                                offset: instr.offset,
                                uv: coord.uv,
                                slice: coord.slice,
                                face: coord.face,
                                lod: match op {
                                    71 => Lod::Explicit(0.),
                                    72 => Lod::Explicit(read(b, 0)),
                                    73 => Lod::Gradients {
                                        dx: coord.gradient(|i| read(b, i)),
                                        dy: coord.gradient(|i| read(c, i)),
                                        bias: 0.,
                                    },
                                    _ => Lod::Gradients {
                                        dx: coord.gradient(|i| gradients[0][i]),
                                        dy: coord.gradient(|i| gradients[1][i]),
                                        bias: if op == 74 { read(b, 0) } else { 0. },
                                    },
                                },
                            },
                        )
                    });
                    apply_swizzle(value, instr.resource_swizzle)
                }
            });
            // All sources see the previous register, including in-place swizzles.
            for (pixel, value) in values.into_iter().enumerate() {
                if active[pixel] {
                    let dst = if to_output {
                        &mut outputs[pixel][dst_idx]
                    } else {
                        &mut temps[pixel][dst_idx]
                    };
                    write_masked(dst, value, mask);
                }
            }
        }
        ShaderOutputs {
            registers: outputs,
            coverage,
            depth,
            discarded,
        }
    }
}
