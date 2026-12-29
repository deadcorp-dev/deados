//! GLSL 4.30 scalar compute shaders. The linked instance owns its uniforms,
//! while the immutable expression graph can outlive shader recompilation.
use super::{FLOAT, Gl, INVALID_OPERATION, Programs, Rc, Result, Uniform, Vec};
use core::cell::Cell;
mod parse;
pub(super) use parse::compile;
mod execute;
pub(crate) use execute::{Dense, Plan};

pub(crate) const SHADER: u32 = 0x91b9;
pub(crate) const MAX_SIZE: [u32; 3] = [1024, 1024, 64];
pub(crate) const MAX_GROUPS: [u32; 3] = [65535; 3];
pub(crate) const MAX_INVOCATIONS: u32 = 1024;
const UINT: u32 = 0x1405;
const NODES: usize = 128;

#[derive(Clone, Copy)]
enum Input {
    Global,
    Local,
    Group,
    Size,
    Groups,
    Index,
}

#[derive(Clone, Copy)]
enum Binary {
    Add,
    Sub,
    Mul,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Min,
    Max,
    Mask(Comparison),
    FloatAdd,
    FloatSub,
    FloatMul,
}
#[derive(Clone, Copy)]
enum Node {
    Constant(u32),
    Uniform(usize),
    Input(Input, usize),
    Load(usize, usize),
    Binary(Binary, usize, usize),
}
#[derive(Clone, Copy)]
enum Comparison {
    Lt,
    Le,
    Eq,
    Ne,
    Ge,
    Gt,
}

struct Guard {
    end: usize,
    lhs: usize,
    test: Comparison,
    rhs: usize,
}

#[derive(Default)]
pub(super) struct Kernel {
    local: Option<[u32; 3]>,
    pub(super) uniforms: Vec<Uniform>,
    nodes: Vec<Node>,
    guard: Option<Guard>,
    destination: usize,
    index: usize,
    value: usize,
    floating: bool,
}

pub(crate) struct Instance {
    pub(super) kernel: Rc<Kernel>,
    pub(crate) local: [u32; 3],
    values: Vec<Cell<u32>>,
}

impl Instance {
    pub(super) fn link(kernel: Rc<Kernel>) -> Result<Self> {
        let local = kernel.local.ok_or("missing compute work group size")?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(kernel.uniforms.len())
            .map_err(|_| "compute uniform allocation failed")?;
        values.resize_with(kernel.uniforms.len(), Cell::default);
        Ok(Self {
            kernel,
            local,
            values,
        })
    }

    pub(crate) fn destination(&self) -> usize {
        self.kernel.destination
    }
    pub(crate) fn floating(&self) -> bool {
        self.kernel.floating
    }

    pub(super) fn set(
        &self,
        loc: i32,
        count: i32,
        ty: u32,
        mut get: impl FnMut(usize) -> f32,
    ) -> Gl<()> {
        if loc == -1 {
            return Ok(());
        }
        let i = loc as usize;
        if count > 1 || self.kernel.uniforms.get(i).is_none_or(|u| u.ty != ty) {
            return Err(INVALID_OPERATION);
        }
        if count == 1 {
            self.values[i].set(get(0).to_bits());
        }
        Ok(())
    }
}

impl Programs {
    pub(super) fn compute_uniform(
        &mut self,
        id: u32,
        loc: i32,
        capacity: Option<i32>,
    ) -> Gl<Option<(u32, u32)>> {
        let p = self.program(id)?;
        let Some(c) = p.compute.as_ref() else {
            return Ok(None);
        };
        if !p.linked || capacity.is_some_and(|n| n < 4) {
            return Err(INVALID_OPERATION);
        }
        let i = loc as usize;
        let u = c.kernel.uniforms.get(i).ok_or(INVALID_OPERATION)?;
        Ok(Some((u.ty, c.values[i].get())))
    }
}
