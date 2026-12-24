//! Lower side-effect-free fragment bytecode to a per-component dataflow
//! graph. Each live node produces one channel for a packet of pixels. Moves,
//! swizzles and constructor inserts only rename values. Other bytecode,
//! including loops and dynamic indexing, stays on the scalar interpreter.
use super::{Batch, Kind, Node, Slot, splat_row};
use crate::shader::{Code, Op, Storage, vm::Builtin as B};
use alloc::vec::Vec;
use core::{array::from_fn, cell::RefCell};

type Vector = [Slot; 4];
const LIMIT: usize = 4096;
struct Builder {
    nodes: Vec<Node>,
    regs: Vec<Vector>,
    killed: Slot,
    left: usize,
}

impl Batch {
    pub(in crate::shader) fn compile(
        code: &Code,
        vary: &[(usize, usize)],
    ) -> Option<RefCell<Self>> {
        if code.initial.len() > 512 {
            return None;
        }
        let mut b = Builder {
            nodes: Vec::new(),
            regs: Vec::new(),
            killed: 0,
            left: 1024,
        };
        b.nodes.try_reserve(LIMIT).ok()?;
        b.regs.try_reserve(code.initial.len()).ok()?;
        b.push(Kind::Zero, [0; 3])?;
        b.push(Kind::One, [0; 3])?;
        for (reg, value) in code.initial.iter().enumerate() {
            let mut v = [0; 4];
            // Alias equal constant lanes. Uniforms have independent
            // components, except scalar registers which are splats.
            let input = reg <= 2
                || code.globals.iter().any(|g| {
                    g.kind == Storage::Uniform
                        && (g.val.at..g.val.at + g.val.size()).contains(&reg)
                        && g.val.width() > 1
                });
            for j in 0..4 {
                v[j] = if !input && value[j].to_bits() == value[0].to_bits() && j != 0 {
                    v[0]
                } else {
                    b.push(Kind::Input(reg as u16, j as u8), [0; 3])?
                };
            }
            b.regs.push(v);
        }
        for (slot, &(_, reg)) in vary.iter().enumerate() {
            for j in 0..4 {
                b.regs[reg][j] = b.push(Kind::Vary(slot as u8, j as u8), [0; 3])?
            }
        }
        b.block(&code.ops, 0, code.ops.len(), 0, true)?;
        b.finish()
    }
}
impl Builder {
    fn push(&mut self, kind: Kind, args: [Slot; 3]) -> Option<Slot> {
        if self.nodes.len() >= LIMIT {
            return None;
        }
        self.nodes.push(Node { kind, args });
        Some((self.nodes.len() - 1) as Slot)
    }
    fn node(&mut self, kind: Kind, args: [Slot; 3]) -> Option<Slot> {
        let node = Node { kind, args };
        let end = self.nodes.len();
        if let Some(i) = self.nodes[end.saturating_sub(48)..]
            .iter()
            .rev()
            .position(|v| *v == node)
        {
            return Some((end - i - 1) as Slot);
        }
        self.push(kind, args)
    }
    fn select(&mut self, test: Slot, a: Slot, b: Slot) -> Option<Slot> {
        if a == b {
            Some(a)
        } else {
            self.node(Kind::Select, [test, a, b])
        }
    }
    fn block(
        &mut self,
        ops: &[Op],
        mut pc: usize,
        end: usize,
        depth: usize,
        returns: bool,
    ) -> Option<()> {
        if depth >= 12 || end > ops.len() || pc > end {
            return None;
        }
        while pc < end {
            self.left = self.left.checked_sub(1)?;
            let op = ops[pc];
            pc += 1;
            match op {
                Op::Ret => return returns.then_some(()),
                Op::Jump(to) if to >= pc && to <= end => pc = to,
                Op::Kill => self.killed = 1,
                Op::Call(to) if to < pc => self.block(ops, to, pc - 1, depth + 1, true)?,
                Op::False(test, other) if other >= pc && other <= end => {
                    let condition = self.regs[test][0];
                    let (then_end, join) = match ops[other - 1] {
                        Op::Jump(j) if j >= other && j <= end => (other - 1, j),
                        _ => (other, other),
                    };
                    // Both arms are pure except discard. Merge their values
                    // and the discard mask at the structured branch join.
                    let mut before = Vec::new();
                    before.try_reserve_exact(self.regs.len()).ok()?;
                    before.extend_from_slice(&self.regs);
                    let saved = self.killed;
                    self.block(ops, pc, then_end, depth + 1, false)?;
                    let yes = self.killed;
                    core::mem::swap(&mut self.regs, &mut before);
                    self.killed = saved;
                    self.block(ops, other, join, depth + 1, false)?;
                    self.killed = self.select(condition, yes, self.killed)?;
                    for (i, v) in before.into_iter().enumerate() {
                        for j in 0..4 {
                            self.regs[i][j] = self.select(condition, v[j], self.regs[i][j])?;
                        }
                    }
                    pc = join;
                }
                Op::Mov(d, a) => self.regs[d] = self.regs[a],
                Op::Shuffle(d, a, mask) => self.regs[d] = mask.map(|k| self.regs[a][k as usize]),
                Op::Insert(d, a, mask, n) => {
                    let src = self.regs[a];
                    for j in 0..n {
                        self.regs[d][mask[j] as usize] = src[j]
                    }
                }
                Op::Math(op, d, [a, b, c], n) => {
                    self.regs[d] = self.math(op, self.regs[a], self.regs[b], self.regs[c], n)?;
                }
                Op::Mat(d, m, v, [outputs, n], transpose) => {
                    let mut result = [0; 4];
                    for j in 0..outputs {
                        let row = if transpose {
                            self.regs[m + j]
                        } else {
                            from_fn(|i| if i < n { self.regs[m + i][j] } else { 0 })
                        };
                        result[j] = self.dot(row, self.regs[v], n, !transpose)?;
                    }
                    self.regs[d] = result;
                }
                _ => return None,
            }
        }
        (!returns).then_some(())
    }
    fn dot(&mut self, a: Vector, b: Vector, n: usize, add_zero: bool) -> Option<Slot> {
        let mut sum = 0;
        for i in 0..n {
            let prod = self.node(Kind::Mul, [a[i], b[i], 0])?;
            sum = if i == 0 && !add_zero {
                prod
            } else {
                self.node(Kind::Add, [sum, prod, 0])?
            };
        }
        Some(sum)
    }
    fn math(&mut self, op: B, a: Vector, b: Vector, c: Vector, n: usize) -> Option<Vector> {
        use Kind::*;
        let mut out = [0; 4];
        match op {
            B::Tex | B::Tex1D => {
                let line = op == B::Tex1D;
                let Kind::Input(sampler, 0) = self.nodes[a[0] as usize].kind else {
                    return None;
                };
                if sampler <= 2 {
                    return None;
                }
                // The fast path differentiates direct (including swizzled)
                // interpolants. Transformed coordinates use the VM.
                for k in &b[..if line { 1 } else { 2 }] {
                    if !matches!(self.nodes[*k as usize].kind, Vary(..)) {
                        return None;
                    }
                }
                let base = self.push(
                    Texture(sampler, line),
                    [b[0], if line { b[0] } else { b[1] }, 0],
                )?;
                out[0] = base;
                for i in 1..4 {
                    out[i] = self.push(Channel, [base, 0, 0])?
                }
            }
            B::Dot => out = [self.dot(a, b, n, false)?; 4],
            B::Length | B::Normalize => {
                let sum = self.dot(a, a, n, false)?;
                let len = self.node(Sqrt, [sum, 0, 0])?;
                if op == B::Length {
                    return Some([len; 4]);
                }
                for j in 0..4 {
                    out[j] = self.node(Unit, [a[j], len, 0])?
                }
            }
            B::Eq | B::Ne | B::Lt | B::Le | B::Gt | B::Ge | B::Not | B::And | B::Or => {
                if matches!(op, B::Eq | B::Ne) && n > 1 {
                    return None;
                }
                out = [self.node(Test(op), [a[0], b[0], 0])?; 4]
            }
            _ => {
                let (kind, arity) = match op {
                    B::Add => (Add, 2),
                    B::Sub => (Sub, 2),
                    B::Mul => (Mul, 2),
                    B::Div => (Div, 2),
                    B::Neg => (Neg, 1),
                    B::Min => (Min, 2),
                    B::Max => (Max, 2),
                    B::Abs => (Abs, 1),
                    B::Sqrt => (Sqrt, 1),
                    B::Pow => (Pow, 2),
                    B::Exp2 => (Exp2, 1),
                    B::Log2 => (Log2, 1),
                    B::Mix => (Mix, 3),
                    B::Clamp => (Clamp, 3),
                    B::Step => (Step, 2),
                    _ => return None,
                };
                for j in 0..4 {
                    out[j] = self.node(
                        kind,
                        [
                            a[j],
                            if arity >= 2 { b[j] } else { 0 },
                            if arity >= 3 { c[j] } else { 0 },
                        ],
                    )?
                }
            }
        }
        Some(out)
    }
    fn finish(self) -> Option<RefCell<Batch>> {
        let mut live = Vec::new();
        live.try_reserve_exact(self.nodes.len()).ok()?;
        live.resize(self.nodes.len(), false);
        for id in self.regs[0].into_iter().chain([self.killed, 0]) {
            live[id as usize] = true
        }
        for (i, node) in self.nodes.iter().enumerate().rev() {
            if live[i] {
                for id in node.args {
                    live[id as usize] = true
                }
            }
        }
        let mut remap = Vec::new();
        let mut plan = Vec::new();
        remap.try_reserve_exact(live.len()).ok()?;
        plan.try_reserve_exact(live.len()).ok()?;
        // Reserve all four consecutive channels even for partially used samples.
        for (i, mut node) in self.nodes.into_iter().enumerate() {
            remap.push(plan.len() as Slot);
            if !live[i] && !(node.kind == Kind::Channel && live[node.args[0] as usize]) {
                continue;
            }
            node.args = node.args.map(|id| remap[id as usize]);
            plan.push(node)
        }
        let mut const_slots = Vec::new();
        let mut exec = Vec::new();
        for (d, &node) in plan.iter().enumerate() {
            let slot = d as Slot;
            match node.kind {
                Kind::Zero | Kind::One => {
                    const_slots.try_reserve(1).ok()?;
                    const_slots.push((slot, node.kind));
                }
                Kind::Input(j, _) if j != 1 => {
                    const_slots.try_reserve(1).ok()?;
                    const_slots.push((slot, node.kind));
                }
                Kind::Channel => {}
                _ => {
                    exec.try_reserve(1).ok()?;
                    exec.push((slot, node));
                }
            }
        }
        let mut scratch = Vec::new();
        scratch.try_reserve_exact(plan.len()).ok()?;
        scratch.resize(plan.len(), splat_row(0.));
        let kill = remap[self.killed as usize];
        let has_kill = self.killed != 0;
        Some(RefCell::new(Batch {
            plan,
            const_slots,
            exec,
            scratch,
            output: self.regs[0].map(|i| remap[i as usize]),
            kill,
            has_kill,
        }))
    }
}
