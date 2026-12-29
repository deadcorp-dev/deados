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
type Row = [F4; 4];
type Slot = u16;
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Zero,
    One,
    Input(u16, u8),
    Vary(u8, u8),
    Texture(u16, bool),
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
    const_slots: Vec<(Slot, Kind)>,
    exec: Vec<(Slot, Node)>,
    scratch: Vec<Row>,
    output: [Slot; 4],
    kill: Slot,
    has_kill: bool,
}

#[inline]
pub(super) fn splat_row(v: f32) -> Row {
    let s = F4::splat(v);
    [s, s, s, s]
}

#[inline]
fn load_row(v: &[f32; LANES]) -> Row {
    [
        F4::from([v[0], v[1], v[2], v[3]]),
        F4::from([v[4], v[5], v[6], v[7]]),
        F4::from([v[8], v[9], v[10], v[11]]),
        F4::from([v[12], v[13], v[14], v[15]]),
    ]
}

#[inline]
fn row_array(r: &Row) -> [f32; LANES] {
    let a = r[0].array();
    let b = r[1].array();
    let c = r[2].array();
    let d = r[3].array();
    [
        a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3], d[0], d[1], d[2],
        d[3],
    ]
}

#[inline]
fn map_scalar(r: &Row, f: impl Fn(f32) -> f32) -> Row {
    [0, 1, 2, 3].map(|g| F4::from(r[g].array().map(&f)))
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
    pub coord: [[f32; LANES]; 4],
    pub weights: [[f32; LANES]; 3],
    pub scale: [f32; LANES],
}
impl Packet {
    #[inline]
    pub fn push(&mut self, at: usize, coord: V, w: [f32; 3], scale: f32) {
        let j = self.count;
        self.at[j] = at;
        self.coord[0][j] = coord[0];
        self.coord[1][j] = coord[1];
        self.coord[2][j] = coord[2];
        self.coord[3][j] = coord[3];
        self.weights[0][j] = w[0];
        self.weights[1][j] = w[1];
        self.weights[2][j] = w[2];
        self.scale[j] = scale;
        self.count += 1
    }
}
pub(crate) struct Triangle<'a> {
    pub tri: &'a [Vertex; 3],
    pub dx: [f32; 3],
    pub dy: [f32; 3],
}
impl Triangle<'_> {
    #[inline]
    fn values(&self, slot: u8, channel: u8) -> [f32; 3] {
        [
            self.tri[0].vary[slot as usize][channel as usize],
            self.tri[1].vary[slot as usize][channel as usize],
            self.tri[2].vary[slot as usize][channel as usize],
        ]
    }
    fn gradient(&self, scale: &Row, val: &Row, kind: Kind) -> [Row; 2] {
        let Kind::Vary(slot, channel) = kind else {
            unreachable!()
        };
        let [a, b, c] = self.values(slot, channel);
        let grad = |d: [f32; 3]| -> Row {
            let u = F4::splat(d[0] * self.tri[0].p[3]);
            let v = F4::splat(d[1] * self.tri[1].p[3]);
            let w = F4::splat(d[2] * self.tri[2].p[3]);
            let fa = F4::splat(a);
            let fb = F4::splat(b);
            let fc = F4::splat(c);
            [0, 1, 2, 3].map(|g| {
                let z = val[g];
                (u * (fa - z) + v * (fb - z) + w * (fc - z)) * scale[g]
            })
        };
        // Mip footprints only use squares, so the y orientation cancels.
        [grad(self.dx), grad(self.dy)]
    }
}

#[inline]
fn map1(a: &Row, f: impl Fn(F4) -> F4) -> Row {
    [f(a[0]), f(a[1]), f(a[2]), f(a[3])]
}
#[inline]
fn map2(a: &Row, b: &Row, f: impl Fn(F4, F4) -> F4) -> Row {
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2]), f(a[3], b[3])]
}
#[inline]
fn map3(a: &Row, b: &Row, c: &Row, f: impl Fn(F4, F4, F4) -> F4) -> Row {
    [
        f(a[0], b[0], c[0]),
        f(a[1], b[1], c[1]),
        f(a[2], b[2], c[2]),
        f(a[3], b[3], c[3]),
    ]
}

fn test(op: Builtin, a: &Row, b: &Row) -> Row {
    use Builtin::*;
    match op {
        Lt => map2(a, b, F4::cmp_lt),
        Le => map2(a, b, F4::cmp_le),
        Gt => map2(a, b, F4::cmp_gt),
        Ge => map2(a, b, F4::cmp_ge),
        Eq => map2(a, b, F4::cmp_eq),
        Ne => map2(a, b, F4::cmp_ne),
        Not => map1(a, F4::cmp_not),
        And => map2(a, b, F4::cmp_and),
        Or => map2(a, b, F4::cmp_or),
        _ => unreachable!(),
    }
}

impl Runner<'_> {
    pub fn prepare(&mut self, front: bool) {
        let Batch {
            const_slots,
            scratch,
            ..
        } = &mut *self.batch;
        let front_row = splat_row(if front { 1. } else { 0. });
        for &(slot, kind) in const_slots.iter() {
            scratch[slot as usize] = match kind {
                Kind::Zero => splat_row(0.),
                Kind::One => splat_row(1.),
                Kind::Input(2, _) => front_row,
                Kind::Input(j, k) => splat_row(self.params.r[j as usize][k as usize]),
                _ => unreachable!(),
            };
        }
    }

    fn eval(&mut self, textures: &Textures, tri: &Triangle<'_>, p: &Packet) {
        use Kind::*;
        let Batch {
            plan,
            exec,
            scratch: r,
            ..
        } = &mut *self.batch;
        let w0 = load_row(&p.weights[0]);
        let w1 = load_row(&p.weights[1]);
        let w2 = load_row(&p.weights[2]);
        let scale = load_row(&p.scale);
        for &(slot, node) in exec.iter() {
            let d = slot as usize;
            let [a, b, c] = node.args.map(usize::from);
            r[d] = match node.kind {
                Input(1, k) => load_row(&p.coord[k as usize]),
                Vary(vslot, channel) => {
                    let [x, y, z] = tri.values(vslot, channel);
                    let fx = F4::splat(x);
                    let fy = F4::splat(y);
                    let fz = F4::splat(z);
                    [0, 1, 2, 3].map(|g| (w0[g] * fx + w1[g] * fy + w2[g] * fz) * scale[g])
                }
                Texture(unit, line) => {
                    let u = r[a];
                    let v = if line { splat_row(0.5) } else { r[b] };
                    let binding = crate::texture::TextureUnit::ordinary(
                        self.params.r[unit as usize][0] as usize,
                        line,
                    );
                    let Some(tex) = textures.sampler_at(binding) else {
                        let zero = splat_row(0.);
                        r[d] = zero;
                        r[d + 1] = zero;
                        r[d + 2] = zero;
                        r[d + 3] = splat_row(1.);
                        continue;
                    };
                    let out: &mut [Row; 4] = (&mut r[d..d + 4]).try_into().unwrap();
                    if tex.lookup_fixed_batch(&u, &v, p.count, out) {
                        continue;
                    }
                    let [w, h] = tex.size();
                    let du = tri.gradient(&scale, &u, plan[a].kind);
                    let dv = if line {
                        [splat_row(0.); 2]
                    } else {
                        tri.gradient(&scale, &v, plan[b].kind)
                    };
                    let ua = row_array(&u);
                    let va = row_array(&v);
                    let dux = row_array(&du[0]);
                    let duy = row_array(&du[1]);
                    let dvx = row_array(&dv[0]);
                    let dvy = row_array(&dv[1]);
                    let mut tmp = [[0.0f32; LANES]; 4];
                    for i in 0..p.count {
                        let x0 = w * dux[i];
                        let y0 = h * dvx[i];
                        let x1 = w * duy[i];
                        let y1 = h * dvy[i];
                        let rho = (x0 * x0 + y0 * y0).max(x1 * x1 + y1 * y1);
                        let value = tex.lookup([ua[i], va[i]], rho);
                        tmp[0][i] = value[0];
                        tmp[1][i] = value[1];
                        tmp[2][i] = value[2];
                        tmp[3][i] = value[3];
                    }
                    r[d] = load_row(&tmp[0]);
                    r[d + 1] = load_row(&tmp[1]);
                    r[d + 2] = load_row(&tmp[2]);
                    r[d + 3] = load_row(&tmp[3]);
                    continue;
                }
                Test(op) => test(op, &r[a], &r[b]),
                Select => map3(&r[a], &r[b], &r[c], F4::select),
                Add => map2(&r[a], &r[b], |x, y| x + y),
                Sub => map2(&r[a], &r[b], |x, y| x - y),
                Mul => map2(&r[a], &r[b], |x, y| x * y),
                Div => map2(&r[a], &r[b], |x, y| x / y),
                Neg => map1(&r[a], F4::neg),
                Abs => map1(&r[a], F4::abs),
                Min => map2(&r[a], &r[b], F4::min),
                Max => map2(&r[a], &r[b], F4::max),
                Clamp => map3(&r[a], &r[b], &r[c], F4::clamp),
                Mix => map3(&r[a], &r[b], &r[c], F4::mix),
                Step => map2(&r[a], &r[b], F4::step),
                Unit => map2(&r[a], &r[b], F4::unit),
                Sqrt => map1(&r[a], F4::sqrt),
                Pow => {
                    let va = r[a];
                    let vb = r[b];
                    [0, 1, 2, 3].map(|g| {
                        let a4 = va[g].array();
                        let b4 = vb[g].array();
                        F4::from(from_fn(|k| {
                            if b4[k] == 0. {
                                1.
                            } else {
                                vm::exp2(vm::log2(a4[k]) * b4[k])
                            }
                        }))
                    })
                }
                Exp2 => map_scalar(&r[a], vm::exp2),
                Log2 => map_scalar(&r[a], vm::log2),
                _ => unreachable!(),
            };
        }
    }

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
        self.eval(textures, tri, p);
        let b = &*self.batch;
        let r0 = row_array(&b.scratch[b.output[0] as usize]);
        let r1 = row_array(&b.scratch[b.output[1] as usize]);
        let r2 = row_array(&b.scratch[b.output[2] as usize]);
        let r3 = row_array(&b.scratch[b.output[3] as usize]);
        if b.has_kill {
            let k = row_array(&b.scratch[b.kill as usize]);
            for i in 0..p.count {
                if k[i] == 0. {
                    write(p.at[i], p.coord[2][i], [r0[i], r1[i], r2[i], r3[i]])
                }
            }
        } else {
            for i in 0..p.count {
                write(p.at[i], p.coord[2][i], [r0[i], r1[i], r2[i], r3[i]])
            }
        }
        p.count = 0
    }

    pub fn shade_opaque(
        &mut self,
        textures: &Textures,
        tri: &Triangle<'_>,
        p: &mut Packet,
        depth: &mut [f32],
        depth_write: bool,
        pixels: &mut [u32],
    ) {
        if p.count == 0 {
            return;
        }
        self.eval(textures, tri, p);
        let b = &*self.batch;
        let r0 = b.scratch[b.output[0] as usize];
        let r1 = b.scratch[b.output[1] as usize];
        let r2 = b.scratch[b.output[2] as usize];
        let count = p.count;
        if !b.has_kill {
            let full = count >> 2;
            for g in 0..full {
                let packed = F4::pack_rgb4(r0[g], r1[g], r2[g]);
                let base = g << 2;
                let at0 = p.at[base];
                let contiguous = p.at[base + 1] == at0 + 1
                    && p.at[base + 2] == at0 + 2
                    && p.at[base + 3] == at0 + 3;
                if contiguous {
                    if depth_write {
                        depth[at0..at0 + 4].copy_from_slice(&p.coord[2][base..base + 4]);
                    }
                    pixels[at0..at0 + 4].copy_from_slice(&packed);
                } else if depth_write {
                    for k in 0..4 {
                        let at = p.at[base + k];
                        depth[at] = p.coord[2][base + k];
                        pixels[at] = packed[k];
                    }
                } else {
                    for k in 0..4 {
                        pixels[p.at[base + k]] = packed[k];
                    }
                }
            }
            let rem = count & 3;
            if rem != 0 {
                let packed = F4::pack_rgb4(r0[full], r1[full], r2[full]);
                let base = full << 2;
                for k in 0..rem {
                    let at = p.at[base + k];
                    if depth_write {
                        depth[at] = p.coord[2][base + k];
                    }
                    pixels[at] = packed[k];
                }
            }
        } else {
            let kill = b.scratch[b.kill as usize];
            let groups = (count + 3) >> 2;
            for g in 0..groups {
                let packed = F4::pack_rgb4(r0[g], r1[g], r2[g]);
                let kv = kill[g].array();
                let base = g << 2;
                let lanes = (count - base).min(4);
                for k in 0..lanes {
                    if kv[k] == 0. {
                        let at = p.at[base + k];
                        if depth_write {
                            depth[at] = p.coord[2][base + k];
                        }
                        pixels[at] = packed[k];
                    }
                }
            }
        }
        p.count = 0
    }
}
