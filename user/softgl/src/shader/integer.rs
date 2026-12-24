//! Integer lanes in the graphics VM. Storage uses the register bits directly
//! so moves, swizzles and feedback preserve every word. Only explicit
//! conversions and numeric interfaces pass through floating-point math.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sign {
    Signed,
    Unsigned,
}

pub(super) fn sign(t: u32) -> Option<Sign> {
    match t {
        INT | IVEC2 | IVEC3 | IVEC4 => Some(Sign::Signed),
        UINT | UVEC2 | UVEC3 | UVEC4 => Some(Sign::Unsigned),
        _ => None,
    }
}
impl Sign {
    pub(super) fn vector(self, n: usize) -> u32 {
        match self {
            Self::Signed => [INT, IVEC2, IVEC3, IVEC4][n - 1],
            Self::Unsigned => [UINT, UVEC2, UVEC3, UVEC4][n - 1],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Word {
    ToFloat,
    FromFloat,
    Neg,
    Invert,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    Xor,
    Left,
    Right,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Abs,
    Sign,
    Min,
    Max,
    Clamp,
    Less,
    Greater,
}

impl Word {
    pub(super) fn arity(self) -> usize {
        match self {
            Self::FromFloat | Self::ToFloat | Self::Neg | Self::Invert | Self::Abs | Self::Sign => {
                1
            }
            Self::Clamp => 3,
            _ => 2,
        }
    }

    pub(super) fn eval(self, kind: Sign, a: V, b: V, c: V, n: usize) -> V {
        use Word::*;
        let signed = kind == super::Sign::Signed;
        let boolean = |yes: bool| if yes { 1. } else { 0. };
        if matches!(self, Eq | Ne) {
            let equal = (0..n).all(|i| a[i].to_bits() == b[i].to_bits());
            return [boolean(equal == matches!(self, Eq)); 4];
        }
        // Widen before division and comparisons so INT_MIN / -1 never
        // traps. Division by zero and oversized shifts have undefined
        // GLSL results, including in unused lanes of vector instructions.
        let widen = |x: u32| if signed { x as i32 as i64 } else { x as i64 };
        core::array::from_fn(|i| {
            let x = a[i].to_bits();
            let y = b[i].to_bits();
            let (l, r) = (widen(x), widen(y));
            f32::from_bits(match self {
                ToFloat => return l as f32,
                FromFloat => {
                    if signed {
                        a[i] as i32 as u32
                    } else {
                        a[i] as u32
                    }
                }
                Neg => x.wrapping_neg(),
                Invert => !x,
                Add => x.wrapping_add(y),
                Sub => x.wrapping_sub(y),
                Mul => x.wrapping_mul(y),
                Div => l.checked_div(r).unwrap_or(0) as u32,
                Rem => l.checked_rem(r).unwrap_or(0) as u32,
                And => x & y,
                Or => x | y,
                Xor => x ^ y,
                Left => x.wrapping_shl(y),
                Right if signed => (x as i32).wrapping_shr(y) as u32,
                Right => x.wrapping_shr(y),
                Lt | Less => return boolean(l < r),
                Le => return boolean(l <= r),
                Gt | Greater => return boolean(l > r),
                Ge => return boolean(l >= r),
                Abs => l.abs() as u32,
                Sign => l.signum() as u32,
                Min => l.min(r) as u32,
                Max => l.max(r) as u32,
                Clamp => l.max(r).min(widen(c[i].to_bits())) as u32,
                Eq | Ne => unreachable!(),
            })
        })
    }
}
