//! Shader Model 4 transcendental operations. Use binary64 intermediates
//! for range reduction and round to binary32 at the register boundary.
use super::arithmetic::flush;
use core::f64::consts::{FRAC_2_PI, FRAC_PI_2, LN_2, LOG2_E, SQRT_2};

pub(super) fn exp2(bits: u32) -> f32 {
    let x = f64::from(f32::from_bits(flush(bits)));
    if x.is_nan() {
        return f32::NAN;
    }
    if x < -126. {
        return 0.; // Flush subnormal outputs.
    }
    if x >= 128. {
        return f32::INFINITY;
    }
    // Reduce to exp(t) for |t| <= ln(2)/2. Construct 2^k in binary64
    // because k can round to 128 while the final result is still finite.
    let k = (x + 0.5f64.copysign(x)) as i32;
    let t = (x - f64::from(k)) * LN_2;
    let scale = f64::from_bits(((k + 1023) as u64) << 52);
    // Degree eight Taylor polynomial. The omitted tail is below 3e-10.
    let mut p = 1. / 40320.;
    for c in [
        1. / 5040.,
        1. / 720.,
        1. / 120.,
        1. / 24.,
        1. / 6.,
        0.5,
        1.,
        1.,
    ] {
        p = c + t * p;
    }
    (scale * p) as f32
}

pub(super) fn log2(bits: u32) -> f32 {
    let x = f32::from_bits(flush(bits));
    if x == 0. {
        return f32::NEG_INFINITY;
    }
    if x < 0. || x.is_nan() {
        return f32::NAN;
    }
    if x == f32::INFINITY {
        return x;
    }
    // Center the significand around one. In ln(m) = 2 atanh(z), this
    // keeps |z| below 0.172 and avoids cancellation for inputs near one.
    let mut k = (bits >> 23) as i32 - 127;
    let mut m = f64::from(f32::from_bits((bits & 0x7fffff) | 0x3f800000));
    if m > SQRT_2 {
        k += 1;
        m *= 0.5;
    }
    let z = (m - 1.) / (m + 1.);
    let t = z * z;
    let series = 1. + t * (1. / 3. + t * (1. / 5. + t * (1. / 7. + t * (1. / 9. + t / 11.))));
    (f64::from(k) + 2. * LOG2_E * z * series) as f32
}

// Return the nearest quadrant and the signed offset from its axis.
// Subtracting a binary64 multiple of pi/2 loses the quadrant for very
// large angles. Keep two integer bits and 62 fraction bits of x * 2/pi.
fn reduce(x: f32) -> (u32, f64) {
    if x < 1_048_576. {
        let x = f64::from(x);
        let q = (x * FRAC_2_PI + 0.5) as u32;
        return (q & 3, x - f64::from(q) * FRAC_PI_2);
    }

    // floor(2^192 * 2/pi), least significant word first. Even for the
    // largest binary32 input the truncation contributes less than 2^-64.
    const TWO_OVER_PI: [u64; 3] = [
        0xdb62_9599_3c43_9041,
        0xfc27_57d1_f534_ddc0,
        0xa2f9_836e_4e44_1529,
    ];
    let mantissa = u128::from((x.to_bits() & 0x7fffff) | 0x800000);
    let exponent = (x.to_bits() >> 23) as usize - 127;
    let mut product = [0u64; 4];
    let mut carry = 0;
    for (i, word) in TWO_OVER_PI.into_iter().enumerate() {
        let p = mantissa * u128::from(word) + carry;
        product[i] = p as u64;
        carry = p >> 64;
    }
    product[3] = carry as u64;
    // x = mantissa * 2^(exponent-23). The shift is 26..133.
    let shift = 192 + 23 - 62 - exponent;
    let i = shift / 64;
    let window = u128::from(product[i]) | (u128::from(product[i + 1]) << 64);
    let fixed = (window >> (shift % 64)) as u64;
    let unit = 1u64 << 62;
    let quadrant = fixed.wrapping_add(unit / 2) >> 62;
    // Sign-extend the low 62 bits to center the fraction at zero.
    let fraction = ((fixed << 2) as i64 >> 2) as f64 / unit as f64;
    (quadrant as u32, fraction * FRAC_PI_2)
}

pub(super) fn sincos(bits: u32) -> (f32, f32) {
    let x = f32::from_bits(flush(bits));
    if !x.is_finite() {
        return (f32::NAN, f32::NAN);
    }
    if x == 0. {
        return (x, 1.);
    }
    let (q, t) = reduce(x.abs());
    // On [-pi/4, pi/4] the next terms in both series are below 2e-10.
    let z = -t * t;
    let s = t
        * (1.
            + z * (1. / 6.
                + z * (1. / 120. + z * (1. / 5040. + z * (1. / 362880. + z / 39916800.)))));
    let c = 1. + z * (0.5 + z * (1. / 24. + z * (1. / 720. + z * (1. / 40320. + z / 3628800.))));
    let (sin, cos) = match q {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    };
    (
        if x.is_sign_negative() { -sin } else { sin } as f32,
        cos as f32,
    )
}
