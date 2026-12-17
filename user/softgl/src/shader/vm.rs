//! Local, bounded vector bytecode. A register holds one scalar (splat),
//! vector or column. Sampler operands refer to texture units, never pointers.
use crate::texture::Textures;
use alloc::vec::Vec;
pub(super) type V = [f32; 4];
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Builtin {
    Add,
    Sub,
    Mul,
    Div,
    Neg,
    Not,
    And,
    Or,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Sin,
    Cos,
    Abs,
    Sqrt,
    Rsqrt,
    Normalize,
    Length,
    Dot,
    Cross,
    Reflect,
    Min,
    Max,
    Floor,
    Fract,
    Mod,
    Clamp,
    Mix,
    Step,
    Sign,
    Pow,
    Exp2,
    Log2,
    Int,
    Any,
    All,
    Less,
    Greater,
    Tex,
    Shadow { projected: bool, scalar: bool },
    Dx,
    Dy,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Op {
    Mov(usize, usize),
    Shuffle(usize, usize, [u8; 4]),
    Insert(usize, usize, [u8; 4], usize),
    Index(usize, usize, usize, usize, usize),
    Lane(usize, usize, usize, usize),
    Math(Builtin, usize, [usize; 3], usize),
    Mat(usize, usize, usize, usize, bool),
    Jump(usize),
    False(usize, usize),
    Call(usize),
    Ret,
    Kill,
}
pub(super) fn dot(a: V, b: V, n: usize) -> f32 {
    let mut v = a[0] * b[0];
    if n >= 2 {
        v += a[1] * b[1]
    }
    if n >= 3 {
        v += a[2] * b[2]
    }
    if n >= 4 {
        v += a[3] * b[3]
    }
    v
}
fn floor(x: f32) -> f32 {
    if x.abs() >= 8388608. {
        return x;
    }
    let t = x as i32 as f32;
    if t > x { t - 1. } else { t }
}
fn sqrt(v: f32) -> f32 {
    let out: f32;
    // SAFETY: both supported targets provide scalar SSE.
    unsafe {
        core::arch::asm!("sqrtss {0}, {1}",out(xmm_reg)out,in(xmm_reg)v,options(pure,nomem,nostack))
    }
    out
}
pub(super) fn log2(v: f32) -> f32 {
    if v <= 0. {
        return f32::NEG_INFINITY;
    }
    let n = v.to_bits();
    let m = f32::from_bits((n & 0x7fffff) | 0x3f800000);
    let z = (m - 1.) / (m + 1.);
    let t = z * z;
    (n >> 23) as f32 - 127.
        + 2. * core::f32::consts::LOG2_E
            * z
            * (1. + t * (1. / 3. + t * (1. / 5. + t * (1. / 7. + t / 9.))))
}
pub(super) fn exp2(v: f32) -> f32 {
    if v < -126. {
        return 0.;
    }
    if v >= 128. {
        return f32::INFINITY;
    }
    let k = floor(v + 0.5);
    let x = (v - k) * core::f32::consts::LN_2;
    f32::from_bits(((k as i32 + 127) as u32) << 23)
        * (1. + x * (1. + x * (0.5 + x * (1. / 6. + x * (1. / 24. + x * (1. / 120. + x / 720.))))))
}
fn sin(x: f32) -> f32 {
    let v = x / core::f32::consts::TAU;
    crate::math::sin((v - floor(v + 0.5)) * core::f32::consts::TAU)
}
#[derive(Clone, Copy, Default)]
pub(super) struct Grad {
    pub x: V,
    pub y: V,
}
pub(super) struct Machine {
    pub r: Vec<V>,
    pub grad: Vec<Grad>,
}
impl Machine {
    pub fn new(values: &[V]) -> Result<Self, &'static str> {
        let mut r = Vec::new();
        let mut grad = Vec::new();
        r.try_reserve_exact(values.len())
            .map_err(|_| "register storage")?;
        grad.try_reserve_exact(values.len())
            .map_err(|_| "gradient storage")?;
        r.extend_from_slice(values);
        grad.resize(values.len(), Grad::default());
        Ok(Self { r, grad })
    }
    pub fn run(&mut self, code: &[Op], textures: &Textures) -> bool {
        self.run_sampled(code, textures, None)
    }

    pub fn run_sampled(
        &mut self,
        code: &[Op],
        textures: &Textures,
        samples: Option<(&crate::SampleTiles, usize, usize)>,
    ) -> bool {
        let r = &mut self.r;
        let g = &mut self.grad;
        let mut stack = [0; 32];
        let mut sp = 0;
        let mut pc = 0;
        // Bounded execution also covers non-terminating shader loops.
        let mut budget = 65536;
        while let Some(&op) = code.get(pc) {
            if budget == 0 {
                return false;
            }
            budget -= 1;
            pc += 1;
            match op {
                Op::Kill => return false,
                Op::Jump(end) => pc = end,
                Op::False(i, end) => {
                    if r[i][0] == 0. {
                        pc = end
                    }
                }
                Op::Call(at) => {
                    if sp == stack.len() {
                        return false;
                    }
                    stack[sp] = pc;
                    sp += 1;
                    pc = at
                }
                Op::Ret => {
                    if sp == 0 {
                        return true;
                    }
                    sp -= 1;
                    pc = stack[sp]
                }
                Op::Mov(d, a) => {
                    r[d] = r[a];
                    g[d] = g[a]
                }
                Op::Shuffle(d, a, mask) => {
                    r[d] = mask.map(|j| r[a][j as usize]);
                    g[d] = Grad {
                        x: mask.map(|j| g[a].x[j as usize]),
                        y: mask.map(|j| g[a].y[j as usize]),
                    };
                }
                Op::Insert(d, a, mask, n) => {
                    let src = r[a];
                    let grad = g[a];
                    for j in 0..n {
                        let k = mask[j] as usize;
                        r[d][k] = src[j];
                        g[d].x[k] = grad.x[j];
                        g[d].y[k] = grad.y[j];
                    }
                }
                Op::Index(d, a, i, count, stride) => {
                    let k = r[i][0] as usize;
                    if k >= count {
                        return false;
                    }
                    for j in 0..stride {
                        r[d + j] = r[a + k * stride + j];
                        g[d + j] = g[a + k * stride + j]
                    }
                }
                Op::Lane(d, a, i, n) => {
                    let k = r[i][0] as usize;
                    if k >= n {
                        return false;
                    }
                    r[d] = [r[a][k]; 4];
                    g[d] = Grad {
                        x: [g[a].x[k]; 4],
                        y: [g[a].y[k]; 4],
                    };
                }
                Op::Mat(d, m, v, n, transpose) => {
                    let val = r[v];
                    let mut o = [0.; 4];
                    for j in 0..n {
                        if transpose {
                            o[j] = dot(r[m + j], val, n)
                        } else {
                            for k in 0..n {
                                o[j] += r[m + k][j] * val[k]
                            }
                        }
                    }
                    r[d] = o;
                }
                Op::Math(op, d, [ia, ib, ic], n) => {
                    use self::Builtin::*;
                    let (a, b, c) = (r[ia], r[ib], r[ic]);
                    let yes = |v: bool| if v { 1. } else { 0. };
                    let scalar = |v: bool| [yes(v); 4];
                    let each =
                        |f: fn(f32, f32, f32) -> f32| core::array::from_fn(|i| f(a[i], b[i], c[i]));
                    // Carry screen gradients through affine coordinate math.
                    if matches!(op, Add | Sub | Mul | Div | Neg) {
                        let deriv = |x: V, y: V| {
                            core::array::from_fn(|i| match op {
                                Add => x[i] + y[i],
                                Sub => x[i] - y[i],
                                Mul => x[i] * b[i] + a[i] * y[i],
                                Div => (x[i] * b[i] - a[i] * y[i]) / (b[i] * b[i]),
                                _ => -x[i],
                            })
                        };
                        g[d] = Grad {
                            x: deriv(g[ia].x, g[ib].x),
                            y: deriv(g[ia].y, g[ib].y),
                        };
                    }
                    r[d] = match op {
                        Add => each(|x, y, _| x + y),
                        Sub => each(|x, y, _| x - y),
                        Mul => each(|x, y, _| x * y),
                        Div => each(|x, y, _| x / y),
                        Neg => a.map(|x| -x),
                        Not => scalar(a[0] == 0.),
                        And => scalar(a[0] != 0. && b[0] != 0.),
                        Or => scalar(a[0] != 0. || b[0] != 0.),
                        Eq => scalar(a[..n] == b[..n]),
                        Ne => scalar(a[..n] != b[..n]),
                        Lt => scalar(a[0] < b[0]),
                        Le => scalar(a[0] <= b[0]),
                        Gt => scalar(a[0] > b[0]),
                        Ge => scalar(a[0] >= b[0]),
                        Less => core::array::from_fn(|i| yes(a[i] < b[i])),
                        Greater => core::array::from_fn(|i| yes(a[i] > b[i])),
                        Any => scalar(a[..n].iter().any(|&v| v != 0.)),
                        All => scalar(a[..n].iter().all(|&v| v != 0.)),
                        Int => a.map(|x| x as i32 as f32),
                        Abs => a.map(f32::abs),
                        Sign => a.map(|x| yes(x > 0.) - yes(x < 0.)),
                        Min => each(|x, y, _| x.min(y)),
                        Max => each(|x, y, _| x.max(y)),
                        Clamp => each(|x, y, z| x.max(y).min(z)),
                        Mix => each(|x, y, z| x + (y - x) * z),
                        Step => each(|x, y, _| if y < x { 0. } else { 1. }),
                        Mod => each(|x, y, _| x - y * floor(x / y)),
                        Floor => a.map(floor),
                        Fract => a.map(|x| x - floor(x)),
                        Sin => a.map(sin),
                        Cos => a.map(|x| sin(x + core::f32::consts::FRAC_PI_2)),
                        Sqrt => a.map(sqrt),
                        Rsqrt => a.map(|x| 1. / sqrt(x)),
                        Log2 => a.map(log2),
                        Exp2 => a.map(exp2),
                        Pow => each(|x, y, _| if y == 0. { 1. } else { exp2(log2(x) * y) }),
                        Length => [sqrt(dot(a, a, n)); 4],
                        Dot => [dot(a, b, n); 4],
                        Cross => [
                            a[1] * b[2] - a[2] * b[1],
                            a[2] * b[0] - a[0] * b[2],
                            a[0] * b[1] - a[1] * b[0],
                            0.,
                        ],
                        Reflect => {
                            let k = 2. * dot(a, b, n);
                            core::array::from_fn(|i| a[i] - k * b[i])
                        }
                        Normalize => {
                            let len = sqrt(dot(a, a, n));
                            if len > 0. {
                                a.map(|x| x / len)
                            } else {
                                [0.; 4]
                            }
                        }
                        Dx => g[ia].x,
                        Dy => g[ia].y,
                        Tex | Shadow { .. } => {
                            if op == Tex
                                && let Some((tiles, x, y)) = samples
                                && let Some(value) = tiles.color(pc - 1, x, y)
                            {
                                r[d] = value;
                                continue;
                            }
                            let Some(tex) = textures.sampler_at(a[0] as usize) else {
                                r[d] = [0., 0., 0., 1.];
                                continue;
                            };
                            let [w, h] = tex.size();
                            let projected = matches!(
                                op,
                                Shadow {
                                    projected: true,
                                    ..
                                }
                            );
                            let q = if projected { b[3] } else { 1. };
                            if let Shadow { scalar, .. } = op
                                && let Some((tiles, x, y)) = samples
                                && let Some(value) = tiles.color(pc - 1, x, y)
                            {
                                r[d] = tex.compare_point(value[0], b[2] / q, scalar);
                                continue;
                            }
                            let uv = [b[0] / q, b[1] / q];
                            let footprint = |v: V| {
                                let dq = if projected { v[3] } else { 0. };
                                let x = w * (v[0] - uv[0] * dq) / q;
                                let y = h * (v[1] - uv[1] * dq) / q;
                                x * x + y * y
                            };
                            let rho = footprint(g[ib].x).max(footprint(g[ib].y));
                            if let Shadow { scalar, .. } = op {
                                tex.shadow(uv, rho, b[2] / q, scalar)
                            } else {
                                tex.lookup(uv, rho)
                            }
                        }
                    }
                }
            }
        }
        true
    }
}
