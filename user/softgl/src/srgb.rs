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

pub fn decode(value: u8) -> f32 {
    LINEAR[value as usize]
}

pub fn rgba([r, g, b, a]: [u8; 4]) -> [f32; 4] {
    [decode(r), decode(g), decode(b), f32::from(a) / 255.]
}

pub fn encode(value: f32) -> u8 {
    // Half steps in encoded space. Negative inputs and NaNs map to zero.
    THRESHOLDS.partition_point(|&threshold| threshold <= value) as u8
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
