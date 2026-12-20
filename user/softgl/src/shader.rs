//! Programmable vertex and fragment stages for the software rasterizer.
pub(crate) mod batch;
mod blocks;
use blocks::{Block, Declaration, Field};
pub(super) const STAGE_BLOCKS: usize = 12;
pub(super) const BLOCK_BYTES: usize = 16384;
mod compile;
pub(crate) mod feedback;
mod preprocess;
mod specialize;
mod vm;
pub(crate) use specialize::{Shaded, Special};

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
const MAT2: u32 = 0x8b5a;
const MAT3: u32 = 0x8b5b;
const MAT4: u32 = 0x8b5c;
const TEX: u32 = 0x8b5e;
const SHADOW: u32 = 0x8b62;

fn width(ty: u32) -> usize {
    match ty {
        VEC2 | MAT2 => 2,
        VEC3 | MAT3 => 3,
        VEC4 | MAT4 => 4,
        _ => 1,
    }
}
fn cols(ty: u32) -> usize {
    if (MAT2..=MAT4).contains(&ty) {
        width(ty)
    } else {
        1
    }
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
    Builtin,
    Output,
}
struct Global {
    field: Option<Field>,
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
        let state = RefCell::new(Machine::new(&code.initial)?);
        Ok(Self { code, state })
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
        // Reserve explicitly bound locations before assigning any free
        // ones. Inactive names do not participate in collision checks.
        for explicit in [true, false] {
            for g in f
                .globals
                .iter()
                .filter(|g| g.kind == Storage::Output && g.used)
            {
                let binding = bindings.iter().find(|b| b.0 == g.name);
                if binding.is_some() != explicit {
                    continue;
                }
                let i = binding
                    .map(|b| b.1)
                    .or_else(|| slots.iter().position(Option::is_none))
                    .ok_or("too many fragment outputs")?;
                if slots[i].replace(g.val.at).is_some() {
                    return Err("fragment output binding collision");
                }
            }
        }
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
    attributes: Vec<(usize, usize)>,
    vary: Vec<(usize, usize)>,
    special: specialize::Scratch,
}
impl Executable {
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
        let mut uniforms: Vec<Uniform> = Vec::new();
        let mut loc = 0;
        for (i, c) in [&v, &f].iter().enumerate() {
            for g in c
                .globals
                .iter()
                .filter(|g| g.used && g.kind == Storage::Uniform && g.field.is_none())
            {
                let count = g.val.array.max(1);
                if let Some(u) = uniforms
                    .iter_mut()
                    .find(|u| u.name.trim_end_matches("[0]") == g.name)
                {
                    if count != u.count
                        || g.val.ty != u.ty
                        || u.name.ends_with("[0]") != (g.val.array != 0)
                    {
                        return Err("uniform types disagree");
                    }
                    u.regs[i] = Some(g.val.at);
                } else {
                    let mut regs = [None; 2];
                    regs[i] = Some(g.val.at);
                    let mut name = g.name.clone();
                    if g.val.array > 0 {
                        name.push_str("[0]")
                    }
                    uniforms.push(Uniform {
                        field: None,
                        name,
                        ty: g.val.ty,
                        count,
                        location: loc,
                        regs,
                    });
                    loc += count
                }
            }
        }
        let blocks = blocks::link([&v, &f], &mut uniforms)?;
        let mut taken = [false; 16];
        for explicit in [true, false] {
            for (j, g) in v
                .globals
                .iter()
                .enumerate()
                .filter(|(_, g)| g.kind == Storage::Attribute && g.used)
            {
                let bind = bindings.iter().find(|b| b.0 == g.name);
                if bind.is_some() != explicit {
                    continue;
                }
                if g.val.size() != 1 {
                    return Err("unsupported attribute type");
                }
                let slot = bind
                    .map(|b| b.1)
                    .or_else(|| taken.iter().position(|&x| !x))
                    .ok_or("too many attributes")?;
                if taken[slot] {
                    return Err("attribute binding collision");
                }
                taken[slot] = true;
                attributes.push((j, slot))
            }
        }
        for g in f
            .globals
            .iter()
            .filter(|g| g.kind == Storage::Varying && g.used)
        {
            let src = v
                .globals
                .iter()
                .find(|a| a.name == g.name && a.kind == Storage::Varying)
                .ok_or("missing vertex varying")?;
            if src.val.ty != g.val.ty || src.val.array != g.val.array {
                return Err("varying types disagree");
            }
            for i in 0..g.val.size() {
                vary.push((src.val.at + i, g.val.at + i))
            }
        }
        if vary.len() > VARYINGS {
            return Err("varying limit");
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
                        | vm::Builtin::Shadow { .. },
                    ..
                )
            )
        });
        Ok(Self {
            // The packet compiler emits one color. Keep all indexed
            // results in the scalar register file until blending finishes.
            batch: if outputs.single() && f.frag_depth.is_none() {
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
            stages: [Stage::new(v)?, Stage::new(f)?],
            uniforms,
            attributes,
            vary,
        })
    }
    pub(super) fn vertex(
        &self,
        tex: &Textures,
        vertex: usize,
        instance: u32,
        mut fetch: impl FnMut(usize) -> Option<V>,
    ) -> Option<Vertex> {
        let stage = &self.stages[0];
        let mut state = stage.state.borrow_mut();
        if let Some(i) = stage.code.vertex_id {
            state.r[i] = [vertex as f32; 4];
        }
        if let Some(i) = stage.code.instance_id {
            state.r[i] = [instance as f32; 4];
        }
        for &(j, slot) in &self.attributes {
            state.r[stage.code.globals[j].val.at] = fetch(slot)?;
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
    ) -> impl Iterator<Item = (usize, (usize, usize, crate::texture::SampleUse))> + '_ {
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
                Some((pc, (stage.state.borrow().r[unit][0] as usize, k, usage)))
            })
    }

    /// Only lower a complete single-output shader. Literal registers
    /// and uniform storage are draw-invariant. Other VM registers can
    /// contain fragment inputs or values from a previous invocation.
    pub(super) fn pixel_expression(&self) -> Option<crate::PixelExpr> {
        use crate::{PixelExpr, PixelOp};
        use vm::Builtin::{Add, Mul, Neg, Sub, Tex};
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
                Op::Math(Tex, d, _, _) => (d, PixelExpr::sample(i + 1)),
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

    /// Recognize a single unmodified texture2D result and a direct
    /// interpolated UV. Re-read the current sampler binding every draw.
    pub(super) fn texture_varying(&self) -> Option<(usize, usize)> {
        if self.writes_depth() || !self.outputs.single() {
            return None;
        }
        let stage = &self.stages[1];
        let [
            Op::Jump(1),
            Op::Math(vm::Builtin::Tex, dst, _, _),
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
        tex: &Textures,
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
    fn valid(&self) -> bool {
        self.uniforms
            .iter()
            .filter(|u| matches!(u.ty, TEX | SHADOW))
            .all(|u| {
                u.regs.iter().zip(&self.stages).all(|(&at, s)| {
                    at.is_none_or(|at| {
                        s.state.borrow().r[at..at + u.count]
                            .iter()
                            .all(|v| (0.0..16.0).contains(&v[0]))
                    })
                })
            })
    }
}
#[derive(Default)]
struct Shader {
    id: u32,
    fragment: bool,
    source: Vec<u8>,
    code: Option<Rc<Code>>,
    log: String,
    deleted: bool,
}
#[derive(Default)]
struct Program {
    selection: feedback::Selection,
    id: u32,
    attached: Vec<u32>,
    bindings: Vec<(String, usize)>,
    frag_bindings: Vec<(String, usize)>,
    log: String,
    exe: Option<Executable>,
    linked: bool,
    valid: bool,
    deleted: bool,
}

#[derive(Default)]
pub struct Programs {
    pub(crate) capturing: Option<u32>,
    next: u32,
    shaders: Vec<Shader>,
    programs: Vec<Program>,
    current: Option<usize>,
}

impl Programs {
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
            if !matches!(t, 0x8b30 | 0x8b31) {
                return Err(INVALID_ENUM);
            }
            self.shaders.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
            self.shaders.push(Shader {
                id,
                fragment: t == 0x8b30,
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
        let result = core::str::from_utf8(&s.source)
            .map_err(|_| String::from("non-ASCII shader source"))
            .and_then(|src| compile::compile(src, s.fragment));
        match result {
            Ok(code) => {
                s.code = Some(Rc::new(code));
                s.log.clear()
            }
            Err(e) => {
                s.code = None;
                s.log = e
            }
        }
        Ok(())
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
    fn collect(&mut self) {
        let current = self.current_id();
        self.programs.retain(|p| !p.deleted || p.id == current);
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
        let exe = self.executable(id).map_err(|_| INVALID_OPERATION)?;
        let Outputs::Indexed(slots) = &exe.outputs else {
            return Ok(-1);
        };
        let output = exe.stages[1]
            .code
            .globals
            .iter()
            .find(|g| g.kind == Storage::Output && g.name == name);
        Ok(output
            .and_then(|g| slots.iter().position(|&s| s == Some(g.val.at)))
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
        if self.capturing.is_some() && self.current_id() == id {
            return Err(INVALID_OPERATION);
        }
        self.program(id)?;
        let p = self
            .programs
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(INVALID_VALUE)?;
        let stage = |fragment: bool| {
            let mut matching = self
                .shaders
                .iter()
                .filter(|s| s.fragment == fragment && p.attached.contains(&s.id));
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
                .any(|s| s.fragment && p.attached.contains(&s.id));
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
                p.exe = Some(exe);
                p.log.clear()
            }
            Err(e) => p.log = e.into(),
        }
        Ok(())
    }
    pub fn validate(&mut self, id: u32) -> Gl<()> {
        let p = self.program(id)?;
        p.valid = p.linked && p.exe.as_ref().is_some_and(Executable::valid);
        if p.linked {
            p.log = if p.valid {
                String::new()
            } else {
                "invalid sampler unit".into()
            }
        }
        Ok(())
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
                0x8b81 => s.code.is_some() as i32,
                0x8b84 => len(s.log.len()),
                0x8b88 => len(s.source.len()),
                0x8b4f => {
                    if s.fragment {
                        0x8b30
                    } else {
                        0x8b31
                    }
                }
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
            0x8b86 => exe.map_or(0, |e| e.uniforms.len() as i32),
            0x8b87 => exe.map_or(0, |e| {
                e.uniforms
                    .iter()
                    .map(|u| len(u.name.len()))
                    .max()
                    .unwrap_or(0)
            }),
            0x8b89 => exe.map_or(0, |e| e.attributes.len() as i32),
            0x8b8a => exe.map_or(0, |e| {
                e.attributes
                    .iter()
                    .map(|&(i, _)| len(e.stages[0].code.globals[i].name.len()))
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
        let e = self.executable(id)?;
        if uniform {
            for u in e.uniforms.iter().filter(|u| u.field.is_none()) {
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
        } else {
            for &(i, slot) in &e.attributes {
                if e.stages[0].code.globals[i].name == name {
                    return Ok(slot as i32);
                }
            }
        }
        Ok(-1)
    }
    pub fn variable(&mut self, id: u32, index: u32, uniform: bool) -> Gl<(&str, i32, u32)> {
        let e = self.executable(id)?;
        if uniform {
            let u = e.uniforms.get(index as usize).ok_or(INVALID_VALUE)?;
            Ok((&u.name, u.count as i32, u.ty))
        } else {
            let &(j, _) = e.attributes.get(index as usize).ok_or(INVALID_VALUE)?;
            let g = &e.stages[0].code.globals[j];
            Ok((&g.name, 1, g.val.ty))
        }
    }
    pub fn uniform(
        &self,
        location: i32,
        count: i32,
        ty: u32,
        transpose: bool,
        mut get: impl FnMut(usize) -> f32,
    ) -> Gl<()> {
        if count < 0 {
            return Err(INVALID_VALUE);
        }
        let e = self.active().ok_or(INVALID_OPERATION)?;
        if location == -1 {
            return Ok(());
        }
        let loc = location as usize;
        let u = e
            .uniforms
            .iter()
            .find(|u| u.field.is_none() && (u.location..u.location + u.count).contains(&loc))
            .ok_or(INVALID_OPERATION)?;
        let compatible = u.ty == ty
            || matches!(u.ty, TEX | SHADOW) && ty == INT
            || u.ty == BOOL && matches!(ty, INT | FLOAT);
        if !compatible || count > 1 && !u.name.ends_with("[0]") {
            return Err(INVALID_OPERATION);
        }
        let offset = loc - u.location;
        let n = width(u.ty);
        let stride = cols(u.ty);
        for j in 0..(count as usize).min(u.count - offset) {
            for k in 0..stride {
                let base = j * stride * n;
                let mut v = [0.; 4];
                if n == 1 {
                    let val = get(base);
                    v = [if u.ty == BOOL {
                        (val != 0.) as u8 as f32
                    } else {
                        val
                    }; 4]
                } else {
                    for i in 0..n {
                        v[i] = get(base
                            + if transpose && stride > 1 {
                                i * n + k
                            } else {
                                k * n + i
                            })
                    }
                }
                for (&at, stage) in u.regs.iter().zip(&e.stages) {
                    if let Some(at) = at {
                        stage.state.borrow_mut().r[at + (offset + j) * stride + k] = v
                    }
                }
            }
        }
        Ok(())
    }
}
