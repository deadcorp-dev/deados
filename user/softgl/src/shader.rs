//! OpenGL shader objects, program linking and executable state.
pub(crate) mod batch;
mod blocks;
use blocks::{Block, Declaration, Field};
pub(super) const STAGE_BLOCKS: usize = 12;
pub(super) const BLOCK_BYTES: usize = 16384;
mod compile;
pub(crate) mod compute;
pub(crate) mod feedback;
mod integer;
use integer::{Sign, Word, sign};
mod locations;
mod preprocess;
mod specialize;
mod uniform;
mod vm;
pub(crate) use specialize::{Shaded, Special};
pub(super) use vm::{exp2, log2};

/// Isotropic mip level from the larger squared texel gradient.
#[inline]
pub fn mip_lod(rho_squared: f32) -> f32 {
    0.5 * vm::log2(rho_squared)
}

use alloc::{string::String, vec::Vec};
use vm::{Op, V};
type Result<T> = core::result::Result<T, &'static str>;
const FLOAT: u32 = 0x1406;
const INT: u32 = 0x1404;
const BOOL: u32 = 0x8b56;
const VEC2: u32 = 0x8b50;
const VEC3: u32 = 0x8b51;
const VEC4: u32 = 0x8b52;
const IVEC2: u32 = 0x8b53;
const IVEC3: u32 = 0x8b54;
const UINT: u32 = 0x1405;
const UVEC2: u32 = 0x8dc6;
const UVEC3: u32 = 0x8dc7;
const MAT2: u32 = 0x8b5a;
const MAT3: u32 = 0x8b5b;
const MAT4: u32 = 0x8b5c;
const MAT2X3: u32 = 0x8b65;
const MAT2X4: u32 = 0x8b66;
const MAT3X2: u32 = 0x8b67;
const MAT3X4: u32 = 0x8b68;
const MAT4X2: u32 = 0x8b69;
const MAT4X3: u32 = 0x8b6a;
pub(super) const TEXTURE_UNITS: usize = 16;
pub(super) const UNIFORM_COMPONENTS: usize = 2048;
// A separate scalar at every component in both programmable stages.
pub(super) const UNIFORM_LOCATIONS: usize = 2 * UNIFORM_COMPONENTS;
const TEX_RECT: u32 = 0x8b63;
const TEX_1D: u32 = 0x8b5d;
const TEX: u32 = 0x8b5e;
const SHADOW: u32 = 0x8b62;
const TEX_MS: u32 = 0x9108;
const TEX_BUFFER: u32 = 0x8dc2;
const ITEX_BUFFER: u32 = 0x8dd0;
const UTEX_BUFFER: u32 = 0x8dd8;
const IVEC4: u32 = 0x8b55;
const UVEC4: u32 = 0x8dc8;

fn buffer_sampler(ty: u32) -> bool {
    matches!(ty, TEX_BUFFER | ITEX_BUFFER | UTEX_BUFFER)
}

fn is_sampler(ty: u32) -> bool {
    matches!(ty, TEX_RECT | TEX_1D | TEX | SHADOW | TEX_MS) || buffer_sampler(ty)
}

type ShaderInputs<'a> = (&'a Textures, &'a crate::arrays::Buffers);

fn width(ty: u32) -> usize {
    match ty {
        VEC2 | IVEC2 | UVEC2 | MAT2 | MAT3X2 | MAT4X2 => 2,
        VEC3 | IVEC3 | UVEC3 | MAT3 | MAT2X3 | MAT4X3 => 3,
        VEC4 | IVEC4 | UVEC4 | MAT4 | MAT2X4 | MAT3X4 => 4,
        _ => 1,
    }
}
fn cols(ty: u32) -> usize {
    match ty {
        MAT2 | MAT2X3 | MAT2X4 => 2,
        MAT3 | MAT3X2 | MAT3X4 => 3,
        MAT4 | MAT4X2 | MAT4X3 => 4,
        _ => 1,
    }
}
// GLSL names give the column count first. Each column occupies one
// register, even when the matrix is backed by a row-major uniform block.
fn matrix(columns: usize, rows: usize) -> u32 {
    [
        [MAT2, MAT2X3, MAT2X4],
        [MAT3X2, MAT3, MAT3X4],
        [MAT4X2, MAT4X3, MAT4],
    ][columns - 2][rows - 2]
}
fn vector(n: usize) -> u32 {
    match n {
        2 => VEC2,
        3 => VEC3,
        4 => VEC4,
        _ => FLOAT,
    }
}
#[derive(Clone, Copy, Debug)]
struct Value {
    at: usize,
    ty: u32,
    array: usize,
}
impl Value {
    fn size(self) -> usize {
        cols(self.ty) * self.array.max(1)
    }
    fn width(self) -> usize {
        width(self.ty)
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Storage {
    Local,
    Uniform,
    Attribute,
    Varying,
    Flat,
    Builtin,
    Output,
}

impl Storage {
    fn varying(self) -> bool {
        matches!(self, Self::Varying | Self::Flat)
    }
}

struct Global {
    sampler_binding: Option<usize>,
    field: Option<Field>,
    location: Option<usize>,
    name: String,
    kind: Storage,
    val: Value,
    used: bool,
}
#[derive(Default)]
struct Code {
    blocks: Vec<Declaration>,
    frag_data: Option<usize>,
    frag_depth: Option<usize>,
    vertex_id: Option<usize>,
    instance_id: Option<usize>,
    draw_parameters: Option<[usize; 3]>,
    ops: Vec<Op>,
    initial: Vec<V>,
    float_literals: Vec<usize>,
    globals: Vec<Global>,
}

use crate::{INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY, Textures, Vertex};
use alloc::rc::Rc;
use core::cell::RefCell;
use vm::{Grad, Machine};
type Gl<T> = core::result::Result<T, u32>;

struct Stage {
    code: Rc<Code>,
    state: RefCell<Machine>,
}
impl Stage {
    fn new(code: Rc<Code>) -> Result<Self> {
        let state = Machine::new(&code.initial)?;
        Ok(Self {
            code,
            state: RefCell::new(state),
        })
    }
}

struct Uniform {
    field: Option<(usize, Field)>,
    name: String,
    ty: u32,
    count: usize,
    location: usize,
    regs: [Option<usize>; 2],
}
pub(super) const VARYINGS: usize = 12;
enum Outputs {
    Broadcast,
    Indexed([Option<usize>; crate::DRAW_BUFFERS]),
}

impl Outputs {
    fn link(f: &Code, bindings: &[(String, usize)]) -> Result<Self> {
        if let Some(base) = f.frag_data {
            return Ok(Self::Indexed(core::array::from_fn(|i| Some(base + i))));
        }
        if f.globals[0].kind != Storage::Output {
            return Ok(Self::Broadcast);
        }
        let mut slots = [None; crate::DRAW_BUFFERS];
        locations::assign::<{ crate::DRAW_BUFFERS }>(f, Storage::Output, bindings, |j, i| {
            let value = f.globals[j].val;
            for k in 0..value.size() {
                slots[i + k] = Some(value.at + k);
            }
        })?;
        Ok(Self::Indexed(slots))
    }
    fn single(&self) -> bool {
        match self {
            Self::Broadcast => true,
            Self::Indexed(slots) => slots[0] == Some(0) && slots[1..].iter().all(Option::is_none),
        }
    }
}

pub(super) struct Executable {
    feedback: feedback::Layout,
    pub(crate) vertex_only: bool,
    frag_gradients: bool,
    blocks: Vec<Block>,
    stages: [Stage; 2],
    outputs: Outputs,
    batch: Option<RefCell<batch::Batch>>,
    uniforms: Vec<Uniform>,
    inactive_locations: Vec<core::ops::Range<usize>>,
    attributes: Vec<(usize, usize)>,
    vary: Vec<(usize, usize)>,
    flat_varyings: u16,
    special: specialize::Scratch,
}
impl Executable {
    // Built-in vertex inputs participate in reflection but never occupy a
    // generic attribute location or fetch from a vertex buffer.
    fn active_attributes(&self) -> impl Iterator<Item = &Global> {
        let globals = &self.stages[0].code.globals;
        self.attributes.iter().map(|&(i, _)| &globals[i]).chain(
            globals
                .iter()
                .filter(|g| g.used && g.kind == Storage::Builtin && g.val.ty == INT),
        )
    }

    fn new(
        v: Rc<Code>,
        fragment: Option<Rc<Code>>,
        selection: &feedback::Selection,
        bindings: &[(String, usize)],
        frag_bindings: &[(String, usize)],
    ) -> Result<Self> {
        let feedback = selection.link(&v)?;
        let vertex_only = fragment.is_none();
        let f = fragment.unwrap_or_default();
        let mut attributes = Vec::new();
        let mut vary = Vec::new();
        let mut flat_varyings = 0;
        let stages = [Stage::new(v.clone())?, Stage::new(f.clone())?];
        let mut inactive_locations = Vec::new();
        let mut uniforms = locations::uniforms(&stages, &mut inactive_locations)?;
        let blocks = blocks::link([&v, &f], &mut uniforms)?;
        locations::assign::<16>(&v, Storage::Attribute, bindings, |j, slot| {
            attributes.push((j, slot));
        })?;
        for g in f.globals.iter().filter(|g| g.kind.varying()) {
            let Some(src) = v
                .globals
                .iter()
                .find(|a| a.name == g.name && a.kind.varying())
            else {
                if g.used {
                    return Err("missing vertex varying");
                }
                continue;
            };
            if src.val.ty != g.val.ty || src.val.array != g.val.array {
                return Err("varying types disagree");
            }
            if src.kind != g.kind {
                return Err("varying interpolation qualifiers disagree");
            }
            if !g.used {
                continue;
            }
            if g.val.size() > VARYINGS - vary.len() {
                return Err("varying limit");
            }
            for i in 0..g.val.size() {
                if g.kind == Storage::Flat {
                    flat_varyings |= 1 << vary.len();
                }
                vary.push((src.val.at + i, g.val.at + i))
            }
        }
        let outputs = if vertex_only {
            Outputs::Indexed([None; crate::DRAW_BUFFERS])
        } else {
            Outputs::link(&f, frag_bindings)?
        };
        let frag_gradients = f.ops.iter().any(|op| {
            matches!(
                op,
                Op::Math(
                    vm::Builtin::Dx
                        | vm::Builtin::Dy
                        | vm::Builtin::Tex
                        | vm::Builtin::Tex1D
                        | vm::Builtin::TexRect
                        | vm::Builtin::Shadow { .. },
                    ..
                )
            )
        });
        Ok(Self {
            // The packet path emits one color and interpolates every
            // input as a float. Keep indexed and flat values in registers.
            batch: if outputs.single() && f.frag_depth.is_none() && flat_varyings == 0 {
                batch::Batch::compile(&f, &vary)
            } else {
                None
            },
            outputs,
            blocks,
            feedback,
            vertex_only,
            frag_gradients,
            special: specialize::Scratch::new(&f)?,
            stages,
            inactive_locations,
            uniforms,
            attributes,
            vary,
            flat_varyings,
        })
    }

    pub(super) fn flat_varying(&self, slot: usize) -> bool {
        self.flat_varyings & (1 << slot) != 0
    }

    // Clipping may remove the provoking vertex or split one primitive
    // into several. Restore its original words before rasterization.
    pub(super) fn apply_flat(&self, vertices: &mut [Vertex], source: &Vertex) {
        const { assert!(VARYINGS <= u16::BITS as usize) };
        let mut slots = self.flat_varyings;
        while slots != 0 {
            let i = slots.trailing_zeros() as usize;
            for v in &mut *vertices {
                v.vary[i] = source.vary[i];
            }
            slots &= slots - 1;
        }
    }

    pub(super) fn vertex(
        &self,
        tex: ShaderInputs<'_>,
        vertex: usize,
        instance: u32,
        params: crate::DrawParameters,
        mut fetch: impl FnMut(usize) -> Option<V>,
    ) -> Option<Vertex> {
        let stage = &self.stages[0];
        let mut state = stage.state.borrow_mut();
        if let Some(i) = stage.code.vertex_id {
            state.r[i] = [f32::from_bits(vertex as u32); 4];
        }
        if let Some(i) = stage.code.instance_id {
            state.r[i] = [f32::from_bits(instance); 4];
        }
        if let Some([vertex, base, draw]) = stage.code.draw_parameters {
            state.r[vertex] = [f32::from_bits(params.base_vertex as u32); 4];
            state.r[base] = [f32::from_bits(params.base_instance); 4];
            state.r[draw] = [f32::from_bits(params.draw_id as u32); 4];
        }
        for &(j, slot) in &self.attributes {
            let v = stage.code.globals[j].val;
            for k in 0..v.size() {
                let field = fetch(slot + k)?;
                state.r[v.at + k] = if v.width() == 1 { [field[0]; 4] } else { field };
            }
        }
        if !state.run(&stage.code.ops, tex) {
            return None;
        }
        let mut v = Vertex {
            p: state.r[0],
            plane: 1.,
            ..Default::default()
        };
        for (dst, &(i, _)) in v.vary.iter_mut().zip(&self.vary) {
            *dst = state.r[i]
        }
        Some(v)
    }
    /// Direct reads in the straight-line prefix use read-only GLSL
    /// uniforms and varying inputs. Stop before branches, calls and loops.
    pub(super) fn sample_inputs(
        &self,
    ) -> impl Iterator<
        Item = (
            usize,
            (
                crate::texture::TextureUnit,
                usize,
                crate::texture::SampleUse,
            ),
        ),
    > + '_ {
        let stage = &self.stages[1];
        let ops = &stage.code.ops;
        let start = if matches!(ops.first(), Some(Op::Jump(1))) {
            1
        } else {
            ops.len()
        };
        ops.iter()
            .enumerate()
            .skip(start)
            .take_while(|(_, op)| {
                !matches!(
                    op,
                    Op::Jump(_) | Op::False(..) | Op::Call(_) | Op::Ret | Op::Kill
                )
            })
            .filter_map(move |(pc, op)| {
                use crate::texture::SampleUse;
                let Op::Math(op, _, [unit, uv, _], _) = *op else {
                    return None;
                };
                let (ty, usage) = match op {
                    vm::Builtin::Tex => (TEX, SampleUse::Texture),
                    vm::Builtin::TexRect => (TEX_RECT, SampleUse::Texture),
                    vm::Builtin::Tex1D => (TEX_1D, SampleUse::Texture),
                    vm::Builtin::Shadow { projected, .. } => {
                        (SHADOW, SampleUse::Shadow { projected })
                    }
                    _ => return None,
                };
                if !self
                    .uniforms
                    .iter()
                    .any(|u| u.ty == ty && u.regs[1] == Some(unit))
                {
                    return None;
                }
                let k = self.vary.iter().position(|&(_, reg)| reg == uv)?;
                let unit = stage.state.borrow().r[unit][0] as usize;
                let binding = if ty == TEX_RECT {
                    crate::texture::TextureUnit::rectangle(unit)
                } else {
                    crate::texture::TextureUnit::ordinary(unit, ty == TEX_1D)
                };
                Some((pc, (binding, k, usage)))
            })
    }

    /// Only lower a complete single-output shader. Literal registers
    /// and uniform storage are draw-invariant. Other VM registers can
    /// contain fragment inputs or values from a previous invocation.
    pub(super) fn pixel_expression(&self) -> Option<crate::PixelExpr> {
        use crate::{PixelExpr, PixelOp};
        use vm::Builtin::{Add, Mul, Neg, Sub, Tex, Tex1D, TexRect};
        if self.writes_depth() || !self.outputs.single() {
            return None;
        }
        let stage = &self.stages[1];
        let [Op::Jump(1), body @ .., Op::Mov(0, out), Op::Ret] = stage.code.ops.as_slice() else {
            return None;
        };
        if body.len() > 12 {
            return None;
        }
        let regs = stage.state.borrow();
        let mut values = [None; 12];
        for (i, &op) in body.iter().enumerate() {
            let read = |reg: usize| {
                if let Some(&(_, expr)) =
                    values[..i].iter().rev().flatten().find(|(d, _)| *d == reg)
                {
                    return Some(expr);
                }
                if stage.code.float_literals.binary_search(&reg).is_ok()
                    || self
                        .uniforms
                        .iter()
                        .any(|u| matches!(u.ty, FLOAT | VEC4) && u.regs[1] == Some(reg))
                {
                    return Some(PixelExpr::constant(regs.r[reg]));
                }
                None
            };
            values[i] = Some(match op {
                // CoverageSource matches each sample instruction to a
                // completed direct read before executing any arithmetic.
                Op::Math(Tex | Tex1D | TexRect, d, _, _) => (d, PixelExpr::sample(i + 1)),
                Op::Mov(d, src) => (d, read(src)?),
                Op::Shuffle(d, src, [r, g, b, a]) => {
                    (d, read(src)?.swizzle(r | g << 2 | b << 4 | a << 6))
                }
                Op::Math(Neg, d, [a, _, _], _) => (d, read(a)?.negated()?),
                Op::Math(Sub, d, [a, b, _], 4) => {
                    (d, read(a)?.binary(PixelOp::Add, read(b)?.negated()?)?)
                }
                Op::Math(kind @ (Add | Mul), d, [a, b, _], 4) => {
                    let f = if kind == Add {
                        PixelOp::Add
                    } else {
                        PixelOp::Mul
                    };
                    (d, read(a)?.binary(f, read(b)?)?)
                }
                _ => return None,
            });
        }
        values
            .into_iter()
            .rev()
            .flatten()
            .find(|(d, _)| d == out)
            .map(|(_, expr)| expr)
    }

    /// Recognize a single unmodified texture result and a direct
    /// interpolated UV. Re-read the current sampler binding every draw.
    pub(super) fn texture_varying(&self) -> Option<(crate::texture::TextureUnit, usize)> {
        if self.writes_depth() || !self.outputs.single() {
            return None;
        }
        let stage = &self.stages[1];
        let [
            Op::Jump(1),
            Op::Math(vm::Builtin::Tex | vm::Builtin::Tex1D | vm::Builtin::TexRect, dst, _, _),
            Op::Mov(0, source),
            Op::Ret,
        ] = stage.code.ops.as_slice()
        else {
            return None;
        };
        if dst != source {
            return None;
        }
        self.sample_inputs()
            .next()
            .map(|(_, (unit, k, _))| (unit, k))
    }

    /// Recognize a direct vec4 varying copy for the affine path.
    /// No branches, discard, texture reads or additional color outputs.
    pub(super) fn color_varying(&self) -> Option<usize> {
        if self.writes_depth() || !self.outputs.single() {
            return None;
        }
        let [Op::Jump(1), Op::Mov(0, src), Op::Ret] = self.stages[1].code.ops.as_slice() else {
            return None;
        };
        self.vary.iter().position(|&(_, reg)| reg == *src)
    }

    /// Fold a uniform scale and bias into vertex colors before fitting
    /// the device planes. The caller requires equal clip W and disables
    /// this path for blending, alpha tests or polygon offset.
    pub(super) fn affine_colors(&self, fetch: impl FnOnce(usize) -> [V; 3]) -> Option<[V; 3]> {
        use vm::Builtin::{Add, Mul};
        if let Some(slot) = self.color_varying() {
            return Some(fetch(slot));
        }
        if self.writes_depth() || !self.outputs.single() {
            return None;
        }
        let stage = &self.stages[1];
        let [Op::Jump(1), ops @ .., Op::Mov(0, source), Op::Ret] = stage.code.ops.as_slice() else {
            return None;
        };
        if !(1..=2).contains(&ops.len()) {
            return None;
        }
        let regs = stage.state.borrow();
        let uniform = |reg: usize| {
            self.uniforms
                .iter()
                .find(|u| matches!(u.ty, VEC4 | FLOAT) && u.regs[1] == Some(reg))?;
            Some(regs.r[reg])
        };
        let mut current = *source;
        let mut factors = [(Mul, [1.; 4]); 2];
        // Trace a single unbranched dependency back to a varying. The
        // other operand of each instruction must be constant for a draw.
        for (i, op) in ops.iter().enumerate().rev() {
            let &Op::Math(kind @ (Mul | Add), dst, [a, b, _], 4) = op else {
                return None;
            };
            if dst != current {
                return None;
            }
            let k = if let Some(value) = uniform(b) {
                current = a;
                value
            } else {
                current = b;
                uniform(a)?
            };
            factors[i] = (kind, k);
        }
        let slot = self.vary.iter().position(|&(_, reg)| reg == current)?;
        let mut colors = fetch(slot);
        for (op, term) in &factors[..ops.len()] {
            for color in &mut colors {
                for (v, k) in color.iter_mut().zip(term) {
                    let a = f64::from(*v);
                    let b = f64::from(*k);
                    let value = if *op == Mul { a * b } else { a + b };
                    *v = value as f32;
                    if !v.is_finite() || f64::from(*v) != value {
                        return None;
                    }
                }
            }
        }
        Some(colors)
    }

    #[inline]
    pub(super) fn writes_depth(&self) -> bool {
        self.stages[1].code.frag_depth.is_some()
    }

    #[inline]
    pub(super) fn needs_gradients(&self) -> bool {
        self.frag_gradients
    }

    pub(super) fn fragment(
        &self,
        tex: ShaderInputs<'_>,
        coord: V,
        front: bool,
        samples: Option<(&crate::SampleTiles, usize, usize)>,
        mut interp: impl FnMut(usize) -> (V, V, V),
    ) -> Option<(V, f32)> {
        let stage = &self.stages[1];
        let mut state = stage.state.borrow_mut();
        state.r[1] = coord;
        // A path that skips a static depth assignment is undefined.
        // Never reuse another fragment's result for that path.
        if let Some(at) = stage.code.frag_depth {
            state.r[at] = [coord[2]; 4];
        }
        state.r[2] = [if front { 1. } else { 0. }; 4];
        if self.frag_gradients {
            for (j, &(_, dst)) in self.vary.iter().enumerate() {
                let (v, x, y) = interp(j);
                state.r[dst] = v;
                state.grad[dst] = Grad { x, y };
            }
        } else {
            for (j, &(_, dst)) in self.vary.iter().enumerate() {
                let (v, _, _) = interp(j);
                state.r[dst] = v;
            }
        }
        if !state.run_sampled(&stage.code.ops, tex, samples, self.frag_gradients) {
            return None;
        }
        let color = match &self.outputs {
            Outputs::Broadcast => state.r[0],
            Outputs::Indexed(slots) => slots[0].map_or([0.; 4], |i| state.r[i]),
        };
        let depth = stage
            .code
            .frag_depth
            .map_or(coord[2], |at| state.r[at][0].clamp(0., 1.));
        Some((color, depth))
    }
    pub(super) fn output(&self, slot: usize, broadcast: V) -> V {
        match &self.outputs {
            Outputs::Broadcast => broadcast,
            Outputs::Indexed(slots) => {
                slots[slot].map_or([0.; 4], |i| self.stages[1].state.borrow().r[i])
            }
        }
    }
    pub(super) fn valid(&self) -> bool {
        let mut units = [0; TEXTURE_UNITS];
        self.uniforms.iter().filter(|u| is_sampler(u.ty)).all(|u| {
            u.regs.iter().zip(&self.stages).all(|(&at, s)| {
                at.is_none_or(|at| {
                    s.state.borrow().r[at..at + u.count].iter().all(|v| {
                        if !(0.0..TEXTURE_UNITS as f32).contains(&v[0]) {
                            return false;
                        }
                        let ty = &mut units[v[0] as usize];
                        if *ty != 0 && *ty != u.ty {
                            return false;
                        }
                        *ty = u.ty;
                        true
                    })
                })
            })
        })
    }
}
#[derive(Default)]
struct Shader {
    id: u32,
    stage: u32,
    kernel: Option<Rc<compute::Kernel>>,
    source: Vec<u8>,
    code: Option<Rc<Code>>,
    log: String,
    deleted: bool,
}
#[derive(Default)]
struct Program {
    parked: usize,
    feedback_users: usize,
    selection: feedback::Selection,
    id: u32,
    attached: Vec<u32>,
    bindings: Vec<(String, usize)>,
    frag_bindings: Vec<(String, usize)>,
    log: String,
    // A successful link replaces both slots. A failed relink retains the
    // previous executable while the program is still current.
    exe: Option<Executable>,
    compute: Option<compute::Instance>,
    linked: bool,
    valid: bool,
    deleted: bool,
}

#[derive(Default)]
pub struct Programs {
    // Only the currently bound, unpaused recording emits vertices.
    pub(crate) capturing: Option<u32>,
    next: u32,
    shaders: Vec<Shader>,
    programs: Vec<Program>,
    current: Option<usize>,
    parked_id: u32,
}

impl Program {
    fn uniforms(&self) -> Gl<&[Uniform]> {
        if !self.linked {
            return Err(INVALID_OPERATION);
        }
        if let Some(c) = &self.compute {
            return Ok(&c.kernel.uniforms);
        }
        Ok(&self.exe.as_ref().ok_or(INVALID_OPERATION)?.uniforms)
    }
}

impl Programs {
    pub(super) fn shareable_empty(&self) -> bool {
        self.shaders.is_empty() && self.programs.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn force_interpreter(&mut self) {
        let e = self.programs[self.current.unwrap()].exe.as_mut().unwrap();
        assert!(e.batch.take().is_some());
    }
    fn shader(&mut self, id: u32) -> Gl<&mut Shader> {
        let err = if self.programs.iter().any(|p| p.id == id) {
            INVALID_OPERATION
        } else {
            INVALID_VALUE
        };
        self.shaders.iter_mut().find(|s| s.id == id).ok_or(err)
    }
    fn program(&mut self, id: u32) -> Gl<&mut Program> {
        let err = if self.shaders.iter().any(|s| s.id == id) {
            INVALID_OPERATION
        } else {
            INVALID_VALUE
        };
        self.programs.iter_mut().find(|p| p.id == id).ok_or(err)
    }
    pub fn create(&mut self, stage: Option<u32>) -> Gl<u32> {
        let id = self.next.checked_add(1).ok_or(OUT_OF_MEMORY)?;
        if let Some(t) = stage {
            if !matches!(t, 0x8b30 | 0x8b31 | compute::SHADER) {
                return Err(INVALID_ENUM);
            }
            self.shaders.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
            self.shaders.push(Shader {
                id,
                stage: t,
                ..Default::default()
            })
        } else {
            self.programs.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
            self.programs.push(Program {
                id,
                ..Default::default()
            })
        }
        self.next = id;
        Ok(id)
    }
    pub fn source(&mut self, id: u32, source: Vec<u8>) -> Gl<()> {
        self.shader(id)?.source = source;
        Ok(())
    }
    pub fn compile(&mut self, id: u32) -> Gl<()> {
        let s = self.shader(id)?;
        s.code = None;
        s.kernel = None;
        let result = core::str::from_utf8(&s.source)
            .map_err(|_| String::from("non-ASCII shader source"))
            .and_then(|src| {
                if s.stage == compute::SHADER {
                    s.kernel = Some(Rc::new(compute::compile(src)?));
                } else {
                    s.code = Some(Rc::new(compile::compile(src, s.stage == 0x8b30)?));
                }
                Ok(())
            });
        s.log = result.err().unwrap_or_default();
        Ok(())
    }
    pub fn attached_shaders(&mut self, program: u32) -> Gl<&[u32]> {
        Ok(&self.program(program)?.attached)
    }

    pub fn attach(&mut self, program: u32, id: u32, attach: bool) -> Gl<()> {
        self.shader(id)?;
        let p = self.program(program)?;
        let index = p.attached.iter().position(|&s| s == id);
        match (index, attach) {
            (None, true) => p.attached.push(id),
            (Some(i), false) => {
                p.attached.remove(i);
                self.collect()
            }
            _ => return Err(INVALID_OPERATION),
        }
        Ok(())
    }
    pub(super) fn transfer(&mut self, to: &mut Self, retiring: bool) {
        // collect() compacts the program table. Only names survive a switch.
        if let Some(i) = self.current.take()
            && !retiring
        {
            self.parked_id = self.programs[i].id;
            self.programs[i].parked += 1;
        }
        core::mem::swap(&mut self.next, &mut to.next);
        core::mem::swap(&mut self.shaders, &mut to.shaders);
        core::mem::swap(&mut self.programs, &mut to.programs);
        let id = core::mem::take(&mut to.parked_id);
        if id != 0 {
            to.current = to.programs.iter().position(|p| p.id == id);
            if let Some(i) = to.current {
                to.programs[i].parked -= 1;
            }
        }
        if retiring {
            to.collect();
        }
    }

    fn collect(&mut self) {
        let current = self.current_id();
        self.programs
            .retain(|p| !p.deleted || p.id == current || p.parked != 0 || p.feedback_users != 0);
        self.current = self.programs.iter().position(|p| p.id == current);
        self.shaders
            .retain(|s| !s.deleted || self.programs.iter().any(|p| p.attached.contains(&s.id)));
    }
    pub fn delete(&mut self, id: u32, shader: bool) -> Gl<()> {
        if id == 0 {
            return Ok(());
        }
        if shader {
            self.shader(id)?.deleted = true
        } else {
            self.program(id)?.deleted = true
        }
        self.collect();
        Ok(())
    }
    pub fn bind_fragment(&mut self, id: u32, index: u32, name: &str) -> Gl<()> {
        if index as usize >= crate::DRAW_BUFFERS {
            return Err(INVALID_VALUE);
        }
        if name.starts_with("gl_") {
            return Err(INVALID_OPERATION);
        }
        let p = self.program(id).map_err(|_| INVALID_OPERATION)?;
        if let Some(b) = p.frag_bindings.iter_mut().find(|b| b.0 == name) {
            b.1 = index as usize;
        } else {
            p.frag_bindings.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
            let mut owned = String::new();
            owned.try_reserve(name.len()).map_err(|_| OUT_OF_MEMORY)?;
            owned.push_str(name);
            p.frag_bindings.push((owned, index as usize));
        }
        Ok(())
    }
    pub fn fragment_location(&mut self, id: u32, name: &str) -> Gl<i32> {
        let p = self.program(id).map_err(|_| INVALID_OPERATION)?;
        if p.linked && p.compute.is_some() {
            return Ok(-1);
        }
        let exe = self.executable(id).map_err(|_| INVALID_OPERATION)?;
        let Outputs::Indexed(slots) = &exe.outputs else {
            return Ok(-1);
        };
        let output = exe.stages[1]
            .code
            .globals
            .iter()
            .filter(|g| g.kind == Storage::Output && g.used)
            .find_map(|g| g.element(name).map(|k| g.val.at + k));
        Ok(output
            .and_then(|at| slots.iter().position(|&s| s == Some(at)))
            .map_or(-1, |i| i as i32))
    }
    pub fn bind_attrib(&mut self, id: u32, index: u32, name: &str) -> Gl<()> {
        if index >= 16 {
            return Err(INVALID_VALUE);
        }
        if name.starts_with("gl_") {
            return Err(INVALID_OPERATION);
        }
        let bindings = &mut self.program(id)?.bindings;
        bindings.retain(|b| b.0 != name);
        bindings.push((name.into(), index as usize));
        Ok(())
    }
    pub fn link(&mut self, id: u32) -> Gl<()> {
        if self.program(id)?.feedback_users != 0 {
            return Err(INVALID_OPERATION);
        }
        let p = self
            .programs
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(INVALID_VALUE)?;
        if let Some(s) = self
            .shaders
            .iter()
            .find(|s| s.stage == compute::SHADER && p.attached.contains(&s.id))
        {
            p.valid = false;
            p.linked = false;
            if p.attached.len() != 1 || !p.selection.is_empty() {
                p.log = "compute programs require a single stage and no feedback varyings".into();
            } else if let Some(kernel) = &s.kernel {
                match compute::Instance::link(kernel.clone()) {
                    Ok(instance) => {
                        p.exe = None;
                        p.compute = Some(instance);
                        p.linked = true;
                        p.log.clear();
                    }
                    Err(e) => p.log = e.into(),
                }
            } else {
                p.log = "missing compiled compute shader".into();
            }
            return Ok(());
        }
        let stage = |fragment: bool| {
            let mut matching = self
                .shaders
                .iter()
                .filter(|s| (s.stage == 0x8b30) == fragment && p.attached.contains(&s.id));
            let code = matching
                .next()
                .and_then(|s| s.code.clone())
                .ok_or("missing compiled shader")?;
            if matching.next().is_some() {
                return Err("multiple shaders per stage unsupported");
            }
            Ok(code)
        };
        let result = stage(false).and_then(|v| {
            let has_fragment = self
                .shaders
                .iter()
                .any(|s| s.stage == 0x8b30 && p.attached.contains(&s.id));
            let f = if has_fragment {
                Some(stage(true)?)
            } else {
                None
            };
            Executable::new(v, f, &p.selection, &p.bindings, &p.frag_bindings)
        });
        p.valid = false;
        p.linked = result.is_ok();
        match result {
            Ok(exe) => {
                p.compute = None;
                p.exe = Some(exe);
                p.log.clear()
            }
            Err(e) => p.log = e.into(),
        }
        Ok(())
    }
    pub fn validate(&mut self, id: u32) -> Gl<()> {
        let p = self.program(id)?;
        p.valid =
            p.linked && (p.compute.is_some() || p.exe.as_ref().is_some_and(Executable::valid));
        if p.linked {
            p.log = if p.valid {
                String::new()
            } else {
                "invalid sampler unit".into()
            }
        }
        Ok(())
    }
    pub(crate) fn start_feedback(&mut self, mode: u32) -> u32 {
        // Begin validated the current executable. A paused capture keeps
        // the program alive across selection changes and sharing transfers.
        let p = &mut self.programs[self.current.unwrap()];
        p.feedback_users += 1;
        self.capturing = Some(mode);
        p.id
    }

    pub(crate) fn release_feedback(&mut self, id: u32) {
        if let Some(p) = self.programs.iter_mut().find(|p| p.id == id) {
            p.feedback_users -= 1;
            if p.deleted && p.feedback_users == 0 {
                self.collect();
            }
        }
    }

    pub fn select(&mut self, id: u32) -> Gl<()> {
        if self.capturing.is_some() {
            return Err(INVALID_OPERATION);
        }
        if id != 0 && !self.program(id)?.linked {
            return Err(INVALID_OPERATION);
        }
        let old = self.current;
        self.current = self.programs.iter().position(|p| p.id == id);
        if let Some(i) = old {
            if self.programs[i].deleted {
                self.collect()
            }
        }
        Ok(())
    }
    pub fn current_id(&self) -> u32 {
        self.current.map_or(0, |i| self.programs[i].id)
    }
    pub(super) fn active(&self) -> Option<&Executable> {
        self.programs[self.current?].exe.as_ref()
    }

    pub(crate) fn active_compute(&self) -> Option<&compute::Instance> {
        self.programs[self.current?].compute.as_ref()
    }
    pub fn work_group_size(&mut self, id: u32) -> Gl<[i32; 3]> {
        let p = self.program(id)?;
        let c = p
            .compute
            .as_ref()
            .filter(|_| p.linked)
            .ok_or(INVALID_OPERATION)?;
        Ok(c.local.map(|n| n as i32))
    }
    pub fn exists(&self, id: u32, shader: bool) -> bool {
        if shader {
            self.shaders.iter().any(|s| s.id == id)
        } else {
            self.programs.iter().any(|p| p.id == id)
        }
    }
    pub fn query(&mut self, id: u32, shader: bool, param: u32) -> Gl<i32> {
        let len = |n: usize| if n == 0 { 0 } else { n as i32 + 1 };
        if shader {
            let s = self.shader(id)?;
            return Ok(match param {
                0x8b80 => s.deleted as i32,
                0x8b81 => (s.code.is_some() || s.kernel.is_some()) as i32,
                0x8b84 => len(s.log.len()),
                0x8b88 => len(s.source.len()),
                0x8b4f => s.stage as i32,
                _ => return Err(INVALID_ENUM),
            });
        }
        let p = self.program(id)?;
        let exe = p.exe.as_ref().filter(|_| p.linked);
        Ok(match param {
            0x8b80 => p.deleted as i32,
            0x8b82 => p.linked as i32,
            0x8b83 => p.valid as i32,
            0x8b84 => len(p.log.len()),
            0x8b85 => p.attached.len() as i32,
            0x8c76 | 0x8c7f | 0x8c83 => exe.map_or(if param == 0x8c7f { 0x8c8c } else { 0 }, |e| {
                e.feedback_query(param)
            }),
            0x8a35 => exe.map_or(0, |e| {
                e.blocks
                    .iter()
                    .map(|b| len(b.name.len()))
                    .max()
                    .unwrap_or(0)
            }),
            0x8a36 => exe.map_or(0, |e| e.blocks.len() as i32),
            0x8b86 => p.uniforms().map_or(0, |u| u.len() as i32),
            0x8b87 => p.uniforms().map_or(0, |uniforms| {
                uniforms
                    .iter()
                    .map(|u| len(u.name.len()))
                    .max()
                    .unwrap_or(0)
            }),
            0x8b89 => exe.map_or(0, |e| e.active_attributes().count() as i32),
            0x8b8a => exe.map_or(0, |e| {
                e.active_attributes()
                    .map(|g| len(g.name.len()))
                    .max()
                    .unwrap_or(0)
            }),
            _ => return Err(INVALID_ENUM),
        })
    }
    pub fn text(&mut self, id: u32, shader: bool, source: bool) -> Gl<&[u8]> {
        if source {
            Ok(&self.shader(id)?.source)
        } else if shader {
            Ok(self.shader(id)?.log.as_bytes())
        } else {
            Ok(self.program(id)?.log.as_bytes())
        }
    }
    fn executable(&mut self, id: u32) -> Gl<&Executable> {
        let p = self.program(id)?;
        p.exe.as_ref().filter(|_| p.linked).ok_or(INVALID_OPERATION)
    }
    pub fn location(&mut self, id: u32, name: &str, uniform: bool) -> Gl<i32> {
        let p = self.program(id)?;
        if uniform {
            for u in p.uniforms()?.iter().filter(|u| u.field.is_none()) {
                if name == u.name {
                    return Ok(u.location as i32);
                }
                if let Some(base) = u.name.strip_suffix("[0]") {
                    if name == base {
                        return Ok(u.location as i32);
                    }
                    if let Some(i) = name
                        .strip_prefix(base)
                        .and_then(|s| s.strip_prefix('['))
                        .and_then(|s| s.strip_suffix(']'))
                        .and_then(|s| s.parse::<usize>().ok())
                        .filter(|&i| i < u.count)
                    {
                        return Ok((u.location + i) as i32);
                    }
                }
            }
        } else if !p.linked {
            return Err(INVALID_OPERATION);
        } else if let Some(e) = &p.exe {
            for &(i, slot) in &e.attributes {
                let g = &e.stages[0].code.globals[i];
                if let Some(k) = g.element(name) {
                    return Ok((slot + k * cols(g.val.ty)) as i32);
                }
            }
        }
        Ok(-1)
    }
    pub fn variable(&mut self, id: u32, index: u32, uniform: bool) -> Gl<(&str, i32, u32)> {
        if uniform {
            let u = self
                .program(id)?
                .uniforms()?
                .get(index as usize)
                .ok_or(INVALID_VALUE)?;
            Ok((&u.name, u.count as i32, u.ty))
        } else {
            let p = self.program(id)?;
            if !p.linked {
                return Err(INVALID_OPERATION);
            }
            let g = p
                .exe
                .as_ref()
                .ok_or(INVALID_VALUE)?
                .active_attributes()
                .nth(index as usize)
                .ok_or(INVALID_VALUE)?;
            Ok((&g.name, g.val.array.max(1) as i32, g.val.ty))
        }
    }
}
