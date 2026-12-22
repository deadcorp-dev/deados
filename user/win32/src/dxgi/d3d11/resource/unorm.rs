//! Normalized fixed-point color and depth arithmetic.
use super::packed::{read8, read16, write8, write16};

pub(crate) const MAX16: u32 = u16::MAX as u32;
pub(crate) const MAX24: u32 = 0x00ff_ffff;

// D3D11.3 section 19.5.9 requires UNORM16 precision through filtering.
// Expand each endpoint exactly before interpolating. Each decoded word
// holds the red code in its low half and zero in its green half.
pub(super) fn bc4(bytes: [u8; 8]) -> [u32; 16] {
    let a = u32::from(bytes[0]) * 257;
    let b = u32::from(bytes[1]) * 257;
    let mut table = [a, b, 0, 0, 0, 0, 0, MAX16];
    let d = if a > b { 7 } else { 5 };
    for i in 1..d {
        table[1 + i as usize] = ((d - i) * a + i * b + d / 2) / d;
    }
    select_bc4(bytes, table)
}

fn select_bc4(bytes: [u8; 8], table: [u32; 8]) -> [u32; 16] {
    let indices = u64::from_le_bytes(bytes) >> 16;
    core::array::from_fn(|i| table[((indices >> (3 * i)) & 7) as usize])
}

// Signed BC endpoints have denominator 127. Both interpolation divisors
// (5 and 7) divide 35, so each exact numerator fits in a signed halfword.
const BC_SCALE: i32 = 35;
const BC_ONE: i32 = 127 * BC_SCALE;

pub(super) fn bc4_snorm(bytes: [u8; 8]) -> [u32; 16] {
    let x = bytes[0] as i8;
    let y = bytes[1] as i8;
    // Compare the signed codes before mapping both -128 and -127 to -1.
    let d = if x > y { 7 } else { 5 };
    let a = i32::from(x.max(-127)) * BC_SCALE;
    let b = i32::from(y.max(-127)) * BC_SCALE;
    let mut table = [a, b, 0, 0, 0, 0, -BC_ONE, BC_ONE];
    for i in 1..d {
        table[1 + i as usize] = ((d - i) * a + i * b) / d;
    }
    select_bc4(bytes, table.map(|n| n as u16 as u32))
}

pub(crate) fn unpack_bc_snorm(pixel: u32) -> [f32; 4] {
    let component = |n: u32| f32::from(n as i16) / BC_ONE as f32;
    [component(pixel), component(pixel >> 16), 0., 1.]
}

// BC5 stores two independent BC4 blocks, red first. Keep both 16-bit
// codes in one word so decoded mip offsets stay identical to BC4.
pub(super) fn bc5(bytes: [u8; 16], decode: impl Fn([u8; 8]) -> [u32; 16]) -> [u32; 16] {
    let (channels, _) = bytes.as_chunks::<8>();
    let red = decode(channels[0]);
    let green = decode(channels[1]);
    core::array::from_fn(|i| pair(red[i], green[i]))
}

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

fn pair(r: u32, g: u32) -> u32 {
    r | (g << 16)
}

pub(super) fn pack_rg16(red: f32, green: f32) -> u32 {
    pair(quantize(red, MAX16), quantize(green, MAX16))
}

pub(crate) fn unpack_rg16(pixel: u32) -> [f32; 4] {
    [
        (pixel & MAX16) as f32 / MAX16 as f32,
        (pixel >> 16) as f32 / MAX16 as f32,
        0.,
        1.,
    ]
}

pub(super) fn average_rg16(samples: &[u32]) -> u32 {
    let (mut red, mut green) = (0, 0);
    for &pixel in samples {
        red += pixel & MAX16;
        green += pixel >> 16;
    }
    let n = samples.len() as u32;
    pair(mean(red, n), mean(green, n))
}

fn join([r, g, b, a]: [u32; 4]) -> [u32; 2] {
    [pair(r, g), pair(b, a)]
}

fn codes([rg, ba]: [u32; 2]) -> [u32; 4] {
    [rg & MAX16, rg >> 16, ba & MAX16, ba >> 16]
}

pub(super) fn pack_rgba16(color: [f32; 4]) -> [u32; 2] {
    join(color.map(|v| quantize(v, MAX16)))
}

pub(super) fn unpack_rgba16(pixel: [u32; 2]) -> [f32; 4] {
    codes(pixel).map(|v| v as f32 / MAX16 as f32)
}

pub(super) fn average_rgba16(samples: &[[u32; 2]]) -> [u32; 2] {
    // At most 16 samples contribute. Separate sums avoid carries between
    // adjacent channels and keep ties exact until the final division.
    let mut sum = [0; 4];
    for &pixel in samples {
        for (total, code) in sum.iter_mut().zip(codes(pixel)) {
            *total += code;
        }
    }
    join(sum.map(|total| mean(total, samples.len() as u32)))
}

pub(super) fn pack_a8([_, _, _, alpha]: [f32; 4]) -> u32 {
    quantize(alpha, 255)
}

pub(crate) fn unpack_a8(alpha: u8) -> [f32; 4] {
    [0., 0., 0., f32::from(alpha) / 255.]
}

pub(super) fn pack_rg8(red: f32, green: f32) -> u32 {
    quantize(red, 255) | (quantize(green, 255) << 8)
}

pub(crate) fn unpack_rg8(pixel: u32) -> [f32; 4] {
    [
        (pixel & 255) as f32 / 255.,
        (pixel >> 8) as f32 / 255.,
        0.,
        1.,
    ]
}

// A8, R8 and R8G8 pack consecutive channels into bytes. Average one channel
// at a time so carries and rounding cannot cross the component boundary.
pub(super) fn reduce8<const CHANNELS: usize>(size: [usize; 2], src: &[u32], dst: &mut [u32]) {
    super::subresource::mip_taps(size, |i, taps| {
        for channel in 0..CHANNELS {
            let sum = taps
                .into_iter()
                .map(|at| read8(src, at * CHANNELS + channel))
                .sum();
            write8(dst, i * CHANNELS + channel, mean(sum, 4) as u8);
        }
    });
}

pub(super) fn resolve8<const CHANNELS: usize>(
    src: &[u32],
    dst: &mut [u32],
    samples: usize,
    pixels: usize,
) {
    // At 2x MSAA an A8 or R8 word contains two pixels. For an odd pixel count
    // its high half is padding and must not generate a destination byte.
    for i in 0..pixels {
        for channel in 0..CHANNELS {
            let sum = (0..samples)
                .map(|s| read8(src, (i * samples + s) * CHANNELS + channel))
                .sum();
            write8(dst, i * CHANNELS + channel, mean(sum, samples as u32) as u8);
        }
    }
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
    use super::super::subresource::{reduce, resolve};
    use super::*;

    #[test]
    fn signed_blocks_preserve_endpoints_and_independent_interpolation() {
        let block = bc5(
            [
                127, 128, 0x88, 0xc6, 0xfa, 0x77, 0x39, 0x05, 129, 63, 0x77, 0x39, 0x05, 0x88,
                0xc6, 0xfa,
            ],
            bc4_snorm,
        );
        let red = [
            1.,
            -1.,
            5. / 7.,
            3. / 7.,
            1. / 7.,
            -1. / 7.,
            -3. / 7.,
            -5. / 7.,
        ];
        let green = [127., -127., 25., -13., -51., -89., 63., -127.];
        for (i, pixel) in block.into_iter().enumerate() {
            let j = i.min(15 - i);
            assert_eq!(unpack_bc_snorm(pixel), [red[j], green[j] / 127., 0., 1.]);
        }
        for byte in 0..=255 {
            let block = bc4_snorm([byte, byte, 0x88, 0xc6, 0xfa, 0, 0, 0]);
            let value = f32::from((byte as i8).max(-127)) / 127.;
            for &pixel in &block[..6] {
                assert_eq!(unpack_bc_snorm(pixel), [value, 0., 0., 1.]);
            }
            assert_eq!(unpack_bc_snorm(block[6])[0], -1.);
            assert_eq!(unpack_bc_snorm(block[7])[0], 1.);
        }
    }

    #[test]
    fn bc5_uses_independent_palettes_and_selectors() {
        let block = bc5(
            [
                255, 0, 0x88, 0xc6, 0xfa, 0x77, 0x39, 0x05, 10, 254, 0x77, 0x39, 0x05, 0x88, 0xc6,
                0xfa,
            ],
            bc4,
        );
        let red = [65535, 0, 56173, 46811, 37449, 28086, 18724, 9362];
        let green = [65535, 0, 52736, 40195, 27653, 15112, 65278, 2570];
        for (i, pixel) in block.into_iter().enumerate() {
            let j = i.min(15 - i);
            assert_eq!(pixel & MAX16, red[j]);
            assert_eq!(pixel >> 16, green[j]);
        }
    }

    #[test]
    fn bc4_decodes_all_selectors_before_filtering() {
        for (a, b, codes) in [
            (255, 0, [65535, 0, 56173, 46811, 37449, 28086, 18724, 9362]),
            (10, 254, [2570, 65278, 15112, 27653, 40195, 52736, 0, 65535]),
            (77, 77, [19789, 19789, 19789, 19789, 19789, 19789, 0, 65535]),
        ] {
            let block = bc4([a, b, 0x88, 0xc6, 0xfa, 0x77, 0x39, 0x05]);
            assert_eq!(block[..8], codes);
            for i in 0..8 {
                let red = codes[i] as f32 / MAX16 as f32;
                assert_eq!(unpack_rg16(block[15 - i]), [red, 0., 0., 1.]);
            }
        }
    }

    #[test]
    fn a8_round_trips_every_code_in_alpha_and_ignores_rgb() {
        assert_eq!(unpack_a8(0), [0.; 4]);
        assert_eq!(unpack_a8(255), [0., 0., 0., 1.]);
        for code in 0..=u8::MAX {
            let [r, g, b, a] = unpack_a8(code);
            assert_eq!([r, g, b], [0.; 3]);
            assert_eq!(pack_a8([1. - a, 0.25, 0.5, a]), u32::from(code));
        }
        assert_eq!(pack_a8([1., 1., 1., -1.]), 0);
        assert_eq!(pack_a8([0., 0., 0., 0.5]), 128);
        assert_eq!(pack_a8([0., 0., 0., 2.]), 255);
    }

    #[test]
    fn rg8_round_trips_every_pair_and_supplies_missing_components() {
        assert_eq!(pack_rg8(0.5, 0.25), 0x4080);
        assert_eq!(pack_rg8(-1., 2.), 0xff00);
        assert_eq!(unpack_rg8(0x00ff), [1., 0., 0., 1.]);
        for pixel in 0..=MAX16 {
            let [r, g, ..] = unpack_rg8(pixel);
            assert_eq!(pack_rg8(r, g), pixel);
        }
    }

    #[test]
    fn rg8_mips_preserve_opposing_gradients_and_tail_padding() {
        let mut src = [0; 4];
        for i in 0..8 {
            let (x, y) = ((i % 4) as u16, (i / 4) as u16);
            let red = 31 + 10 * x + 36 * y;
            let green = 128 - 20 * x + 24 * y;
            write16(&mut src, i, red | (green << 8));
        }
        let mut row = [0];
        reduce8::<2>([4, 2], &src, &mut row);
        assert_eq!(row[0].to_le_bytes(), [54, 130, 74, 90]);
        for size in [[1, 2], [2, 1]] {
            let mut last = [0xabcd_ffff];
            reduce8::<2>(size, &row, &mut last);
            assert_eq!(last[0].to_le_bytes(), [64, 110, 0xcd, 0xab]);
        }
        for size in [[1, 2], [2, 1]] {
            let mut dst = [0];
            reduce8::<2>(size, &[0x0201_0100], &mut dst);
            assert_eq!(dst[0], 0x0200);
        }
    }

    #[test]
    fn rg8_resolve_rounds_each_channel_without_carries_between_bytes() {
        for n in [2, 4, 8, 16] {
            let mut src = [u32::MAX; 24];
            for i in 0..n {
                let high = u16::from(i >= n / 2);
                write16(&mut src, n + i, 0x0100 + high * 0x0101);
                write16(&mut src, 2 * n + i, 0x01ff);
            }
            let mut dst = [0xdead_beef; 2];
            resolve8::<2>(&src[..3 * n / 2], &mut dst, n, 3);
            assert_eq!(dst, [0x0200_ffff, 0xdead_01ff]);
        }
    }

    #[test]
    fn r8_mips_preserve_subword_tails_and_round_ties_to_even() {
        let src = [0x3d33_291f, 0x6157_4d43];
        let mut row = [0xabcd_ffff];
        reduce8::<1>([4, 2], &src, &mut row);
        assert_eq!(row[0], 0xabcd_4a36);
        for size in [[1, 2], [2, 1]] {
            let mut last = [0x1234_5678];
            reduce8::<1>(size, &row, &mut last);
            assert_eq!(last[0], 0x1234_5640);
        }
        for size in [[1, 4], [4, 1]] {
            reduce8::<1>(size, &[0x0201_0100], &mut row);
            assert_eq!(row[0], 0xabcd_0200);
        }
    }

    #[test]
    fn r8_resolve_stops_at_the_last_pixel_even_with_two_samples() {
        for n in [2, 4, 8, 16] {
            let mut src = [u32::MAX; 12];
            for i in 0..n {
                let high = u8::from(i >= n / 2);
                write8(&mut src, n + i, high);
                write8(&mut src, 2 * n + i, 1 + high);
            }
            let mut dst = [0xdead_beef];
            resolve8::<1>(&src[..(3 * n).div_ceil(4)], &mut dst, n, 3);
            assert_eq!(dst[0], 0xde02_00ff);
        }
    }

    #[test]
    fn rg16_round_trips_every_code_and_supplies_missing_components() {
        assert_eq!(pack_rg16(0.5, 0.25), 0x4000_8000);
        assert_eq!(pack_rg16(-1., 2.), 0xffff_0000);
        assert_eq!(unpack_rg16(MAX16), [1., 0., 0., 1.]);
        for code in 0..=MAX16 {
            let pixel = pair(code, MAX16 - code);
            let [r, g, ..] = unpack_rg16(pixel);
            assert_eq!(pack_rg16(r, g), pixel);
        }
    }

    #[test]
    fn rg16_mips_keep_independent_gradients_through_both_tails() {
        let src: [_; 8] = core::array::from_fn(|i| {
            let (x, y) = (i as u32 % 4, i as u32 / 4);
            pair(1005 + 10 * x + 12 * y, 30004 - 20 * x + 24 * y)
        });
        let mut row = [0; 2];
        reduce([4, 2], &src, &mut row, average_rg16);
        assert_eq!(row, [pair(1016, 30006), pair(1036, 29966)]);
        for size in [[1, 2], [2, 1]] {
            let mut last = [0];
            reduce(size, &row, &mut last, average_rg16);
            assert_eq!(last[0], pair(1026, 29986));
        }
    }

    #[test]
    fn rg16_resolve_rounds_each_tie_without_cross_channel_carries() {
        for n in [2, 4, 8, 16] {
            let mut src = [u32::MAX; 48];
            src[n..n + n / 2].fill(pair(0, 1));
            src[n + n / 2..2 * n].fill(pair(1, 2));
            src[2 * n..3 * n].fill(pair(MAX16, 1));
            let mut dst = [0xdead_beef; 4];
            resolve(&src[..3 * n], &mut dst, n, average_rg16);
            assert_eq!(dst, [u32::MAX, pair(0, 2), pair(MAX16, 1), 0xdead_beef]);
        }
    }

    #[test]
    fn rgba16_round_trips_every_code_in_each_channel() {
        assert_eq!(
            pack_rgba16([0.5, 2., -1., 0.25]),
            [0xffff_8000, 0x4000_0000]
        );
        assert_eq!(unpack_rgba16([MAX16, MAX16 << 16]), [1., 0., 0., 1.]);
        for value in 0..=MAX16 {
            let pixel = join([value, MAX16 - value, value ^ 0x5555, value ^ 0xaaaa]);
            assert_eq!(pack_rgba16(unpack_rgba16(pixel)), pixel);
        }
    }

    #[test]
    fn rgba16_mips_keep_different_gradients_in_both_words() {
        let src: [_; 8] = core::array::from_fn(|i| {
            let (x, y) = (i as u32 % 4, i as u32 / 4);
            join([
                1005 + 10 * x + 12 * y,
                30004 - 20 * x + 24 * y,
                58009 + 30 * x - 12 * y,
                32768,
            ])
        });
        let mut row = [[0; 2]; 2];
        reduce([4, 2], &src, &mut row, average_rgba16);
        assert_eq!(
            row.map(codes),
            [[1016, 30006, 58018, 32768], [1036, 29966, 58078, 32768]]
        );
        for size in [[1, 2], [2, 1]] {
            let mut last = [[0; 2]];
            reduce(size, &row, &mut last, average_rgba16);
            assert_eq!(codes(last[0]), [1026, 29986, 58048, 32768]);
        }
    }

    #[test]
    fn rgba16_resolve_rounds_each_tie_without_cross_channel_carries() {
        for n in [2, 4, 8, 16] {
            let mut src = [[u32::MAX; 2]; 48];
            src[n..n + n / 2].fill(join([0, 1, 65533, 65534]));
            src[n + n / 2..2 * n].fill(join([1, 2, 65534, 65535]));
            src[2 * n..3 * n].fill([0x0001_ffff, 0xffff_0001]);
            let mut dst = [[0xdead_beef; 2]; 4];
            resolve(&src[..3 * n], &mut dst, n, average_rgba16);
            assert_eq!(dst[0], [u32::MAX; 2]);
            assert_eq!(codes(dst[1]), [0, 2, 65534, 65534]);
            assert_eq!(dst[2], [0x0001_ffff, 0xffff_0001]);
            assert_eq!(dst[3], [0xdead_beef; 2]);
        }
    }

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
