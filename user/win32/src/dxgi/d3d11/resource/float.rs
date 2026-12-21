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

// Both dimensions are powers of two, and may reach one at different levels.
pub(super) fn reduce([w, h]: [usize; 2], src: &[u32], dst: &mut [u32]) {
    let width = (w / 2).max(1);
    let dx = usize::from(w > 1);
    let dy = if h > 1 { w } else { 0 };
    for (y, row) in dst.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let at = 2 * (y * w + x);
            *pixel = average(&[src[at], src[at + dx], src[at + dy], src[at + dy + dx]]);
        }
    }
}

#[cfg(test)]
mod tests {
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
        reduce([4, 2], &pixels, &mut row);
        assert_eq!(row.map(f32::from_bits), [0.875, 4.875]);
        for size in [[1, 2], [2, 1]] {
            let mut last = [0];
            reduce(size, &row, &mut last);
            assert_eq!(f32::from_bits(last[0]), 2.875);
        }
    }
}
