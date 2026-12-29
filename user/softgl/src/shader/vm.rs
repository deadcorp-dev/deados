//! Local, bounded vector bytecode. A register holds one scalar (splat),
//! vector or column. Sampler operands refer to texture units, never pointers.
use super::ShaderInputs;
use crate::texture::TextureUnit;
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
    Any,
    All,
    Less,
    Greater,
    Tex,
    TexRect,
    SizeRect,
    FetchRect,
    Tex1D,
    Fetch1D,
    Size1D,
    Fetch { ms: bool },
    Size { ms: bool },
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
    SizeBuffer(usize, usize),
    // Destination, sampler, integer index and result component type.
    FetchBuffer(usize, usize, usize, u32),
    Math(Builtin, usize, [usize; 3], usize),
    Integer(super::Word, super::Sign, usize, [usize; 3], usize),
    Mat(usize, usize, usize, [usize; 2], bool),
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
#[inline]
pub(crate) fn log2(v: f32) -> f32 {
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
pub(crate) fn exp2(v: f32) -> f32 {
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
/// Builtins that read neither textures nor screen gradients. The VM
/// and the device specializer share these exact results.
#[inline(always)]
pub(super) fn math(op: Builtin, a: V, b: V, c: V, n: usize) -> V {
    use self::Builtin::*;
    use crate::simd::F4;
    let yes = |v: bool| if v { 1. } else { 0. };
    let scalar = |v: bool| [yes(v); 4];
    match op {
        Add => (F4::from(a) + F4::from(b)).array(),
        Sub => (F4::from(a) - F4::from(b)).array(),
        Mul => (F4::from(a) * F4::from(b)).array(),
        Div => (F4::from(a) / F4::from(b)).array(),
        Neg => F4::from(a).neg().array(),
        Not => scalar(a[0] == 0.),
        And => scalar(a[0] != 0. && b[0] != 0.),
        Or => scalar(a[0] != 0. || b[0] != 0.),
        Eq => scalar(a[..n] == b[..n]),
        Ne => scalar(a[..n] != b[..n]),
        Lt => scalar(a[0] < b[0]),
        Le => scalar(a[0] <= b[0]),
        Gt => scalar(a[0] > b[0]),
        Ge => scalar(a[0] >= b[0]),
        Less => F4::from(a).cmp_lt(F4::from(b)).array(),
        Greater => F4::from(a).cmp_gt(F4::from(b)).array(),
        Any => scalar(a[..n].iter().any(|&v| v != 0.)),
        All => scalar(a[..n].iter().all(|&v| v != 0.)),
        Abs => F4::from(a).abs().array(),
        Sign => a.map(|x| yes(x > 0.) - yes(x < 0.)),
        Min => F4::from(a).min(F4::from(b)).array(),
        Max => F4::from(a).max(F4::from(b)).array(),
        Clamp => F4::from(a).clamp(F4::from(b), F4::from(c)).array(),
        Mix => F4::from(a).mix(F4::from(b), F4::from(c)).array(),
        Step => F4::step(F4::from(a), F4::from(b)).array(),
        Mod => core::array::from_fn(|i| a[i] - b[i] * floor(a[i] / b[i])),
        Floor => a.map(floor),
        Fract => a.map(|x| x - floor(x)),
        Sin => {
            if n == 1 && a[1] == a[0] && a[2] == a[0] && a[3] == a[0] {
                [sin(a[0]); 4]
            } else {
                a.map(sin)
            }
        }
        Cos => {
            if n == 1 && a[1] == a[0] && a[2] == a[0] && a[3] == a[0] {
                [sin(a[0] + core::f32::consts::FRAC_PI_2); 4]
            } else {
                a.map(|x| sin(x + core::f32::consts::FRAC_PI_2))
            }
        }
        Sqrt => F4::from(a).sqrt().array(),
        Rsqrt => (F4::splat(1.) / F4::from(a).sqrt()).array(),
        Log2 => {
            if n == 1 && a[1] == a[0] && a[2] == a[0] && a[3] == a[0] {
                [log2(a[0]); 4]
            } else {
                a.map(log2)
            }
        }
        Exp2 => {
            if n == 1 && a[1] == a[0] && a[2] == a[0] && a[3] == a[0] {
                [exp2(a[0]); 4]
            } else {
                a.map(exp2)
            }
        }
        Pow => {
            if n == 1
                && a[1] == a[0]
                && a[2] == a[0]
                && a[3] == a[0]
                && b[1] == b[0]
                && b[2] == b[0]
                && b[3] == b[0]
            {
                [if b[0] == 0. {
                    1.
                } else {
                    exp2(log2(a[0]) * b[0])
                }; 4]
            } else {
                core::array::from_fn(|i| {
                    if b[i] == 0. {
                        1.
                    } else {
                        exp2(log2(a[i]) * b[i])
                    }
                })
            }
        }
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
            (F4::from(a) - F4::splat(k) * F4::from(b)).array()
        }
        Normalize => {
            let len = sqrt(dot(a, a, n));
            if len > 0. {
                (F4::from(a) / F4::splat(len)).array()
            } else {
                [0.; 4]
            }
        }
        Dx
        | Dy
        | Tex
        | Tex1D
        | TexRect
        | SizeRect
        | FetchRect
        | Size1D
        | Fetch1D
        | Shadow { .. }
        | Size { .. }
        | Fetch { .. } => {
            unreachable!("the caller reads textures and gradients")
        }
    }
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
    pub fn run(&mut self, code: &[Op], textures: ShaderInputs<'_>) -> bool {
        self.run_impl::<false>(code, textures, None)
    }

    pub fn run_sampled(
        &mut self,
        code: &[Op],
        textures: ShaderInputs<'_>,
        samples: Option<(&crate::SampleTiles, usize, usize)>,
        gradients: bool,
    ) -> bool {
        if gradients {
            self.run_impl::<true>(code, textures, samples)
        } else {
            self.run_impl::<false>(code, textures, samples)
        }
    }

    fn run_impl<const GRADIENTS: bool>(
        &mut self,
        code: &[Op],
        textures: ShaderInputs<'_>,
        samples: Option<(&crate::SampleTiles, usize, usize)>,
    ) -> bool {
        use crate::simd::F4;
        let (textures, buffers) = textures;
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
                    if GRADIENTS {
                        g[d] = g[a];
                    }
                }
                Op::Shuffle(d, a, mask) => {
                    let src = r[a];
                    r[d] = [
                        src[mask[0] as usize],
                        src[mask[1] as usize],
                        src[mask[2] as usize],
                        src[mask[3] as usize],
                    ];
                    if GRADIENTS {
                        let gx = g[a].x;
                        let gy = g[a].y;
                        g[d] = Grad {
                            x: [
                                gx[mask[0] as usize],
                                gx[mask[1] as usize],
                                gx[mask[2] as usize],
                                gx[mask[3] as usize],
                            ],
                            y: [
                                gy[mask[0] as usize],
                                gy[mask[1] as usize],
                                gy[mask[2] as usize],
                                gy[mask[3] as usize],
                            ],
                        };
                    }
                }
                Op::Insert(d, a, mask, n) => {
                    let src = r[a];
                    if GRADIENTS {
                        let grad = g[a];
                        for j in 0..n {
                            let k = mask[j] as usize;
                            r[d][k] = src[j];
                            g[d].x[k] = grad.x[j];
                            g[d].y[k] = grad.y[j];
                        }
                    } else {
                        for j in 0..n {
                            r[d][mask[j] as usize] = src[j];
                        }
                    }
                }
                Op::Index(d, a, i, count, stride) => {
                    let k = r[i][0] as usize;
                    if k >= count {
                        return false;
                    }
                    for j in 0..stride {
                        r[d + j] = r[a + k * stride + j];
                        if GRADIENTS {
                            g[d + j] = g[a + k * stride + j];
                        }
                    }
                }
                Op::Lane(d, a, i, n) => {
                    let k = r[i][0] as usize;
                    if k >= n {
                        return false;
                    }
                    r[d] = [r[a][k]; 4];
                    if GRADIENTS {
                        g[d] = Grad {
                            x: [g[a].x[k]; 4],
                            y: [g[a].y[k]; 4],
                        };
                    }
                }
                Op::Mat(d, m, v, [outputs, n], transpose) => {
                    let val = r[v];
                    let mut o = [0.; 4];
                    for j in 0..outputs {
                        if transpose {
                            o[j] = dot(r[m + j], val, n)
                        } else {
                            for k in 0..n {
                                o[j] += r[m + k][j] * val[k]
                            }
                        }
                    }
                    if GRADIENTS {
                        // Each result is a sum of products. Either the
                        // matrix or the vector may vary across the triangle.
                        let mut grad = Grad::default();
                        for j in 0..outputs {
                            for k in 0..n {
                                let (col, row) = if transpose { (m + j, k) } else { (m + k, j) };
                                grad.x[j] += g[col].x[row] * val[k] + r[col][row] * g[v].x[k];
                                grad.y[j] += g[col].y[row] * val[k] + r[col][row] * g[v].y[k];
                            }
                        }
                        g[d] = grad;
                    }
                    r[d] = o;
                }
                Op::SizeBuffer(d, a) => {
                    let width = textures.buffer_size(buffers, r[a][0] as usize);
                    r[d] = [f32::from_bits(width as u32); 4];
                }
                Op::FetchBuffer(d, a, b, component) => {
                    let unit = r[a][0] as usize;
                    let index = r[b][0].to_bits() as i32;
                    let one = if component == super::FLOAT {
                        1.
                    } else {
                        f32::from_bits(1)
                    };
                    r[d] = textures
                        .buffer_fetch(buffers, unit, index, component)
                        .unwrap_or([0., 0., 0., one]);
                }
                Op::Integer(op, sign, d, [a, b, c], n) => {
                    r[d] = op.eval(sign, r[a], r[b], r[c], n);
                }
                Op::Math(op, d, [ia, ib, ic], n) => {
                    use self::Builtin::*;
                    let (a, b, c) = (r[ia], r[ib], r[ic]);
                    // Carry screen gradients through affine coordinate math.
                    if GRADIENTS && matches!(op, Add | Sub | Mul | Div | Neg) {
                        let fa = F4::from(a);
                        let fb = F4::from(b);
                        let (gxa, gxb) = (F4::from(g[ia].x), F4::from(g[ib].x));
                        let (gya, gyb) = (F4::from(g[ia].y), F4::from(g[ib].y));
                        g[d] = match op {
                            Add => Grad {
                                x: (gxa + gxb).array(),
                                y: (gya + gyb).array(),
                            },
                            Sub => Grad {
                                x: (gxa - gxb).array(),
                                y: (gya - gyb).array(),
                            },
                            Mul => Grad {
                                x: (gxa * fb + fa * gxb).array(),
                                y: (gya * fb + fa * gyb).array(),
                            },
                            Div => {
                                let bb = fb * fb;
                                Grad {
                                    x: ((gxa * fb - fa * gxb) / bb).array(),
                                    y: ((gya * fb - fa * gyb) / bb).array(),
                                }
                            }
                            _ => Grad {
                                x: gxa.neg().array(),
                                y: gya.neg().array(),
                            },
                        };
                    }
                    r[d] = match op {
                        Dx => g[ia].x,
                        Dy => g[ia].y,
                        SizeRect | FetchRect => {
                            let binding = TextureUnit::rectangle(a[0] as usize);
                            if op == SizeRect {
                                let [w, h] = textures.explicit_size(binding, 0);
                                [w as f32, h as f32, 0., 0.]
                            } else {
                                textures
                                    .fetch_level(binding, [b[0] as i32, b[1] as i32], 0)
                                    .unwrap_or([0., 0., 0., 1.])
                            }
                        }
                        Size1D | Fetch1D => {
                            let binding = TextureUnit::ordinary(a[0] as usize, true);
                            if op == Size1D {
                                [textures.explicit_size(binding, b[0] as i32)[0] as f32; 4]
                            } else {
                                textures
                                    .fetch_level(binding, [b[0] as i32, 0], c[0] as i32)
                                    .unwrap_or([0., 0., 0., 1.])
                            }
                        }
                        Size { ms } => {
                            let unit = a[0] as usize;
                            let [w, h] = if ms {
                                textures.multisample_size(unit)
                            } else {
                                textures.explicit_size(unit, b[0] as i32)
                            };
                            [w as f32, h as f32, 0., 0.]
                        }
                        Fetch { ms } => {
                            let unit = a[0] as usize;
                            let xy = [b[0] as i32, b[1] as i32];
                            // The third argument selects a sample or a level.
                            // Neither fetch applies filtering or wrapping.
                            let index = c[0] as i32;
                            if ms {
                                textures.fetch_multisample(unit, xy, index)
                            } else {
                                textures.fetch_level(unit, xy, index)
                            }
                            .unwrap_or([0., 0., 0., 1.])
                        }
                        Tex | Tex1D | TexRect | Shadow { .. } => {
                            let line = op == Tex1D;
                            if matches!(op, Tex | Tex1D | TexRect)
                                && let Some((tiles, x, y)) = samples
                                && let Some(value) = tiles.color(pc - 1, x, y)
                            {
                                r[d] = value;
                                continue;
                            }
                            let binding = if op == TexRect {
                                TextureUnit::rectangle(a[0] as usize)
                            } else {
                                TextureUnit::ordinary(a[0] as usize, line)
                            };
                            let Some(tex) = textures.sampler_at(binding) else {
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
                            let uv = if op == TexRect {
                                [b[0] / w, b[1] / h]
                            } else {
                                [b[0] / q, if line { 0.5 } else { b[1] / q }]
                            };
                            // Rectangle gradients already count texels.
                            let [w, h] = if op == TexRect { [1.; 2] } else { [w, h] };
                            let rho = if tex.needs_footprint() {
                                let footprint = |v: V| {
                                    let dq = if projected { v[3] } else { 0. };
                                    let x = w * (v[0] - uv[0] * dq) / q;
                                    let y = if line {
                                        0.
                                    } else {
                                        h * (v[1] - uv[1] * dq) / q
                                    };
                                    x * x + y * y
                                };
                                footprint(g[ib].x).max(footprint(g[ib].y))
                            } else {
                                0.
                            };
                            if let Shadow { scalar, .. } = op {
                                tex.shadow(uv, rho, b[2] / q, scalar)
                            } else {
                                tex.lookup(uv, rho)
                            }
                        }
                        _ => math(op, a, b, c, n),
                    }
                }
            }
        }
        true
    }
}
