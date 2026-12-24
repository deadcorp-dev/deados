//! A8 and R8 store four little-endian samples per word. D16, R16 and R8G8 store two.
//! Scanlines can share a word. Subresources and volume planes start on whole words.
//! RGB10A2 uses the same component layout as vertex attributes.
use super::program::vertex::rgb10_channels;
use super::unorm::MAX16;
pub(super) use crate::dxgi::unorm;

#[inline]
pub(crate) fn read8(words: &[u32], index: usize) -> u32 {
    (words[index / 4] >> ((index & 3) * 8)) & 255
}

#[inline]
pub(crate) fn write8(words: &mut [u32], index: usize, value: u8) {
    let shift = (index & 3) * 8;
    let word = &mut words[index / 4];
    *word = (*word & !(255 << shift)) | (u32::from(value) << shift);
}

pub(crate) fn clear8(words: &mut [u32], count: usize, value: u8) {
    words[..count / 4].fill(u32::from_le_bytes([value; 4]));
    for i in count / 4 * 4..count {
        write8(words, i, value);
    }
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

// The frame sampler consumes expanded RGBA8 and the target transport
// returns BGRA8. Keep row and mip padding out of both conversions.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Color8 {
    Red,
    Rg,
    Alpha,
    Rgba,
    Bgra,
}

impl Color8 {
    pub(crate) fn bytes(self) -> usize {
        match self {
            Self::Red | Self::Alpha => 1,
            Self::Rg => 2,
            Self::Rgba | Self::Bgra => 4,
        }
    }

    pub(crate) fn mask(self) -> u8 {
        match self {
            Self::Red => 1,
            Self::Rg => 3,
            Self::Alpha => 8,
            Self::Rgba | Self::Bgra => 15,
        }
    }

    pub(crate) fn channels(self, [r, g, b, a]: [u8; 4]) -> [u8; 4] {
        match self {
            Self::Red => [r, 0, 0, 255],
            Self::Rg => [r, g, 0, 255],
            Self::Alpha => [0, 0, 0, a],
            Self::Rgba | Self::Bgra => [r, g, b, a],
        }
    }

    pub(crate) fn texels(self, words: &[u32], count: usize) -> impl Iterator<Item = [u8; 4]> {
        (0..count).map(move |i| match self {
            Self::Red => [read8(words, i) as u8, 0, 0, 255],
            Self::Alpha => [0, 0, 0, read8(words, i) as u8],
            Self::Rg => {
                let [r, g] = (read16(words, i) as u16).to_le_bytes();
                [r, g, 0, 255]
            }
            Self::Rgba => words[i].to_le_bytes(),
            Self::Bgra => {
                let [b, g, r, a] = words[i].to_le_bytes();
                [r, g, b, a]
            }
        })
    }

    pub(crate) fn store_bgra(self, words: &mut [u32], color: &[u32]) {
        if self == Self::Bgra {
            words.copy_from_slice(color);
            return;
        }
        for (i, &pixel) in color.iter().enumerate() {
            let [b, g, r, a] = pixel.to_le_bytes();
            match self {
                Self::Red => write8(words, i, r),
                Self::Alpha => write8(words, i, a),
                Self::Rg => write16(words, i, u16::from_le_bytes([r, g])),
                Self::Rgba => words[i] = u32::from_le_bytes([r, g, b, a]),
                Self::Bgra => unreachable!(),
            }
        }
    }
}

fn join([r, g, b, a]: [u32; 4]) -> u32 {
    r | (g << 10) | (b << 20) | (a << 30)
}

pub(super) fn pack([r, g, b, a]: [f32; 4]) -> u32 {
    join([unorm(r, 1023), unorm(g, 1023), unorm(b, 1023), unorm(a, 3)])
}

pub(super) fn average(samples: &[u32]) -> u32 {
    let mut sum = [0; 4];
    for &pixel in samples {
        for (dst, value) in sum.iter_mut().zip(rgb10_channels(pixel)) {
            *dst += value;
        }
    }
    join(sum.map(|total| super::unorm::mean(total, samples.len() as u32)))
}

#[cfg(test)]
mod tests {
    use super::super::program::vertex::rgb10_unorm;
    use super::super::subresource::reduce;
    use super::*;

    #[test]
    fn frame_channels_round_trip_across_packed_rows_and_partial_words() {
        for (format, bytes, mask) in [
            (Color8::Red, 1, 1),
            (Color8::Rg, 2, 3),
            (Color8::Alpha, 1, 8),
            (Color8::Rgba, 4, 15),
            (Color8::Bgra, 4, 15),
        ] {
            assert_eq!(format.bytes(), bytes);
            assert_eq!(format.mask(), mask);
            for count in 1..=15 {
                let mut packed = [0xcccc_cccc; 16];
                let bgra: [u32; 15] = core::array::from_fn(|i| {
                    let x = i as u8;
                    u32::from_le_bytes([100 + x, 83 - x, 7 * x, 250 - x])
                });
                let n = (count * bytes).div_ceil(4);
                format.store_bgra(&mut packed[..n], &bgra[..count]);
                for (i, actual) in format.texels(&packed[..n], count).enumerate() {
                    let [b, g, r, a] = bgra[i].to_le_bytes();
                    let expected = [
                        if mask & 1 == 0 { 0 } else { r },
                        if mask & 2 == 0 { 0 } else { g },
                        if mask & 4 == 0 { 0 } else { b },
                        if mask & 8 == 0 { 255 } else { a },
                    ];
                    assert_eq!(actual, expected);
                    assert_eq!(format.channels([r, g, b, a]), expected);
                }
                for i in count * bytes..packed.len() * 4 {
                    assert_eq!(read8(&packed, i), 0xcc);
                }
            }
        }
    }

    #[test]
    fn r8_scanlines_share_words_without_touching_neighbors_or_padding() {
        for count in 12..=16 {
            let mut words = [0xdead_beef; 5];
            clear8(&mut words, count, 0x42);
            write8(&mut words, 4, 0x31);
            write8(&mut words, 5, 0x72);
            assert_eq!(words[1], 0x4242_7231);
            for i in 0..20 {
                let expected = match i {
                    4 => 0x31,
                    5 => 0x72,
                    _ if i < count => 0x42,
                    _ => [0xef, 0xbe, 0xad, 0xde][i % 4],
                };
                assert_eq!(read8(&words, i), expected);
            }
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
