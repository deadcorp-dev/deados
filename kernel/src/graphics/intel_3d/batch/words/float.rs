//! Integer-only oracle for the private SIMD16 floating-point word chains.
//! Keep kernel FP state untouched. Admit normal binary32 and signed zero,
//! rejecting special inputs and results outside this range before submission.

const SIGN: u32 = 1 << 31;
const HIDDEN: u32 = 1 << 23;

fn parts(bits: u32) -> Option<(u64, i32)> {
    let magnitude = bits & !SIGN;
    match magnitude >> 23 {
        0 if magnitude == 0 => Some((0, 0)),
        0 | 255 => None,
        e => Some((
            u64::from(HIDDEN | (magnitude & (HIDDEN - 1))),
            e as i32 - 150,
        )),
    }
}

// Encode sign * magnitude * 2^scale. Exact products and aligned sums
// fit in 50 bits. Discard low bits only once, rounding ties to even.
fn rounded(sign: u32, magnitude: u64, scale: i32) -> Option<u32> {
    if magnitude == 0 {
        return Some(sign);
    }
    let top = 63 - magnitude.leading_zeros() as i32;
    let mut exponent = top + scale + 127;
    // The representable neighbor below MIN_NORMAL is a subnormal.
    // Its spacing is twice the normalized spacing in this binade.
    // A midpoint tie rounds upward to the even minimum normal.
    if exponent == 0 {
        return ((magnitude << (63 - top)) >= (0xff_ffffu64 << 40)).then_some(sign | HIDDEN);
    }
    let mut sig = if top <= 23 {
        magnitude << (23 - top)
    } else {
        let shift = top - 23;
        let half = 1u64 << (shift - 1);
        let low = magnitude & (2 * half - 1);
        let kept = magnitude >> shift;
        kept + u64::from(low > half || low == half && kept & 1 != 0)
    };
    if sig == 1 << 24 {
        sig >>= 1;
        exponent += 1;
    }
    if !(1..255).contains(&exponent) {
        return None;
    }
    Some(sign | ((exponent as u32) << 23) | (sig as u32 & (HIDDEN - 1)))
}

pub(super) fn binary(a: u32, b: u32, multiply: bool) -> Option<u32> {
    let (a, b) = if a & !SIGN >= b & !SIGN {
        (a, b)
    } else {
        (b, a)
    };
    let (x, e) = parts(a)?;
    let (y, f) = parts(b)?;
    if multiply {
        return rounded((a ^ b) & SIGN, x * y, e + f);
    }
    if x == 0 {
        return Some(a & b & SIGN);
    }
    // Even just below a power of two, a gap beyond 25 puts the
    // smaller operand strictly inside the rounding interval.
    if y == 0 || e - f > 25 {
        return Some(a);
    }
    let lhs = x << (e - f);
    let sum = if (a ^ b) & SIGN == 0 {
        lhs + y
    } else {
        lhs - y
    };
    if sum == 0 {
        Some(0)
    } else {
        rounded(a & SIGN, sum, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_word_oracle_matches_binary32() {
        let check = |a: u32, b: u32| {
            let (x, y) = (f32::from_bits(a), f32::from_bits(b));
            for (mul, z) in [(false, x + y), (true, x * y)] {
                let expected = if ![x, y].iter().all(|v| *v == 0. || v.is_normal()) {
                    None
                } else if z.is_normal() || z == 0. && (!mul || x == 0. || y == 0.) {
                    Some(z.to_bits())
                } else {
                    None
                };
                assert_eq!(binary(a, b, mul), expected, "{a:x} {b:x} mul={mul}");
            }
        };
        let cases = [
            0, SIGN, 1, 0x7f800000, 0x7fc00000, 0x00800000, 0x00800001, 0x7f7fffff, 0x3f800000,
            0x3f800001, 0x3f7fffff, 0x33800000, 0x33000000, 0x33000001,
        ];
        for a in cases {
            for b in cases {
                check(a, b);
                check(a | SIGN, b);
                check(a | SIGN, b | SIGN);
            }
        }
        let mut state = 0x12345678u32;
        let mut next = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            state
        };
        for _ in 0..50000 {
            check(next(), next());
        }
    }
}
