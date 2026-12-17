//! IEC 61966-2-1 transfer for byte textures. Only RGB is nonlinear.
//! Build the inverse curve and its quantization thresholds at compile
//! time so neither conversion needs a runtime math library.
const fn linear(x: f64) -> f64 {
    if x <= 0.04045 {
        return x / 12.92;
    }
    // y^2.4 = fifth root of y^12. All inputs are in [0,1].
    let y = (x + 0.055) / 1.055;
    let cube = y * y * y;
    let sixth = cube * cube;
    let mut lo = 0.;
    let mut hi = 1.;
    let mut i = 0;
    while i < 48 {
        let mid = (lo + hi) * 0.5;
        let sq = mid * mid;
        if sq * sq * mid < sixth * sixth {
            lo = mid;
        } else {
            hi = mid;
        }
        i += 1;
    }
    (lo + hi) * 0.5
}

const fn table<const N: usize>(offset: f64) -> [f32; N] {
    let mut values = [0.; N];
    let mut i = 0;
    while i < N {
        values[i] = linear((i as f64 + offset) / 255.) as f32;
        i += 1;
    }
    values
}

static LINEAR: [f32; 256] = table(0.);
static THRESHOLDS: [f32; 255] = table(0.5);

// Direct IEEE-754 bucket index covering [THRESHOLDS[0], THRESHOLDS[254]).
// Each bucket spans 2^17 ULP (1/64 of an octave), containing at most two
// quantization thresholds, verified at compile time below.
const BUCKET_SHIFT: u32 = 17;
const BASE_BITS: u32 = THRESHOLDS[0].to_bits() & !((1u32 << BUCKET_SHIFT) - 1);
const MAX_BITS: u32 = THRESHOLDS[254].to_bits();
const BUCKET_COUNT: usize = (((MAX_BITS - BASE_BITS) >> BUCKET_SHIFT) + 1) as usize;

const fn build_encode_lut() -> [u8; BUCKET_COUNT] {
    let mut lut = [0u8; BUCKET_COUNT];
    let mut b = 0usize;
    let mut k = 0usize;
    while b < BUCKET_COUNT {
        let bucket_start = BASE_BITS + ((b as u32) << BUCKET_SHIFT);
        while k < 254 && THRESHOLDS[k].to_bits() < bucket_start {
            k += 1;
        }
        lut[b] = k as u8;
        let bucket_end = bucket_start + (1u32 << BUCKET_SHIFT);
        let mut hi = k;
        while hi < 254 && THRESHOLDS[hi].to_bits() < bucket_end {
            hi += 1;
        }
        assert!(hi - k <= 2);
        b += 1;
    }
    lut
}

static ENCODE_LUT: [u8; BUCKET_COUNT] = build_encode_lut();

pub fn decode(value: u8) -> f32 {
    LINEAR[value as usize]
}

pub fn rgba([r, g, b, a]: [u8; 4]) -> [f32; 4] {
    [decode(r), decode(g), decode(b), f32::from(a) / 255.]
}

#[inline]
pub fn encode(value: f32) -> u8 {
    // Half steps in encoded space. Negative inputs and NaNs map to zero.
    if !(value >= THRESHOLDS[0]) {
        return 0;
    }
    if value >= THRESHOLDS[254] {
        return 255;
    }
    let idx = ((value.to_bits() - BASE_BITS) >> BUCKET_SHIFT) as usize;
    let mut k = ENCODE_LUT[idx] as usize;
    k += usize::from(THRESHOLDS[k] <= value);
    k += usize::from(THRESHOLDS[k] <= value);
    k as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_reduction_keeps_alpha_rounding_and_skips_encoded_filtering() {
        use crate::{CoverageSource, MipFilter};
        let mut source = CoverageSource::new(None).with_reduction(
            |_, _, _, _| panic!("device would average encoded bytes"),
            |_| unreachable!(),
        );
        let data = [0x00000000, 0x01ffffff, 0x01ffffff, 0x00000000];
        let mut out = [0u32];
        source
            .reduce([2, 2], &data, &mut out, MipFilter::SrgbEven)
            .unwrap();
        assert_eq!(out, [0x00bcbcbc]);
        source
            .reduce([2, 2], &data, &mut out, MipFilter::Srgb)
            .unwrap();
        assert_eq!(out, [0x01bcbcbc]);
    }

    #[test]
    fn transfer_and_linear_alpha() {
        for byte in 0..=255 {
            let x = f64::from(byte) / 255.;
            let expected = if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            };
            assert_eq!(decode(byte), expected as f32);
            assert_eq!(encode(decode(byte)), byte);
            assert_eq!(rgba([byte; 4])[3], x as f32);
        }
        for i in 0..=65535 {
            let x = f64::from(i as f32 / 65535.);
            let encoded = if x <= 0.0031308 {
                12.92 * x
            } else {
                1.055 * x.powf(1. / 2.4) - 0.055
            };
            assert_eq!(encode(x as f32), (encoded * 255. + 0.5) as u8);
        }
        assert_eq!(
            [f32::NEG_INFINITY, f32::NAN, f32::INFINITY].map(encode),
            [0, 0, 255]
        );
    }
}
