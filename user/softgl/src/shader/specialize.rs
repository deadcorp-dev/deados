//! Device form of a fragment program for one triangle. Uniforms and
//! varyings that are equal at all three vertices become constants, so
//! branches on them fold. What remains must be at most one texture read
//! combined with interpolated color, optionally with a discard that
//! compares the resulting alpha with a constant. Anything else stays on
//! the CPU.
use super::vm::{Builtin, Op, V, math};
use super::{Code, Executable, Result};
use crate::Vertex;
use alloc::vec::Vec;
use core::cell::RefCell;
use deados_abi::graphics::frame as f;

/// The texel channel, or one, times a value interpolated between the
/// three vertex values. Equal vertex values make a constant factor.
#[derive(Clone, Copy, PartialEq)]
struct Term {
    texel: Option<u8>,
    at: [f32; 3],
}

impl Term {
    fn factor(self) -> Option<f32> {
        let [a, b, c] = self.at;
        (a == b && b == c).then_some(a)
    }

    fn constant(self) -> Option<f32> {
        self.texel.map_or_else(|| self.factor(), |_| None)
    }

    /// Bounds over the triangle. Perspective-correct interpolation is a
    /// convex combination of the vertex values, and texels lie in [0, 1].
    fn range(self) -> [f32; 2] {
        let [a, b, c] = self.at;
        let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
        if self.texel.is_some() {
            [lo.min(0.), hi.max(0.)]
        } else {
            [lo, hi]
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Sym {
    Unknown,
    Term(Term),
    /// A comparison of `x` with the constant `k`. False exactly where
    /// `x` passes device alpha function `keep` against `k`.
    Test {
        keep: u32,
        k: f32,
        x: Term,
    },
}

impl Sym {
    fn term(texel: Option<u8>, at: [f32; 3]) -> Self {
        if at.iter().all(|v| v.is_finite()) {
            Self::Term(Term { texel, at })
        } else {
            Self::Unknown
        }
    }

    fn value(v: f32) -> Self {
        Self::term(None, [v; 3])
    }

    fn constant(self) -> Option<f32> {
        match self {
            Self::Term(t) => t.constant(),
            _ => None,
        }
    }

    fn lerp(self) -> Option<[f32; 3]> {
        match self {
            Self::Term(Term { texel: None, at }) => Some(at),
            _ => None,
        }
    }
}

/// Registers the fragment code never writes keep their uniform or
/// literal value for a whole draw.
pub(super) struct Scratch {
    written: Vec<bool>,
    regs: RefCell<Vec<[Sym; 4]>>,
}

impl Scratch {
    pub(super) fn new(code: &Code) -> Result<Self> {
        let mut written = Vec::new();
        written
            .try_reserve_exact(code.initial.len())
            .map_err(|_| "register storage")?;
        written.resize(code.initial.len(), false);
        for op in &code.ops {
            let (d, n) = match *op {
                Op::Mov(d, _)
                | Op::Shuffle(d, ..)
                | Op::Insert(d, ..)
                | Op::Lane(d, ..)
                | Op::Math(_, d, ..)
                | Op::Mat(d, ..) => (d, 1),
                Op::Index(d, _, _, _, stride) => (d, stride),
                _ => continue,
            };
            if let Some(w) = written.get_mut(d..d + n) {
                w.fill(true);
            }
        }
        Ok(Self {
            written,
            regs: RefCell::new(Vec::new()),
        })
    }
}

/// One triangle's device draw.
pub(crate) struct Shaded {
    pub combine: u32,
    /// Texture unit and the vertex S and T of the only texture read.
    pub texture: Option<(usize, [[f32; 2]; 3])>,
    /// Vertex RGBA in [0, 1].
    pub colors: [[f32; 4]; 3],
    /// Device alpha function and reference that keep a fragment.
    pub keep: Option<(u32, f32)>,
}

pub(crate) enum Special {
    /// Every fragment is discarded.
    Discard,
    Draw(Shaded),
}

/// Lanes 0..n as constants; other lanes read as zero.
fn constants(x: &[Sym; 4], n: usize) -> Option<V> {
    let mut v = [0.; 4];
    for (dst, s) in v.iter_mut().zip(x).take(n) {
        *dst = s.constant()?;
    }
    Some(v)
}

fn arity(op: Builtin) -> usize {
    use Builtin::*;
    match op {
        Neg | Abs | Sign | Floor | Fract | Sin | Cos | Sqrt | Rsqrt | Log2 | Exp2 | Int => 1,
        Clamp | Mix => 3,
        _ => 2,
    }
}

/// One lane of a componentwise builtin.
fn lane(op: Builtin, args: [Sym; 3]) -> Sym {
    use Builtin::*;
    let n = arity(op);
    let mut k = [0.; 3];
    if args[..n]
        .iter()
        .zip(&mut k)
        .all(|(s, k)| s.constant().map(|v| *k = v).is_some())
    {
        return Sym::value(math(op, [k[0]; 4], [k[1]; 4], [k[2]; 4], 1)[0]);
    }
    let [Sym::Term(a), b, c] = args else {
        return Sym::Unknown;
    };
    let b = match b {
        Sym::Term(b) => Some(b),
        _ => None,
    };
    let pick = |x: Term| Sym::Term(x);
    match (op, b) {
        (Neg, _) => Sym::term(a.texel, a.at.map(|v| -v)),
        (Add | Sub, Some(b)) if b.constant() == Some(0.) => pick(a),
        (Add, Some(b)) if a.constant() == Some(0.) => pick(b),
        (Add | Sub, Some(b)) if a.texel.is_none() && b.texel.is_none() => {
            let s = if op == Add { 1. } else { -1. };
            Sym::term(None, core::array::from_fn(|i| a.at[i] + s * b.at[i]))
        }
        (Mul, Some(b)) if a.texel.is_none() || b.texel.is_none() => {
            let texel = a.texel.or(b.texel);
            if let Some(k) = a.factor() {
                Sym::term(texel, b.at.map(|v| v * k))
            } else if let Some(k) = b.factor() {
                Sym::term(texel, a.at.map(|v| v * k))
            } else {
                Sym::Unknown
            }
        }
        (Div, Some(b)) => match b.constant() {
            Some(k) if k != 0. => Sym::term(a.texel, a.at.map(|v| v / k)),
            _ => Sym::Unknown,
        },
        // Bounds decide min, max and clamp on the whole triangle.
        (Min | Max, Some(b)) => {
            let ([alo, ahi], [blo, bhi]) = (a.range(), b.range());
            let (low, high) = if ahi <= blo {
                (a, b)
            } else if bhi <= alo {
                (b, a)
            } else {
                return Sym::Unknown;
            };
            pick(if op == Min { low } else { high })
        }
        (Clamp, Some(lo)) => {
            let (Some(lo), Some(hi)) = (lo.constant(), c.constant()) else {
                return Sym::Unknown;
            };
            let [min, max] = a.range();
            if lo > hi {
                Sym::Unknown
            } else if lo <= min && max <= hi {
                pick(a)
            } else if max <= lo {
                Sym::value(lo)
            } else if min >= hi {
                Sym::value(hi)
            } else {
                Sym::Unknown
            }
        }
        _ => Sym::Unknown,
    }
}

/// A scalar comparison or logic builtin of lane zero.
fn scalar(op: Builtin, a: Sym, b: Sym) -> Sym {
    use Builtin::*;
    let n = if op == Not { 1 } else { 2 };
    if let (Some(x), Some(y)) = (a.constant(), b.constant().or((n == 1).then_some(0.))) {
        return Sym::value(math(op, [x; 4], [y; 4], [0.; 4], 1)[0]);
    }
    let truth = |s: Sym| s.constant().map(|v| v != 0.);
    match op {
        Not => match a {
            Sym::Test { keep, k, x } => Sym::Test {
                keep: 7 - keep,
                k,
                x,
            },
            _ => Sym::Unknown,
        },
        And | Or => {
            let decisive = op == Or;
            let (known, other) = match (truth(a), truth(b)) {
                (Some(v), _) => (v, b),
                (_, Some(v)) => (v, a),
                _ => return Sym::Unknown,
            };
            if known == decisive {
                Sym::value(if decisive { 1. } else { 0. })
            } else if matches!(other, Sym::Test { .. }) {
                other
            } else {
                Sym::Unknown
            }
        }
        Lt | Le | Gt | Ge => {
            // Orient as x OP k with the constant on the right.
            let (x, k, op) = match (a, b.constant()) {
                (Sym::Term(x), Some(k)) => (x, k, op),
                _ => match (b, a.constant()) {
                    (Sym::Term(x), Some(k)) => {
                        let flipped = match op {
                            Lt => Gt,
                            Le => Ge,
                            Gt => Lt,
                            _ => Le,
                        };
                        (x, k, flipped)
                    }
                    _ => return Sym::Unknown,
                },
            };
            let [lo, hi] = x.range();
            let (always, never) = match op {
                Lt => (hi < k, lo >= k),
                Le => (hi <= k, lo > k),
                Gt => (lo > k, hi <= k),
                _ => (lo >= k, hi < k),
            };
            if always || never {
                return Sym::value(if always { 1. } else { 0. });
            }
            // The fragment survives where the comparison is false.
            let keep = match op {
                Lt => 6,
                Le => 4,
                Gt => 3,
                _ => 1,
            };
            Sym::Test { keep, k, x }
        }
        _ => Sym::Unknown,
    }
}

fn evaluate(op: Builtin, a: [Sym; 4], b: [Sym; 4], c: [Sym; 4], n: usize) -> [Sym; 4] {
    use Builtin::*;
    match op {
        Not | And | Or | Lt | Le | Gt | Ge => [scalar(op, a[0], b[0]); 4],
        Eq | Ne | Any | All | Length | Dot | Normalize | Reflect | Cross => {
            let width = if op == Cross { 3 } else { n.min(4) };
            let second = matches!(op, Eq | Ne | Dot | Reflect | Cross);
            if op == Dot {
                // A constant weighting of interpolated values.
                for (x, y) in [(&a, &b), (&b, &a)] {
                    if x[..width].iter().all(|s| s.lerp().is_some())
                        && let Some(y) = constants(y, width)
                    {
                        let at = core::array::from_fn(|v| {
                            x[..width]
                                .iter()
                                .zip(y)
                                .map(|(s, y)| s.lerp().map_or(0., |x| x[v]) * y)
                                .sum()
                        });
                        return [Sym::term(None, at); 4];
                    }
                }
            }
            let (Some(x), Some(y)) = (
                constants(&a, width),
                if second {
                    constants(&b, width)
                } else {
                    Some([0.; 4])
                },
            ) else {
                return [Sym::Unknown; 4];
            };
            let v = math(op, x, y, [0.; 4], n);
            let lanes = match op {
                Normalize | Reflect => width,
                _ => 4,
            };
            core::array::from_fn(|i| {
                if i < lanes {
                    Sym::value(v[i])
                } else {
                    Sym::Unknown
                }
            })
        }
        Tex | Shadow { .. } | Dx | Dy => [Sym::Unknown; 4],
        _ => core::array::from_fn(|i| lane(op, [a[i], b[i], c[i]])),
    }
}

impl Executable {
    /// The device draw for this program on one triangle, or None when
    /// the device cannot reproduce the CPU result.
    pub(crate) fn specialize(&self, tri: &[Vertex; 3], front: bool) -> Option<Special> {
        if self.writes_depth() || !self.outputs.single() {
            return None;
        }
        let stage = &self.stages[1];
        let ops = stage.code.ops.as_slice();
        let mut regs = self.special.regs.try_borrow_mut().ok()?;
        let r = &mut *regs;
        r.clear();
        {
            let state = stage.state.try_borrow().ok()?;
            r.try_reserve(state.r.len()).ok()?;
            r.extend(
                state
                    .r
                    .iter()
                    .zip(&self.special.written)
                    .map(|(v, &written)| {
                        if written {
                            [Sym::Unknown; 4]
                        } else {
                            v.map(Sym::value)
                        }
                    }),
            );
        }
        if r.len() < 3 {
            return None;
        }
        r[1] = [Sym::Unknown; 4];
        r[2] = [Sym::value(if front { 1. } else { 0. }); 4];
        for (j, &(_, reg)) in self.vary.iter().enumerate() {
            r[reg] = core::array::from_fn(|i| Sym::term(None, tri.map(|v| v.vary[j][i])));
        }
        let mut stack = [0; 32];
        let mut sp = 0;
        let mut pc = 0;
        let mut budget = 65536u32;
        let mut texture = None;
        let mut keep: Option<(u32, f32, Term)> = None;
        while let Some(&op) = ops.get(pc) {
            budget = budget.checked_sub(1)?;
            pc += 1;
            match op {
                Op::Kill => return Some(Special::Discard),
                Op::Jump(end) => pc = end,
                Op::False(i, end) => match r[i][0] {
                    Sym::Test { keep: f, k, x }
                        if keep.is_none()
                            && end == pc + 1
                            && matches!(ops.get(pc), Some(Op::Kill)) =>
                    {
                        // `if (x OP k) discard;` is an alpha test.
                        keep = Some((f, k, x));
                        pc = end;
                    }
                    s => {
                        if s.constant()? == 0. {
                            pc = end
                        }
                    }
                },
                Op::Call(at) => {
                    *stack.get_mut(sp)? = pc;
                    sp += 1;
                    pc = at
                }
                Op::Ret => {
                    if sp == 0 {
                        break;
                    }
                    sp -= 1;
                    pc = stack[sp]
                }
                Op::Mov(d, a) => r[d] = r[a],
                Op::Shuffle(d, a, mask) => {
                    let src = r[a];
                    r[d] = mask.map(|k| src[k as usize]);
                }
                Op::Insert(d, a, mask, n) => {
                    let src = r[a];
                    for j in 0..n {
                        r[d][mask[j] as usize] = src[j];
                    }
                }
                Op::Index(d, a, i, count, stride) => {
                    let k = r[i][0].constant()? as usize;
                    if k >= count {
                        return Some(Special::Discard);
                    }
                    for j in 0..stride {
                        r[d + j] = r[a + k * stride + j];
                    }
                }
                Op::Lane(d, a, i, n) => {
                    let k = r[i][0].constant()? as usize;
                    if k >= n {
                        return Some(Special::Discard);
                    }
                    r[d] = [r[a][k]; 4];
                }
                Op::Mat(d, ..) => r[d] = [Sym::Unknown; 4],
                Op::Math(Builtin::Tex, d, [a, b, _], _) => {
                    r[d] = [Sym::Unknown; 4];
                    let (Some(unit), Some(s), Some(t)) =
                        (r[a][0].constant(), r[b][0].lerp(), r[b][1].lerp())
                    else {
                        continue;
                    };
                    let read = (unit as usize, [0, 1, 2].map(|v| [s[v], t[v]]));
                    // Only one texture read can reach the device.
                    if *texture.get_or_insert(read) == read {
                        r[d] = core::array::from_fn(|i| Sym::term(Some(i as u8), [1.; 3]));
                    }
                }
                Op::Math(op, d, [a, b, c], n) => r[d] = evaluate(op, r[a], r[b], r[c], n),
            }
        }
        let mut terms = [Term {
            texel: None,
            at: [0.; 3],
        }; 4];
        for (t, s) in terms.iter_mut().zip(r[0]) {
            let Sym::Term(s) = s else {
                return None;
            };
            *t = s;
        }
        let combine = match terms.map(|t| t.texel) {
            [None, None, None, None] => f::COMBINE_COLOR,
            [Some(0), Some(1), Some(2), Some(3)] => f::COMBINE_MODULATE,
            [None, None, None, Some(3)] => f::COMBINE_MODULATE_ALPHA,
            [Some(0), Some(1), Some(2), None] if terms[..3].iter().all(|t| t.at == [1.; 3]) => {
                f::COMBINE_REPLACE_RGB
            }
            _ => return None,
        };
        let colors = [0, 1, 2].map(|v| terms.map(|t| t.at[v]));
        if !colors.iter().flatten().all(|v| (0.0..=1.0).contains(v)) {
            return None;
        }
        let keep = match keep {
            Some((func, k, x)) => {
                if x != terms[3] || !(0.0..=1.0).contains(&k) {
                    return None;
                }
                Some((func, k))
            }
            None => None,
        };
        let texture = if combine == f::COMBINE_COLOR {
            None
        } else {
            Some(texture?)
        };
        Some(Special::Draw(Shaded {
            combine,
            texture,
            colors,
            keep,
        }))
    }
}
