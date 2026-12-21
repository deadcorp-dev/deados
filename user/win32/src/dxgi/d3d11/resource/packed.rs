//! R10G10B10A2_UNORM uses the same component layout for textures, typed
//! buffers and vertex attributes. Filter each field before packing it.
use super::program::vertex::rgb10_channels;

pub(super) fn unorm(value: f32, max: u32) -> u32 {
    let scaled = value.clamp(0., 1.) * max as f32;
    let low = scaled as u32;
    let fraction = scaled - low as f32;
    low + u32::from(fraction > 0.5 || fraction == 0.5 && low & 1 != 0)
}

fn join([r, g, b, a]: [u32; 4]) -> u32 {
    r | (g << 10) | (b << 20) | (a << 30)
}

pub(super) fn pack([r, g, b, a]: [f32; 4]) -> u32 {
    join([unorm(r, 1023), unorm(g, 1023), unorm(b, 1023), unorm(a, 3)])
}

// Resolve UNORM samples with one round to the nearest even integer.
pub(super) fn mean(total: u32, n: u32) -> u32 {
    let low = total / n;
    let twice = 2 * (total % n);
    low + u32::from(twice > n || twice == n && low & 1 != 0)
}

pub(super) fn average(samples: &[u32]) -> u32 {
    let mut sum = [0; 4];
    for &pixel in samples {
        for (dst, value) in sum.iter_mut().zip(rgb10_channels(pixel)) {
            *dst += value;
        }
    }
    join(sum.map(|total| mean(total, samples.len() as u32)))
}

#[cfg(test)]
mod tests {
    use super::super::program::vertex::rgb10_unorm;
    use super::super::subresource::reduce;
    use super::*;

    #[test]
    fn ten_bit_colors_and_two_bit_alpha_round_trip() {
        for r in 0..1024 {
            let rgba = [r, 1023 - r, (r * 53) & 1023, r & 3];
            let pixel = join(rgba);
            assert_eq!(rgb10_channels(pixel), rgba);
            assert_eq!(pack(rgb10_unorm(pixel)), pixel);
        }
        assert_eq!(pack([-1., 0.5, 2., 0.5]), join([0, 512, 1023, 2]));
        assert_eq!(
            pack([f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.]),
            join([0, 1023, 0, 3])
        );
    }

    #[test]
    fn channel_means_keep_high_bits_and_round_ties_independently() {
        for n in [2, 4, 8, 16] {
            let mut samples = [join([1023, 1, 0, 3]); 16];
            samples[..n / 2].fill(join([1022, 2, 1, 0]));
            assert_eq!(average(&samples[..n]), join([1022, 2, 0, 2]));
        }
        let mut row = [0; 2];
        let pixels = core::array::from_fn::<_, 8, _>(|i| join([1 + 4 * i as u32, 1023, 512, 3]));
        reduce([4, 2], &pixels, &mut row, average);
        assert_eq!(
            row.map(rgb10_channels),
            [[11, 1023, 512, 3], [19, 1023, 512, 3]]
        );
        let mut last = [0];
        reduce([2, 1], &row, &mut last, average);
        assert_eq!(rgb10_channels(last[0]), [15, 1023, 512, 3]);
    }
}
