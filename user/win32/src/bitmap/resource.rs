//! Original-size RT_BITMAP resources for the 32-bit display surface.
use super::{Image, Handle, access, error};
use deados_bindings::BitmapInfoHeader as Header;

pub(crate) fn resource_bitmap(bytes: &[u8]) -> Handle {
    match decode(bytes) {
        Ok(image) => access(|t| t.add(image)),
        Err(code) => error(code),
    }
}

fn decode(bytes: &[u8]) -> Result<Image, u32> {
    let bad = 13u32;
    let (header, bytes) = bytes.split_at_checked(size_of::<Header>()).ok_or(bad)?;
    let h = unsafe { header.as_ptr().cast::<Header>().read_unaligned() };
    if h.size != 40
        || h.planes != 1
        || !matches!((h.compression, h.bit_count), (0, 8 | 24 | 32) | (1, 8))
    {
        return Err(50);
    }
    let count = match (h.colors_used, h.bit_count) {
        (0, 8) => 256,
        (n, 8) if n > 256 => return Err(bad),
        (n, _) => n as usize,
    };
    let (palette, bytes) = bytes
        .split_at_checked(count.checked_mul(4).ok_or(bad)?)
        .ok_or(bad)?;
    let color = |i: u8| -> Result<u32, u32> {
        let at = i as usize * 4;
        let rgb = palette.get(at..at + 3).ok_or(bad)?;
        Ok(u32::from_le_bytes([rgb[0], rgb[1], rgb[2], 0]))
    };
    let mut image = Image::new(
        h.width,
        h.height.checked_abs().ok_or(bad)?,
        32,
        h.height < 0,
        false,
        &[],
    )?;
    if h.compression == 1 {
        if h.height < 0 {
            return Err(bad);
        }
        let runs = bytes.get(..h.size_image as usize).ok_or(bad)?;
        rle8(&mut image, runs, color).ok_or(bad)?;
    } else {
        let pixel = h.bit_count as usize / 8;
        let stride = (image.width * pixel).next_multiple_of(4);
        let rows = bytes.get(..stride * image.height).ok_or(bad)?;
        for (src, dst) in rows
            .chunks_exact(stride)
            .zip(image.data.chunks_exact_mut(image.width))
        {
            for (p, d) in src.chunks_exact(pixel).zip(dst) {
                *d = if pixel == 1 {
                    color(p[0])?
                } else {
                    u32::from_le_bytes([p[0], p[1], p[2], 0])
                };
            }
        }
    }
    Ok(image)
}

// RLE8 uses bottom-up scan lines. Escapes may move the cursor, but runs
// (including word-padded literal runs) must stay within a single scan line.
fn rle8(image: &mut Image, mut input: &[u8], color: impl Fn(u8) -> Result<u32, u32>) -> Option<()> {
    let (mut x, mut y) = (0usize, 0usize);
    loop {
        let (&[count, value], rest) = input.split_first_chunk::<2>()?;
        input = rest;
        match (count, value) {
            (0, 0) => {
                x = 0;
                y += 1;
            }
            (0, 1) => return Some(()),
            (0, 2) => {
                let (&[dx, dy], rest) = input.split_first_chunk::<2>()?;
                input = rest;
                x += dx as usize;
                y += dy as usize;
            }
            _ => {
                let len = if count == 0 { value } else { count } as usize;
                if y >= image.height || x + len > image.width {
                    return None;
                }
                let start = y * image.width + x;
                let dst = &mut image.data[start..start + len];
                if count == 0 {
                    let (indices, rest) = input.split_at_checked(len.next_multiple_of(2))?;
                    input = rest;
                    for (d, i) in dst.iter_mut().zip(indices) {
                        *d = color(*i).ok()?;
                    }
                } else {
                    dst.fill(color(value).ok()?);
                }
                x += len;
            }
        }
        if x > image.width || y > image.height {
            return None;
        }
    }
}
