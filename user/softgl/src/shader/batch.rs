//! Evaluate each instruction across independent, covered samples of one
//! triangle. The compiler retains execution order for floating-point sums.
mod lower;
use super::{
    Executable, Textures, V, Vertex,
    vm::{self, Builtin},
};
use crate::simd::F4;
use alloc::vec::Vec;
use core::{
    array::from_fn,
    cell::{Ref, RefMut},
};

pub(crate) const LANES: usize = 16;
type Row = [f32; LANES];
type Slot = u16;
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Zero,
    One,
    Input(u16, u8),
    Vary(u8, u8),
    Texture(u16),
    Channel,
    Select,
    Test(Builtin),
    Add,
    Sub,
    Mul,
    Div,
    Neg,
    Abs,
    Min,
    Max,
    Clamp,
    Mix,
    Step,
    Unit,
    Sqrt,
    Pow,
    Exp2,
    Log2,
}
#[derive(Clone, Copy, PartialEq)]
struct Node {
    kind: Kind,
    args: [Slot; 3],
}
pub(super) struct Batch {
    plan: Vec<Node>,
    scratch: Vec<Row>,
    output: [Slot; 4],
    kill: Slot,
}

pub(crate) struct Runner<'a> {
    batch: RefMut<'a, Batch>,
    params: Ref<'a, vm::Machine>,
}
impl Executable {
    pub(crate) fn runner(&self) -> Option<Runner<'_>> {
        Some(Runner {
            batch: self.batch.as_ref()?.borrow_mut(),
            params: self.stages[1].state.borrow(),
        })
    }
}
#[derive(Default)]
pub(crate) struct Packet {
    pub count: usize,
    pub at: [usize; LANES],
    pub coord: [Row; 4],
    pub weights: [Row; 3],
    pub scale: Row,
}
impl Packet {
    #[inline]
    pub fn push(&mut self, at: usize, coord: V, w: [f32; 3], scale: f32) {
        let j = self.count;
        self.at[j] = at;
        for i in 0..4 {
            self.coord[i][j] = coord[i]
        }
        for i in 0..3 {
            self.weights[i][j] = w[i]
        }
        self.scale[j] = scale;
        self.count += 1
    }
}
pub(crate) struct Triangle<'a> {
    pub tri: &'a [Vertex; 3],
    pub front: bool,
    pub dx: [f32; 3],
    pub dy: [f32; 3],
}
impl Triangle<'_> {
    fn values(&self, slot: u8, channel: u8) -> [f32; 3] {
        from_fn(|i| self.tri[i].vary[slot as usize][channel as usize])
    }
    fn gradient(&self, p: &Packet, val: Row, kind: Kind) -> [Row; 2] {
        let Kind::Vary(slot, channel) = kind else {
            unreachable!()
        };
        let [a, b, c] = self.values(slot, channel);
        let grad = |d: [f32; 3]| {
            let [u, v, w]: [f32; 3] = from_fn(|i| d[i] * self.tri[i].p[3]);
            packed(|i| {
                let z = group(&val, i);
                let x = F4::splat(u) * (F4::splat(a) - z);
                let y = F4::splat(v) * (F4::splat(b) - z);
                let t = F4::splat(w) * (F4::splat(c) - z);
                (x + y + t) * group(&p.scale, i)
            })
        };
        // Mip footprints only use squares, so the y orientation cancels.
        [grad(self.dx), grad(self.dy)]
    }
}

#[inline(always)]
fn packed(f: impl Fn(usize) -> F4) -> Row {
    let mut row = [0.; LANES];
    for (i, dst) in row.chunks_exact_mut(4).enumerate() {
        dst.copy_from_slice(&f(i * 4).array())
    }
    row
}
#[inline(always)]
fn group(v: &Row, i: usize) -> F4 {
    F4::from([v[i], v[i + 1], v[i + 2], v[i + 3]])
}
fn test(op: Builtin, a: Row, b: Row) -> Row {
    use Builtin::*;
    from_fn(|i| {
        let (x, y) = (a[i], b[i]);
        let ok = match op {
            Lt => x < y,
            Le => x <= y,
            Gt => x > y,
            Ge => x >= y,
            Eq => x == y,
            Ne => x != y,
            Not => x == 0.,
            And => x != 0. && y != 0.,
            Or => x != 0. || y != 0.,
            _ => unreachable!(),
        };
        if ok { 1. } else { 0. }
    })
}
impl Runner<'_> {
    pub fn shade(
        &mut self,
        textures: &Textures,
        tri: &Triangle<'_>,
        p: &mut Packet,
        mut write: impl FnMut(usize, f32, V),
    ) {
        if p.count == 0 {
            return;
        }
        use Kind::*;
        let Batch {
            plan,
            scratch: r,
            output,
            kill,
        } = &mut *self.batch;
        for (d, node) in plan.iter().enumerate() {
            let [a, b, c] = node.args.map(usize::from);
            r[d] = match node.kind {
                Zero => [0.; LANES],
                One => [1.; LANES],
                Input(1, k) => p.coord[k as usize],
                Input(2, _) => [if tri.front { 1. } else { 0. }; LANES],
                Input(j, k) => [self.params.r[j as usize][k as usize]; LANES],
                Vary(slot, channel) => {
                    let [x, y, z] = tri.values(slot, channel);
                    packed(|i| {
                        let a = group(&p.weights[0], i) * F4::splat(x);
                        let b = group(&p.weights[1], i) * F4::splat(y);
                        let c = group(&p.weights[2], i) * F4::splat(z);
                        (a + b + c) * group(&p.scale, i)
                    })
                }
                Channel => continue,
                Texture(unit) => {
                    let u = r[a];
                    let v = r[b];
                    let Some(tex) = textures.sampler_at(self.params.r[unit as usize][0] as usize)
                    else {
                        r[d..d + 3].fill([0.; LANES]);
                        r[d + 3] = [1.; LANES];
                        continue;
                    };
                    let [w, h] = tex.size();
                    let du = tri.gradient(p, u, plan[a].kind);
                    let dv = tri.gradient(p, v, plan[b].kind);
                    for i in 0..p.count {
                        let footprint = |axis: usize| {
                            let x = w * du[axis][i];
                            let y = h * dv[axis][i];
                            x * x + y * y
                        };
                        let value = tex.lookup([u[i], v[i]], footprint(0).max(footprint(1)));
                        for j in 0..4 {
                            r[d + j][i] = value[j]
                        }
                    }
                    continue;
                }
                Test(op) => test(op, r[a], r[b]),
                Select => packed(|i| group(&r[a], i).select(group(&r[b], i), group(&r[c], i))),
                Add => packed(|i| group(&r[a], i) + group(&r[b], i)),
                Sub => packed(|i| group(&r[a], i) - group(&r[b], i)),
                Mul => packed(|i| group(&r[a], i) * group(&r[b], i)),
                Div => packed(|i| group(&r[a], i) / group(&r[b], i)),
                Neg => r[a].map(|x| -x),
                Abs => r[a].map(f32::abs),
                Min => from_fn(|i| r[a][i].min(r[b][i])),
                Max => from_fn(|i| r[a][i].max(r[b][i])),
                Clamp => from_fn(|i| r[a][i].max(r[b][i]).min(r[c][i])),
                Mix => packed(|i| group(&r[a], i).mix(group(&r[b], i), group(&r[c], i))),
                Step => from_fn(|i| if r[b][i] < r[a][i] { 0. } else { 1. }),
                Unit => packed(|i| group(&r[a], i).unit(group(&r[b], i))),
                Sqrt => packed(|i| group(&r[a], i).sqrt()),
                Pow => from_fn(|i| {
                    if r[b][i] == 0. {
                        1.
                    } else {
                        vm::exp2(vm::log2(r[a][i]) * r[b][i])
                    }
                }),
                Exp2 => r[a].map(vm::exp2),
                Log2 => r[a].map(vm::log2),
            }
        }
        let rgba = output.map(|id| r[id as usize]);
        for i in 0..p.count {
            if r[*kill as usize][i] == 0. {
                write(p.at[i], p.coord[2][i], from_fn(|j| rgba[j][i]))
            }
        }
        p.count = 0
    }
}
