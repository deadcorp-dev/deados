//! Normalized fixed-point color and depth arithmetic.
use super::packed::{read16, write16};

pub(crate) const MAX16: u32 = u16::MAX as u32;
pub(crate) const MAX24: u32 = 0x00ff_ffff;

// Use the same conversion for clears, raster depth and comparison samples.
// With 24 bits in each input significand, f64 preserves the full product.
pub(crate) fn quantize(z: f32, max: u32) -> u32 {
    let scaled = f64::from(z.clamp(0., 1.)) * f64::from(max);
    let n = scaled as u32;
    let f = scaled - f64::from(n);
    n + u32::from(f > 0.5 || f == 0.5 && n & 1 != 0)
}

// Round a UNORM average once, breaking ties toward the even integer.
pub(super) fn mean(total: u32, n: u32) -> u32 {
    let low = total / n;
    let twice = 2 * (total % n);
    low + u32::from(twice > n || twice == n && low & 1 != 0)
}

pub(super) fn reduce16(size: [usize; 2], src: &[u32], dst: &mut [u32]) {
    super::subresource::mip_taps(size, |i, taps| {
        let sum = taps.into_iter().map(|at| read16(src, at)).sum();
        write16(dst, i, mean(sum, 4) as u16);
    });
}

pub(super) fn resolve16(src: &[u32], dst: &mut [u32], samples: usize) {
    // Multisampled textures have 2, 4, 8 or 16 samples per pixel, so
    // each pixel begins on a whole word. Split pairs before addition.
    for (i, pairs) in src.chunks_exact(samples / 2).enumerate() {
        let sum = pairs
            .iter()
            .map(|&pair| (pair & MAX16) + (pair >> 16))
            .sum();
        write16(dst, i, mean(sum, samples as u32) as u16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth16_normalization_round_trips_every_code() {
        for code in 0..=MAX16 {
            assert_eq!(quantize(code as f32 / MAX16 as f32, MAX16), code);
        }
        for max in [MAX16, MAX24] {
            assert_eq!(quantize(-1., max), 0);
            assert_eq!(quantize(0.5, max), (max + 1) / 2);
            assert_eq!(quantize(2., max), max);
        }
    }

    #[test]
    fn r16_mips_average_texels_across_words_and_keep_padding() {
        let mut src = [0; 4];
        for i in 0..8 {
            write16(
                &mut src,
                i,
                1005 + 10 * (i % 4) as u16 + 12 * (i / 4) as u16,
            );
        }
        let mut row = [0];
        reduce16([4, 2], &src, &mut row);
        assert_eq!(row[0], 1016 | (1036 << 16));
        for size in [[1, 2], [2, 1]] {
            let mut last = [0xabcd_ffff];
            reduce16(size, &row, &mut last);
            assert_eq!(last[0], 0xabcd_0000 | 1026);
        }
        // Two pairs of consecutive codes: round one tie down and one up.
        for size in [[4, 1], [1, 4]] {
            reduce16(size, &[0x0001_0000, 0x0002_0001], &mut row);
            assert_eq!(row[0], 0x0002_0000);
        }
    }

    #[test]
    fn r16_resolve_averages_each_sample_group_without_carry() {
        for n in [2, 4, 8, 16] {
            let mut src = [u32::MAX; 24];
            src[..n / 2].fill(0xffff_fffe);
            src[n / 2..n].fill(0x0002_0001);
            let mut dst = [0x1234_5678; 2];
            resolve16(&src[..3 * n / 2], &mut dst, n);
            assert_eq!(dst, [0x0002_fffe, 0x1234_ffff]);
        }
    }
}
