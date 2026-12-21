//! R32_FLOAT samples are stored as words. Filter the scalar values before
//! converting back to bits, including the last row or column of a mip chain.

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
    use super::super::subresource::reduce;
    use super::*;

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
