//! Filter the selected chain of a Texture3D shader view. Each mip has
//! independently shrinking W planes, including after X and Y reach one.
use super::*;
use program::vertex::half;

pub(super) fn generate(t: TextureDesc, depth: u32, pixels: &mut [u32]) {
    for level in 1..t.mips {
        let from = t.level(level - 1);
        let to = t.level(level);
        let planes = (depth >> (level - 1)).max(1) as usize;
        let start = t.volume_offset_words(level - 1, depth);
        let (before, after) = pixels.split_at_mut(t.volume_offset_words(level, depth));
        let src = &before[start..];
        let size = [from.width as usize, from.height as usize];
        for z in 0..(planes / 2).max(1) {
            let front = &src[2 * z * from.words()..][..from.words()];
            let back = &src[(2 * z + 1).min(planes - 1) * from.words()..][..from.words()];
            let dst = &mut after[z * to.words()..][..to.words()];
            subresource::mip_taps(size, |i, taps| {
                filter(t.format, front, back, dst, i, taps);
            });
        }
    }
}

// Average all eight samples before quantizing. Rounding each plane
// separately would lose precision, particularly for packed UNORM.
fn filter(format: u32, a: &[u32], b: &[u32], dst: &mut [u32], i: usize, taps: [usize; 4]) {
    let samples = |read: fn(&[u32], usize) -> u32| {
        core::array::from_fn::<_, 8, _>(|j| read(if j < 4 { a } else { b }, taps[j % 4]))
    };
    if let Some(view) = Rgba16::view(format) {
        let values = core::array::from_fn::<_, 8, _>(|j| {
            let plane = if j < 4 { a } else { b };
            plane.as_chunks::<2>().0[taps[j % 4]]
        });
        dst.as_chunks_mut::<2>().0[i] = view.average(&values);
    } else if matches!(format, A8_UNORM | R8_UNORM) {
        let sum = samples(packed::read8).into_iter().sum();
        packed::write8(dst, i, unorm::mean(sum, 8) as u8);
    } else if two_byte_color(format) {
        let values = samples(packed::read16);
        let result = match format {
            R16_FLOAT => {
                let sum: f32 = values.into_iter().map(|v| half(v as u16)).sum();
                float::half_bits(sum * 0.125)
            }
            R16_UNORM => unorm::mean(values.into_iter().sum(), 8) as u16,
            _ => multisample::average(&values, format) as u16,
        };
        packed::write16(dst, i, result);
    } else {
        dst[i] = multisample::average(&samples(|p, at| p[at]), format);
    }
}
