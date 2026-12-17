//! Precompressed S3TC levels retain the exact client bytes for readback.
//! Decode only affected blocks and clip the last row/column to the mip.
use super::*;
use crate::BlockFormat;

fn block_format(format: u32) -> Option<BlockFormat> {
    match format {
        0x83f0 | 0x83f1 | 0x8c4c | 0x8c4d => Some(BlockFormat::Bc1),
        0x83f2 | 0x8c4e => Some(BlockFormat::Bc2),
        0x83f3 | 0x8c4f => Some(BlockFormat::Bc3),
        _ => None,
    }
}

impl Image {
    fn upload(
        &mut self,
        fmt: BlockFormat,
        [x, y]: [usize; 2],
        [w, h]: [usize; 2],
        mut read: impl FnMut(usize, &mut [u8]),
    ) {
        let pitch = self.size[0].div_ceil(4) * fmt.bytes();
        let stride = w.div_ceil(4) * fmt.bytes();
        for row in 0..h.div_ceil(4) {
            let begin = (y / 4 + row) * pitch + x / 4 * fmt.bytes();
            let line = &mut self.blocks[begin..begin + stride];
            read(row * stride, line);
            for (col, bytes) in line.chunks_exact(fmt.bytes()).enumerate() {
                let pixels = fmt.decode(bytes).unwrap();
                for j in 0..4.min(h - row * 4) {
                    let start = (y + row * 4 + j) * self.size[0] + x + col * 4;
                    for i in 0..4.min(w - col * 4) {
                        self.pixels[start + i] = self.format.convert(pixels[j * 4 + i]);
                    }
                }
            }
        }
    }
}

impl Context {
    /// An offset selects subimage replacement. Do not touch client data
    /// until all bounds, byte counts and the destination format are valid.
    pub fn compressed_image(
        &mut self,
        target: u32,
        level: i32,
        format: u32,
        size: [i32; 2],
        border: i32,
        offset: Option<[i32; 2]>,
        bytes: i32,
        read: impl FnMut(usize, &mut [u8]),
    ) {
        if self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
        if !self.outside() {
            return;
        }
        if target != TEXTURE_2D {
            return self.error(INVALID_ENUM);
        }
        let Some(fmt) = block_format(format) else {
            return self.error(if offset.is_some() {
                INVALID_ENUM
            } else {
                INVALID_VALUE
            });
        };
        let n = level as usize;
        if n >= LEVELS || size.iter().any(|&v| v < 0 || v as usize > MAX_SIZE >> n) {
            return self.error(INVALID_VALUE);
        }
        if border != 0 {
            return self.error(INVALID_OPERATION);
        }
        let [w, h] = size.map(|v| v as usize);
        let len = w.div_ceil(4) * h.div_ceil(4) * fmt.bytes();
        if bytes as usize != len {
            return self.error(INVALID_VALUE);
        }
        let levels = &mut self.textures.active_mut().levels;
        if let Some(at) = offset {
            let Some(Some(im)) = levels.get_mut(n) else {
                return self.error(INVALID_OPERATION);
            };
            if im.internal != format as i32 || im.blocks.is_empty() {
                return self.error(INVALID_OPERATION);
            }
            let [x, y] = at.map(|v| v as usize);
            if x > im.size[0] || y > im.size[1] || x + w > im.size[0] || y + h > im.size[1] {
                return self.error(INVALID_VALUE);
            }
            if (x | y) & 3 != 0
                || (w & 3 != 0 && x + w != im.size[0])
                || (h & 3 != 0 && y + h != im.size[1])
            {
                return self.error(INVALID_OPERATION);
            }
            if len != 0 {
                im.upload(fmt, [x, y], [w, h], read)
            }
            return;
        }
        let mut im = Image {
            size: [w, h],
            internal: format as i32,
            format: if matches!(format, 0x83f0 | 0x8c4c) {
                Format::Rgb
            } else {
                Format::Rgba
            },
            pixels: Vec::new(),
            depth: Vec::new(),
            blocks: Vec::new(),
        };
        if im.pixels.try_reserve_exact(w * h).is_err()
            || im.blocks.try_reserve_exact(len).is_err()
            || levels
                .try_reserve((n + 1).saturating_sub(levels.len()))
                .is_err()
        {
            return self.error(OUT_OF_MEMORY);
        }
        if len != 0 {
            im.pixels.resize(w * h, [0; 4]);
            im.blocks.resize(len, 0);
            im.upload(fmt, [0, 0], [w, h], read);
        }
        if n >= levels.len() {
            levels.resize_with(n + 1, || None)
        }
        levels[n] = (len != 0).then_some(im);
    }

    fn queried_level(&mut self, target: u32, level: i32) -> Option<Option<&Image>> {
        if !self.outside() {
            return None;
        }
        if target != TEXTURE_2D {
            self.error(INVALID_ENUM);
            return None;
        }
        if level as usize >= LEVELS {
            self.error(INVALID_VALUE);
            return None;
        }
        Some(self.textures.active().level(level as usize))
    }

    pub fn read_compressed(&mut self, target: u32, level: i32, write: impl FnOnce(&[u8])) {
        let Some(im) = self.queried_level(target, level) else {
            return;
        };
        if let Some(im) = im
            && !im.blocks.is_empty()
        {
            write(&im.blocks);
        } else {
            self.error(INVALID_OPERATION)
        }
    }

    pub fn texture_level(&mut self, target: u32, level: i32, key: u32) -> Option<i32> {
        let im = self.queried_level(target, level)?;
        let bytes = im.map_or(0, |v| v.blocks.len());
        Some(match key {
            0x1000 | 0x1001 => im.map_or(0, |v| v.size[(key - 0x1000) as usize] as i32),
            0x1003 => im.map_or(4, |v| v.internal),
            0x1005 => 0,
            0x884a => im.map_or(0, |v| v.depth_bits() as i32),
            0x8c16 => match im.map_or(0, Image::depth_format) {
                0 => 0,
                0x8cac => 0x1406,
                _ => 0x8c17,
            },
            0x86a1 => i32::from(bytes != 0),
            0x86a0 if bytes != 0 => bytes as i32,
            0x86a0 => {
                self.error(INVALID_OPERATION);
                return None;
            }
            _ => {
                self.error(INVALID_ENUM);
                return None;
            }
        })
    }
}
