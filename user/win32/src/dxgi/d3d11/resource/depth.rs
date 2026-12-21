//! D16 and R16 views share little-endian pairs of samples in the renderer's
//! word slices. Rows are contiguous, so an odd width can split a pair
//! across two scanlines. Only the end of a subresource has padding.

pub(crate) const MAX16: u32 = u16::MAX as u32;
pub(crate) const MAX24: u32 = 0x00ff_ffff;

// Use the same conversion for clears, raster depth and comparison samples.
// With 24 bits in each input significand, f64 preserves the full product.
pub(crate) fn unorm(z: f32, max: u32) -> u32 {
    let scaled = f64::from(z.clamp(0., 1.)) * f64::from(max);
    let n = scaled as u32;
    let f = scaled - f64::from(n);
    n + u32::from(f > 0.5 || f == 0.5 && n & 1 != 0)
}

#[inline]
pub(crate) fn read16(words: &[u32], index: usize) -> u32 {
    (words[index / 2] >> ((index & 1) * 16)) & MAX16
}

#[inline]
pub(crate) fn write16(words: &mut [u32], index: usize, value: u16) {
    let shift = (index & 1) * 16;
    let word = &mut words[index / 2];
    *word = (*word & !(MAX16 << shift)) | (u32::from(value) << shift);
}

pub(crate) fn clear16(words: &mut [u32], count: usize, value: u16) {
    let pair = u32::from(value) * 0x0001_0001;
    words[..count / 2].fill(pair);
    if count & 1 != 0 {
        write16(words, count - 1, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth16_normalization_round_trips_every_code() {
        for code in 0..=MAX16 {
            assert_eq!(unorm(code as f32 / MAX16 as f32, MAX16), code);
        }
        for max in [MAX16, MAX24] {
            assert_eq!(unorm(-1., max), 0);
            assert_eq!(unorm(0.5, max), (max + 1) / 2);
            assert_eq!(unorm(2., max), max);
        }
    }

    #[test]
    fn odd_rows_keep_the_neighbor_and_final_padding() {
        let mut words = [0xdead_beef; 9];
        clear16(&mut words, 15, 0x1234);
        assert_eq!(words[7], 0xdead_1234);
        assert_eq!(words[8], 0xdead_beef);
        write16(&mut words, 4, 0xabcd);
        assert_eq!(words[2], 0x1234_abcd);
        write16(&mut words, 5, 0x7654);
        assert_eq!(words[2], 0x7654_abcd);
        assert_eq!(read16(&words, 4), 0xabcd);
        assert_eq!(read16(&words, 5), 0x7654);
        assert_eq!(read16(&words, 14), 0x1234);
    }

    #[test]
    fn masked_multisample_writes_do_not_cross_samples_or_pixels() {
        for n in [2, 4, 8, 16] {
            let mut words = [0; 24];
            clear16(&mut words, 3 * n, 65535);
            for sample in (0..n).step_by(2) {
                write16(&mut words, n + sample, sample as u16);
            }
            for at in 0..3 * n {
                let set = (n..2 * n).contains(&at) && at % 2 == 0;
                assert_eq!(
                    read16(&words, at),
                    if set { (at - n) as u32 } else { MAX16 }
                );
            }
        }
    }
}
