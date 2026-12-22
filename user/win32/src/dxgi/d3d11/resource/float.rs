//! Float color samples. Arithmetic uses f32 even for a binary16 target.
//! Quantize only when storing a result.
use super::packed::{read16, write16};
use super::program::vertex::{half, rg11b10_float};

// D3D11 sections 3.1.5 and 3.2.2 require round-toward-zero on narrowing.
// Retain the sign on underflow and distinguish finite overflow from infinity.
pub(super) fn half_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = (bits >> 23) & 255;
    let fraction = bits & 0x7f_ffff;
    let magnitude = match exponent {
        0..=102 => 0,
        // A subnormal has no implicit leading bit. Express the full
        // significand in units of 2^-24, dropping fractional bits.
        103..=112 => ((0x80_0000 | fraction) >> (126 - exponent)) as u16,
        113..=142 => (((exponent - 112) << 10) | (fraction >> 13)) as u16,
        255 if fraction == 0 => 0x7c00,
        255 => 0x7c00 | ((fraction >> 13) as u16).max(1),
        _ => 0x7bff,
    };
    sign | magnitude
}

// The exponent range is identical to binary16. Both conversions truncate
// toward zero, so discarding more fraction bits needs no second rounding.
// Keep a nonzero NaN payload even if all its bits would be discarded.
fn unsigned_bits(value: f32, drop: u32) -> u32 {
    let bits = u32::from(half_bits(value));
    let magnitude = bits & 0x7fff;
    if magnitude > 0x7c00 {
        (magnitude >> drop).max((0x7c00 >> drop) + 1)
    } else if bits & 0x8000 != 0 {
        0
    } else {
        bits >> drop
    }
}

pub(super) fn pack_rg11b10([r, g, b, _]: [f32; 4]) -> u32 {
    unsigned_bits(r, 4) | (unsigned_bits(g, 4) << 11) | (unsigned_bits(b, 5) << 22)
}

pub(super) fn average_rg11b10(samples: &[u32]) -> u32 {
    let mut sum = [0.; 3];
    for &pixel in samples {
        for (total, value) in sum.iter_mut().zip(rg11b10_float(pixel)) {
            *total += value;
        }
    }
    let [r, g, b] = sum.map(|v| v / samples.len() as f32);
    pack_rg11b10([r, g, b, 1.])
}

// R16G16_FLOAT uses one word per sample, with red in the low half.
#[inline]
pub(super) fn pack_rg16(red: f32, green: f32) -> u32 {
    u32::from(half_bits(red)) | (u32::from(half_bits(green)) << 16)
}

#[inline]
pub(crate) fn unpack_rg16(pixel: u32) -> [f32; 4] {
    [half(pixel as u16), half((pixel >> 16) as u16), 0., 1.]
}

pub(super) fn average_rg16(samples: &[u32]) -> u32 {
    let (mut red, mut green) = (0., 0.);
    for &pixel in samples {
        let [r, g, ..] = unpack_rg16(pixel);
        red += r;
        green += g;
    }
    let count = samples.len() as f32;
    pack_rg16(red / count, green / count)
}

// Two adjacent words make one sample. Work in word pairs so the same
// code handles an odd-width row and a single pixel at the tail of a mip.
#[inline]
pub(crate) fn pack_rgba16([r, g, b, a]: [f32; 4]) -> [u32; 2] {
    [pack_rg16(r, g), pack_rg16(b, a)]
}

#[inline]
pub(crate) fn unpack_rgba16([rg, ba]: [u32; 2]) -> [f32; 4] {
    let [r, g, ..] = unpack_rg16(rg);
    let [b, a, ..] = unpack_rg16(ba);
    [r, g, b, a]
}

pub(super) fn average_rgba16(samples: &[[u32; 2]]) -> [u32; 2] {
    let mut sum = [0.; 4];
    for &pixel in samples {
        for (total, value) in sum.iter_mut().zip(unpack_rgba16(pixel)) {
            *total += value;
        }
    }
    pack_rgba16(sum.map(|value| value / samples.len() as f32))
}

pub(super) fn reduce16(size: [usize; 2], src: &[u32], dst: &mut [u32]) {
    super::subresource::mip_taps(size, |i, taps| {
        let sum: f32 = taps
            .into_iter()
            .map(|at| half(read16(src, at) as u16))
            .sum();
        write16(dst, i, half_bits(sum * 0.25));
    });
}

pub(super) fn resolve16(src: &[u32], dst: &mut [u32], samples: usize) {
    // All supported counts are even. A sum of up to 16 finite binary16
    // values fits in f32, including when every sample is at the limit.
    for (i, pairs) in src.chunks_exact(samples / 2).enumerate() {
        let sum: f32 = pairs
            .iter()
            .map(|&pair| half(pair as u16) + half((pair >> 16) as u16))
            .sum();
        write16(dst, i, half_bits(sum / samples as f32));
    }
}

pub(super) fn average(samples: &[u32]) -> u32 {
    // All supported counts are powers of two. Weight each term before
    // summing so that even a uniform f32::MAX surface stays finite.
    let weight = 1. / samples.len() as f32;
    samples
        .iter()
        .map(|&v| f32::from_bits(v) * weight)
        .sum::<f32>()
        .to_bits()
}

#[cfg(test)]
mod tests {
    use super::super::subresource::{reduce, resolve};
    use super::*;

    #[test]
    fn rg11b10_round_trips_every_field_and_supplies_alpha() {
        for r in 0..2048 {
            let pixel = r | ((2047 - r) << 11) | ((r & 1023) << 22);
            let value = rg11b10_float(pixel);
            assert_eq!(value[3], 1.);
            assert_eq!(pack_rg11b10(value), pixel);
        }
        assert_eq!(
            rg11b10_float(0x3c0 | (0x400 << 11) | (0x1c0 << 22)),
            [1., 2., 0.5, 1.]
        );
    }

    #[test]
    fn rg11b10_narrows_subnormals_and_special_values() {
        let small = 1. / 1048576.;
        assert_eq!(pack_rg11b10([small, small / 2., small, -1.]), 1);
        assert_eq!(pack_rg11b10([-0., -1., f32::NEG_INFINITY, 1.]), 0);
        assert_eq!(
            pack_rg11b10([f32::MAX, f32::INFINITY, f32::MAX, 0.]),
            0x7bf | (0x7c0 << 11) | (0x3df << 22)
        );
        let nan = f32::from_bits(0xff80_0001);
        let result = rg11b10_float(pack_rg11b10([nan, f32::NAN, nan, 0.]));
        assert!(result[..3].iter().all(|v| v.is_nan()));
    }

    #[test]
    fn rg11b10_mips_average_values_after_clamping_negative_inputs() {
        let src: [_; 8] = core::array::from_fn(|i| {
            let (x, y) = ((i % 4) as f32, (i / 4) as f32);
            pack_rg11b10([
                2. * x + 4. * y - 2.125,
                3.75 - x - 4. * y,
                1.375 + 0.5 * x - 2. * y,
                0.5,
            ])
        });
        let mut row = [0; 2];
        reduce([4, 2], &src, &mut row, average_rg11b10);
        assert_eq!(rg11b10_float(row[0]), [1.4375, 1.625, 0.8125, 1.]);
        assert_eq!(rg11b10_float(row[1]), [4.875, 0.625, 1.625, 1.]);
        for size in [[1, 2], [2, 1]] {
            let mut last = [0];
            reduce(size, &row, &mut last, average_rg11b10);
            assert_eq!(rg11b10_float(last[0]), [3.15625, 1.125, 1.21875, 1.]);
        }
    }

    #[test]
    fn rg11b10_resolve_truncates_each_average_once() {
        let max = pack_rg11b10([65024., 65024., 64512., 1.]);
        for n in [2, 4, 8, 16] {
            let mut src = [max; 32];
            src[..n / 2].fill(pack_rg11b10([1., 0.5, 1., 1.]));
            src[n / 2..n].fill(pack_rg11b10([1.046875, 3.5, 1.09375, 1.]));
            let mut dst = [0; 2];
            resolve(&src[..2 * n], &mut dst, n, average_rg11b10);
            assert_eq!(rg11b10_float(dst[0]), [1.015625, 2., 1.03125, 1.]);
            assert_eq!(dst[1], max);
        }
    }

    #[test]
    fn every_binary16_encoding_round_trips() {
        for code in 0..=u16::MAX {
            assert_eq!(half_bits(half(code)), code);
        }
    }

    #[test]
    fn narrow_toward_zero_preserves_sign_and_nan_class() {
        for (bits, expected) in [
            (0x3300_0000, 0),
            (0x337f_ffff, 0),
            (0x3380_0000, 1),
            (0x387f_ffff, 0x03ff),
            (0x3880_0000, 0x0400),
            (0x3f80_1fff, 0x3c00),
            (0x3f80_2000, 0x3c01),
            (0x477f_e000, 0x7bff),
            (0x7f7f_ffff, 0x7bff),
            (0x7f80_0000, 0x7c00),
        ] {
            assert_eq!(half_bits(f32::from_bits(bits)), expected);
            assert_eq!(half_bits(-f32::from_bits(bits)), expected | 0x8000);
        }
        // Even when every payload bit would be discarded, keep a NaN.
        assert!(half(half_bits(f32::from_bits(0x7f80_0001))).is_nan());
    }

    #[test]
    fn rgba16_stores_blue_and_alpha_in_the_second_word() {
        let pixel = [-2.125, 3.75, 0.5, -4.];
        let words = [0x4380_c040, 0xc400_3800];
        assert_eq!(pack_rgba16(pixel), words);
        assert_eq!(unpack_rgba16(words), pixel);
        let special = [0x7c00_8000, 0x0001_fc00];
        assert_eq!(pack_rgba16(unpack_rgba16(special)), special);
    }

    #[test]
    fn rgba16_mips_keep_pixel_pairs_together() {
        let src: [_; 8] = core::array::from_fn(|i| {
            let (x, y) = ((i % 4) as f32, (i / 4) as f32);
            pack_rgba16([x, y, x - y, 4. - x - y])
        });
        let mut row = [[0; 2]; 2];
        reduce([4, 2], &src, &mut row, average_rgba16);
        assert_eq!(
            row.map(unpack_rgba16),
            [[0.5, 0.5, 0., 3.], [2.5, 0.5, 2., 1.]]
        );
        for size in [[1, 2], [2, 1]] {
            let mut last = [[0; 2]];
            reduce(size, &row, &mut last, average_rgba16);
            assert_eq!(unpack_rgba16(last[0]), [1.5, 0.5, 1., 2.]);
        }
    }

    #[test]
    fn rgba16_resolve_preserves_adjacent_pixels_and_padding() {
        for n in [2, 4, 8, 16] {
            let mut src = [[0x7bff_fbff, 0x0001_8001]; 48];
            src[n..n + n / 2].fill([0x4000_c000, 0x0002_8002]);
            src[n + n / 2..2 * n].fill([0x4400_4000, 0x0003_8003]);
            src[2 * n..3 * n].fill([0x3c00_bc00, 0x3800_4400]);
            let mut dst = [0xdead_beef; 8];
            resolve(&src[..3 * n], dst.as_chunks_mut::<2>().0, n, average_rgba16);
            assert_eq!(
                dst,
                [
                    0x7bff_fbff,
                    0x0001_8001,
                    0x4200_0000,
                    0x0002_8002,
                    0x3c00_bc00,
                    0x3800_4400,
                    0xdead_beef,
                    0xdead_beef,
                ]
            );
        }
    }

    #[test]
    fn rg16_channels_keep_their_order_and_sign() {
        assert_eq!(pack_rg16(-2.125, 3.75), 0x4380_c040);
        assert_eq!(unpack_rg16(0x4380_c040), [-2.125, 3.75, 0., 1.]);
        for code in 0..=u16::MAX {
            let word = u32::from(code) | (u32::from(!code) << 16);
            let [r, g, ..] = unpack_rg16(word);
            assert_eq!(pack_rg16(r, g), word);
        }
    }

    #[test]
    fn rg16_mips_keep_independent_signed_gradients() {
        let src = core::array::from_fn::<_, 8, _>(|i| {
            let (x, y) = ((i % 4) as f32, (i / 4) as f32);
            pack_rg16(2. * x + 4. * y - 2.125, 3.75 - x - 4. * y)
        });
        let mut row = [0; 2];
        reduce([4, 2], &src, &mut row, average_rg16);
        assert_eq!(
            row.map(unpack_rg16),
            [[0.875, 1.25, 0., 1.], [4.875, -0.75, 0., 1.]]
        );
        for size in [[1, 2], [2, 1]] {
            let mut last = [0];
            reduce(size, &row, &mut last, average_rg16);
            assert_eq!(unpack_rg16(last[0]), [2.875, 0.25, 0., 1.]);
        }
    }

    #[test]
    fn rg16_resolve_narrows_each_channel_once() {
        for n in [2, 4, 8, 16] {
            let mut samples = [0x8002_7bff; 16];
            samples[..n / 2].fill(0x8001_7bfe);
            // Both means lie halfway between representable values.
            assert_eq!(average_rg16(&samples[..n]), 0x8001_7bfe);
            samples[..n / 2].fill(0x0002_fbff);
            assert_eq!(average_rg16(&samples[..n]), 0);
        }
    }

    #[test]
    fn half_mips_average_signed_values_before_narrowing() {
        let mut src = [0; 4];
        for (i, value) in [-2.125, -0.125, 1.875, 3.875, 1.875, 3.875, 5.875, 7.875]
            .into_iter()
            .enumerate()
        {
            write16(&mut src, i, half_bits(value));
        }
        let mut row = [0];
        reduce16([4, 2], &src, &mut row);
        assert_eq!(row[0], 0x44e0_3b00);
        for size in [[1, 2], [2, 1]] {
            let mut last = [0xdead_beef];
            reduce16(size, &row, &mut last);
            assert_eq!(last[0], 0xdead_41c0);
        }
    }

    #[test]
    fn half_resolve_averages_distinct_pixels_and_preserves_padding() {
        for n in [2, 4, 8, 16] {
            let mut src = [0x7bff_7bff; 24];
            src[..n / 2].fill(0xc400_4000); // -4 and 2
            src[n / 2..n].fill(0x0001_0003); // subnormals
            let mut dst = [0xfeed_beef; 2];
            resolve16(&src[..3 * n / 2], &mut dst, n);
            assert_eq!(dst, [0x0002_bc00, 0xfeed_7bff]);
        }
    }

    #[test]
    fn float_resolve_averages_samples_without_saturating() {
        for n in [2, 4, 8, 16] {
            assert_eq!(average(&[f32::MAX.to_bits(); 16][..n]), f32::MAX.to_bits());
            let mut samples = [(-4.25f32).to_bits(); 16];
            samples[..n / 2].fill(1.75f32.to_bits());
            assert_eq!(f32::from_bits(average(&samples[..n])), -1.25);
        }
    }

    #[test]
    fn float_mips_include_both_one_dimensional_tails() {
        let pixels = [-2.125, -0.125, 1.875, 3.875, 1.875, 3.875, 5.875, 7.875].map(f32::to_bits);
        let mut row = [0; 2];
        reduce([4, 2], &pixels, &mut row, average);
        assert_eq!(row.map(f32::from_bits), [0.875, 4.875]);
        for size in [[1, 2], [2, 1]] {
            let mut last = [0];
            reduce(size, &row, &mut last, average);
            assert_eq!(f32::from_bits(last[0]), 2.875);
        }
    }
}
