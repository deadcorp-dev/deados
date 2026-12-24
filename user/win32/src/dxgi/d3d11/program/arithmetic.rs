//! Register operations shared by the graphics and compute interpreters.

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Modifier {
    #[default]
    None,
    Neg,
    Abs,
    NegAbs,
    IntegerNeg,
}

impl Modifier {
    // Accept exactly one extended modifier token, with no precision flags.
    pub(super) fn float(token: u32) -> Option<Self> {
        match token {
            0x41 => Some(Self::Neg),
            0x81 => Some(Self::Abs),
            0xc1 => Some(Self::NegAbs),
            _ => None,
        }
    }

    // Apply after swizzling, including when a missing source supplied zero.
    // Work on the register bits so signed zero and NaN payloads are preserved.
    pub(super) fn apply(self, bits: u32) -> u32 {
        match self {
            Self::None => bits,
            Self::Neg => bits ^ 0x80000000,
            Self::Abs => bits & 0x7fffffff,
            Self::NegAbs => bits | 0x80000000,
            Self::IntegerNeg => bits.wrapping_neg(),
        }
    }
}

// Keep register contents as bits. Only floating-point instructions
// flush subnormals, preserving their sign. MOV and buffer I/O are exact.
pub(super) fn flush(bits: u32) -> u32 {
    if bits & 0x7f80_0000 == 0 {
        bits & 0x8000_0000
    } else {
        bits
    }
}

// The loop proof and both interpreters must agree on wraparound, signed
// ordering and every bit of a comparison mask. The wrapping shifts use
// only the low five count bits. ISHR replicates bit 31, USHR inserts zero.
pub(super) fn integer(op: u32, a: u32, b: u32) -> u32 {
    let pass = match op {
        1 => return a & b,
        30 => return a.wrapping_add(b),
        32 => a == b,
        33 => a as i32 >= b as i32,
        34 => (a as i32) < b as i32,
        36 => return (a as i32).max(b as i32) as u32,
        37 => return (a as i32).min(b as i32) as u32,
        39 => a != b,
        41 => return a.wrapping_shl(b),
        42 => return (a as i32).wrapping_shr(b) as u32,
        60 => return a | b,
        79 => a < b,
        80 => a >= b,
        83 => return a.max(b),
        84 => return a.min(b),
        85 => return a.wrapping_shr(b),
        87 => return a ^ b,
        _ => unreachable!(),
    };
    u32::from(pass).wrapping_neg()
}

// IMAD and UMAD retain the same low word regardless of signedness.
pub(super) fn integer_mad(a: u32, b: u32, c: u32) -> u32 {
    a.wrapping_mul(b).wrapping_add(c)
}

// DXBC orders products high then low, division quotient then remainder.
pub(super) fn integer_pair(op: u32, a: u32, b: u32) -> (u32, u32) {
    let product = match op {
        38 => (i64::from(a as i32) * i64::from(b as i32)) as u64,
        81 => u64::from(a) * u64::from(b),
        78 if b == 0 => return (u32::MAX, u32::MAX),
        78 => return (a / b, a % b),
        _ => unreachable!(),
    };
    ((product >> 32) as u32, product as u32)
}

// Comparisons produce register masks, including when written to oMask.
// Flush only the operands. Reinterpreting a true result as a float
// yields a NaN, but every bit must reach the consuming instruction.
pub(super) fn compare(op: u32, a: u32, b: u32) -> u32 {
    let x = f32::from_bits(flush(a));
    let y = f32::from_bits(flush(b));
    let pass = match op {
        24 => x == y,
        29 => x >= y,
        49 => x < y,
        57 => x != y,
        _ => unreachable!(),
    };
    u32::from(pass).wrapping_neg()
}

pub(super) fn saturate(bits: u32) -> u32 {
    let v = f32::from_bits(flush(bits));
    if v.is_nan() || v <= 0.0 {
        0
    } else {
        v.min(1.0).to_bits()
    }
}

// Work with the magnitude so rounded integers keep the input sign,
// including a rounded result of zero. FRC always returns positive zero
// for integral inputs, including both zeros and flushed subnormals.
pub(super) fn rounding(op: u32, bits: u32) -> f32 {
    let x = f32::from_bits(flush(bits));
    let magnitude = x.abs();
    // Every finite binary32 value of magnitude 2^23 or greater is integral.
    if magnitude.to_bits() >= 0x4b000000 {
        return if op != 26 {
            x
        } else if x.is_finite() {
            0.
        } else {
            f32::NAN
        };
    }
    let whole = magnitude as u32;
    let fraction = magnitude - whole as f32;
    let increment = match op {
        26 => {
            if x < 0. && fraction != 0. {
                // For tiny negative inputs 1 - fraction can round up to
                // one, outside the half-open interval required by FRC.
                return (1. - fraction).min(f32::from_bits(0x3f7fffff));
            }
            return fraction;
        }
        64 => fraction > 0.5 || fraction == 0.5 && whole & 1 != 0,
        65 => x < 0. && fraction != 0.,
        66 => x > 0. && fraction != 0.,
        67 => false,
        _ => unreachable!(),
    };
    ((whole + u32::from(increment)) as f32).copysign(x)
}

pub(super) fn root(op: u32, bits: u32) -> f32 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};

    let x = f32::from_bits(flush(bits));
    if x == 0. {
        return if op == 68 {
            f32::INFINITY.copysign(x)
        } else {
            x
        };
    }
    if x < 0. {
        return f32::NAN;
    }
    // SAFETY: both Windows targets include SSE. Divide
    // by the rounded root to meet the RSQ error bound of 2^-21.
    let value = unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(x))) };
    if op == 68 { 1. / value } else { value }
}

pub(super) fn min_max(op: u32, a: u32, b: u32) -> f32 {
    let x = f32::from_bits(flush(a));
    let y = f32::from_bits(flush(b));
    // Rust min/max ignore a single NaN. Resolve equal zeros explicitly
    // so the sign follows the D3D11 recommendation in either order.
    if x == 0. && y == 0. {
        let bits = if op == 51 {
            x.to_bits() | y.to_bits()
        } else {
            x.to_bits() & y.to_bits()
        };
        return f32::from_bits(bits);
    }
    if op == 51 { x.min(y) } else { x.max(y) }
}

// DP2, DP3 and DP4 read the first N swizzled components, independent
// of the destination channels that receive the scalar result.
fn dot_width(op: u32) -> usize {
    debug_assert!(matches!(op, 15..=17));
    (op - 13) as usize
}

pub(super) fn dot_mask(op: u32, write_mask: u8) -> u8 {
    if matches!(op, 15..=17) {
        (1 << dot_width(op)) - 1
    } else {
        write_mask
    }
}

pub(super) fn dot(op: u32, read: impl Fn(usize) -> (u32, u32)) -> u32 {
    let product = |i| {
        let (a, b) = read(i);
        let x = f32::from_bits(flush(a));
        let y = f32::from_bits(flush(b));
        f32::from_bits(flush((x * y).to_bits()))
    };
    // Seed with the first product to preserve the sign of a negative zero.
    let mut sum = product(0);
    for i in 1..dot_width(op) {
        sum = f32::from_bits(flush((sum + product(i)).to_bits()));
    }
    sum.to_bits()
}
