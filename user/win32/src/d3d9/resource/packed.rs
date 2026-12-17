//! Packed D3DFORMAT textures retain the original words for LockRect and
//! expand only modified rows to the common BGRA sampler representation.
use super::*;

fn expand(format: u32, word: u16) -> u32 {
    let v = u32::from(word);
    let five = |c: u32| ((c & 31) << 3) | ((c & 31) >> 2);
    match format {
        FMT_R5G6B5 => {
            let g = (v >> 5) & 63;
            0xff000000 | (five(v >> 11) << 16) | (((g << 2) | (g >> 4)) << 8) | five(v)
        }
        FMT_A4R4G4B4 => {
            let byte = |shift: u32| ((v >> shift) & 15) * 17;
            (byte(12) << 24) | (byte(8) << 16) | (byte(4) << 8) | byte(0)
        }
        FMT_A1R5G5B5 | FMT_X1R5G5B5 => {
            let alpha = if format == FMT_X1R5G5B5 || v & 0x8000 != 0 {
                0xff000000
            } else {
                0
            };
            alpha | (five(v >> 10) << 16) | (five(v >> 5) << 8) | five(v)
        }
        _ => unreachable!(),
    }
}

impl Image {
    pub(super) fn packed(
        width: u32,
        height: u32,
        format: u32,
        lockable: bool,
    ) -> Result<Self, i32> {
        let mut image = Self::storage(width, height, format)?;
        image.pixels.fill(expand(format, 0));
        if lockable {
            let bytes = image.pixels.len() * 2;
            image.blocks.try_reserve_exact(bytes).map_err(|_| MEMORY)?;
            image.blocks.resize(bytes, 0);
        }
        Ok(image)
    }

    pub(super) fn decode_packed(&mut self, [left, top, right, bottom]: [u32; 4]) {
        for y in top..bottom {
            let start = (y * self.width + left) as usize;
            let end = (y * self.width + right) as usize;
            for (pixel, bytes) in self.pixels[start..end]
                .iter_mut()
                .zip(self.blocks[start * 2..end * 2].chunks_exact(2))
            {
                *pixel = expand(self.format, u16::from_le_bytes([bytes[0], bytes[1]]));
            }
        }
    }
}
