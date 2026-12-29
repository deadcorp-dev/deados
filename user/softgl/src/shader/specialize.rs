//! Device form of a fragment program for one triangle. Uniforms and
//! varyings that are equal at all three vertices become constants, so
//! branches on them fold. A draw can combine the interpolated color
//! with a second interpolated vector or a sampled texel, or combine
//! two independently sampled texels with an add or multiply. A product
//! can also include interpolated color, before or after the second read.
//! An optional discard compares the resulting alpha with a constant.
use super::vm::{Builtin, Op, V, math};
use super::{Code, Executable, Outputs, Result};
use crate::Vertex;
use alloc::vec::Vec;
use core::cell::RefCell;
use deados_abi::graphics::frame as f;

/// The texel channel, or one, times a value interpolated between the
/// three vertex values. Equal vertex values make a constant factor.
#[derive(Clone, Copy, PartialEq)]
struct Term {
    // Four consecutive channels per distinct texture lookup.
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
    // NaN and infinity bit patterns can be ordinary integer data. Only
    // integer instructions may consume them as constants.
    Bits(u32),
    Term(Term),
    /// The two factors can vary independently. Their product is
    /// generally nonlinear, so it cannot be used as an affine term.
    Product([f32; 3], [f32; 3]),
    /// Combine mode, sampled channels in evaluation order and tint.
    Pair(u32, [u8; 2], [f32; 3]),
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

    fn register(v: f32) -> Self {
        if v.is_finite() {
            Self::value(v)
        } else {
            Self::Bits(v.to_bits())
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
                | Op::SizeBuffer(d, ..)
                | Op::FetchBuffer(d, ..)
                | Op::Integer(_, _, d, ..)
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
    /// Texture units and vertex coordinates in sampling order.
    pub texture: Option<(crate::texture::TextureUnit, [[f32; 2]; 3])>,
    pub second: Option<(crate::texture::TextureUnit, [[f32; 2]; 3])>,
    /// Vertex RGBA in [0, 1].
    pub colors: [[f32; 4]; 3],
    /// Second RGBA plane for an untextured product.
    pub factor: Option<[[f32; 4]; 3]>,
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
        Neg | Abs | Sign | Floor | Fract | Sin | Cos | Sqrt | Rsqrt | Log2 | Exp2 => 1,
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
    if op == Mul {
        for (pair, factor) in [(args[0], args[1]), (args[1], args[0])] {
            if let Sym::Pair(f::COMBINE_TEXTURE_MUL, reads, _) = pair
                && let Some(at) = factor.lerp()
            {
                return Sym::Pair(f::COMBINE_TEXTURE_MUL_COLOR, reads, at);
            }
        }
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
        (Add | Mul, Some(b)) if a.texel.is_some() && b.texel.is_some() => {
            let reads = [a.texel.unwrap(), b.texel.unwrap()];
            match (op, a.at == [1.; 3], b.at == [1.; 3]) {
                (Add, true, true) => Sym::Pair(f::COMBINE_TEXTURE_ADD, reads, a.at),
                (Mul, true, true) => Sym::Pair(f::COMBINE_TEXTURE_MUL, reads, a.at),
                (Mul, false, true) => Sym::Pair(f::COMBINE_MODULATE_TEXTURE, reads, a.at),
                (Mul, true, false) => {
                    Sym::Pair(f::COMBINE_MODULATE_TEXTURE, [reads[1], reads[0]], b.at)
                }
                _ => Sym::Unknown,
            }
        }
        (Mul, Some(b)) if a.texel.is_none() || b.texel.is_none() => {
            let texel = a.texel.or(b.texel);
            if let Some(k) = a.factor() {
                Sym::term(texel, b.at.map(|v| v * k))
            } else if let Some(k) = b.factor() {
                Sym::term(texel, a.at.map(|v| v * k))
            } else if texel.is_none() {
                Sym::Product(a.at, b.at)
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
        Tex
        | Tex1D
        | TexRect
        | SizeRect
        | FetchRect
        | Fetch1D
        | Size1D
        | Shadow { .. }
        | Fetch { .. }
        | Size { .. }
        | Dx
        | Dy => [Sym::Unknown; 4],
        _ => core::array::from_fn(|i| lane(op, [a[i], b[i], c[i]])),
    }
}

impl Executable {
    /// Lower one linked color output. The same control flow and discard
    /// conditions must be representable for every pass of a framebuffer draw.
    pub(crate) fn specialize(
        &self,
        inputs: super::ShaderInputs<'_>,
        tri: &[Vertex; 3],
        front: bool,
        slot: usize,
    ) -> Option<Special> {
        if self.writes_depth() {
            return None;
        }
        let output = match &self.outputs {
            Outputs::Broadcast => 0,
            Outputs::Indexed(slots) => slots[slot]?,
        };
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
                            v.map(Sym::register)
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
            r[reg] = if self.flat_varying(j) {
                // All emitted vertices carry the original provoking value.
                // Integer words may include nonfinite float bit patterns.
                tri[0].vary[j].map(Sym::register)
            } else {
                core::array::from_fn(|i| Sym::term(None, tri.map(|v| v.vary[j][i])))
            };
        }
        let mut stack = [0; 32];
        let mut sp = 0;
        let mut pc = 0;
        let mut budget = 65536u32;
        let mut reads = [None; 2];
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
                Op::Integer(op, sign, d, src, n) => {
                    // Evaluate only draw-invariant words or inputs identical
                    // across this triangle. Never interpolate integer bits.
                    let mut args = [[0.; 4]; 3];
                    for (dst, reg) in args.iter_mut().zip(src).take(op.arity()) {
                        for (v, s) in dst.iter_mut().zip(r[reg]).take(n) {
                            *v = match s {
                                Sym::Bits(bits) => f32::from_bits(bits),
                                _ => s.constant()?,
                            };
                        }
                    }
                    let out = op.eval(sign, args[0], args[1], args[2], n);
                    r[d] = if n == 1 {
                        [Sym::register(out[0]); 4]
                    } else {
                        out.map(Sym::register)
                    };
                }
                Op::Mat(d, ..) => r[d] = [Sym::Unknown; 4],
                // Buffer views are live. Fold only reads with a single
                // address across this triangle. Capture the value in the
                // submitted colors before the next buffer update.
                Op::SizeBuffer(d, a) => {
                    let unit = r[a][0].constant()? as usize;
                    let width = inputs.0.buffer_size(inputs.1, unit);
                    r[d] = [Sym::register(f32::from_bits(width as u32)); 4];
                }
                Op::FetchBuffer(d, a, b, component) => {
                    let unit = r[a][0].constant()? as usize;
                    let index = r[b][0].constant()?.to_bits() as i32;
                    let texel = inputs.0.buffer_fetch(inputs.1, unit, index, component)?;
                    r[d] = if component == super::FLOAT {
                        texel.map(Sym::value)
                    } else {
                        texel.map(Sym::register)
                    };
                }
                Op::Math(
                    op @ (Builtin::Tex | Builtin::Tex1D | Builtin::TexRect),
                    d,
                    [a, b, _],
                    _,
                ) => {
                    let line = op == Builtin::Tex1D;
                    let t = if line { Some([0.5; 3]) } else { r[b][1].lerp() };
                    let coords = (r[a][0].constant(), r[b][0].lerp(), t);
                    r[d] = [Sym::Unknown; 4];
                    let (Some(unit), Some(s), Some(t)) = coords else {
                        continue;
                    };
                    let (target, [w, h]) = if op == Builtin::TexRect {
                        let target = crate::texture::TextureUnit::rectangle(unit as usize);
                        (target, inputs.0.sampler_at(target)?.size())
                    } else {
                        (
                            crate::texture::TextureUnit::ordinary(unit as usize, line),
                            [1.; 2],
                        )
                    };
                    let read = (target, [0, 1, 2].map(|v| [s[v] / w, t[v] / h]));
                    if let Some(slot) = reads.iter().position(|v| v.is_none() || *v == Some(read)) {
                        reads[slot] = Some(read);
                        r[d] = core::array::from_fn(|i| {
                            Sym::term(Some((4 * slot + i) as u8), [1.; 3])
                        });
                    }
                }
                Op::Math(op, d, [a, b, c], n) => r[d] = evaluate(op, r[a], r[b], r[c], n),
            }
        }
        if let Sym::Pair(mut combine, mut channels, _) = r[output][0] {
            if keep.is_some() {
                return None;
            }
            // An identity tint can leave individual lanes as a plain
            // product. The other lanes determine which read comes first.
            for (i, sym) in r[output].into_iter().enumerate() {
                if let Sym::Pair(mode, [a, b], _) = sym
                    && f::tinted_pair(mode)
                {
                    combine = mode;
                    channels = [a.checked_sub(i as u8)?, b.checked_sub(i as u8)?];
                    break;
                }
            }
            let [a, b] = channels;
            if a % 4 != 0 || b % 4 != 0 {
                return None;
            }
            let mut colors = [[1.; 4]; 3];
            for (i, sym) in r[output].into_iter().enumerate() {
                let Sym::Pair(mode, pair, at) = sym else {
                    return None;
                };
                let expected = [a + i as u8, b + i as u8];
                if mode == f::COMBINE_TEXTURE_MUL && f::tinted_pair(combine) {
                    if pair != expected && pair != [expected[1], expected[0]] {
                        return None;
                    }
                } else if mode != combine || pair != expected {
                    return None;
                }
                for v in 0..3 {
                    if !(0.0..=1.0).contains(&at[v]) {
                        return None;
                    }
                    colors[v][i] = at[v];
                }
            }
            return Some(Special::Draw(Shaded {
                combine,
                texture: Some(reads[usize::from(a / 4)]?),
                second: Some(reads[usize::from(b / 4)]?),
                colors,
                factor: None,
                keep: None,
            }));
        }
        let mut terms = [Term {
            texel: None,
            at: [0.; 3],
        }; 4];
        let mut factor = None;
        for (i, (t, s)) in terms.iter_mut().zip(r[output]).enumerate() {
            match s {
                Sym::Term(value) => *t = value,
                Sym::Product(a, b) if i != 3 || keep.is_none() => {
                    t.at = a;
                    let values = factor.get_or_insert([[1.; 4]; 3]);
                    for v in 0..3 {
                        if !(0.0..=1.0).contains(&b[v]) {
                            return None;
                        }
                        values[v][i] = b[v];
                    }
                }
                _ => return None,
            }
        }
        let combine = match terms.map(|t| t.texel) {
            [None, None, None, None] if factor.is_some() => f::COMBINE_PRODUCT,
            [None, None, None, None] => f::COMBINE_COLOR,
            _ if factor.is_some() => return None,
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
        let texture = if !f::samples_texture(combine) {
            None
        } else {
            Some(reads[0]?)
        };
        Some(Special::Draw(Shaded {
            combine,
            texture,
            second: None,
            colors,
            factor,
            keep,
        }))
    }
}
