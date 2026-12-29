//! Precompressed S3TC and RGTC levels retain the exact client bytes for readback.
//! Decode only affected blocks and clip the last row/column to the mip.
use super::*;
use crate::{BlockFormat, rgtc};

#[derive(Clone, Copy)]
pub(super) enum Compression {
    S3tc(BlockFormat),
    Rgtc { signed: bool, rg: bool },
}

impl Compression {
    pub(super) fn bytes(self) -> usize {
        match self {
            Self::S3tc(f) => f.bytes(),
            Self::Rgtc { rg: false, .. } => 8,
            Self::Rgtc { rg: true, .. } => 16,
        }
    }

    // One whole physical block, even at a partial edge. RGTC stores
    // both decoded halfwords in the same four bytes as an RGBA8 texel.
    fn decode(self, bytes: &[u8], format: Format) -> [[u8; 4]; 16] {
        match self {
            Self::S3tc(f) => f.decode(bytes).unwrap().map(|p| format.convert(p)),
            Self::Rgtc { signed, rg } => {
                let red = if signed { rgtc::bc4_snorm } else { rgtc::bc4 };
                let block = if rg {
                    rgtc::bc5(bytes.try_into().unwrap(), red)
                } else {
                    red(bytes.try_into().unwrap())
                };
                block.map(u32::to_le_bytes)
            }
        }
    }
}

pub(super) fn block_format(format: u32) -> Option<Compression> {
    Some(match format {
        0x83f0 | 0x83f1 | 0x8c4c | 0x8c4d => Compression::S3tc(BlockFormat::Bc1),
        0x83f2 | 0x8c4e => Compression::S3tc(BlockFormat::Bc2),
        0x83f3 | 0x8c4f => Compression::S3tc(BlockFormat::Bc3),
        0x8dbb..=0x8dbe => Compression::Rgtc {
            signed: matches!(format, 0x8dbc | 0x8dbe),
            rg: format >= 0x8dbd,
        },
        _ => return None,
    })
}

pub(super) fn channels(format: u32) -> Format {
    match format {
        0x83f0 | 0x8c4c => Format::Rgb,
        0x8dbb | 0x8dbc => Format::Red,
        0x8dbd | 0x8dbe => Format::Rg,
        _ => Format::Rgba,
    }
}

impl Image {
    pub(super) fn rgtc(&self) -> bool {
        matches!(self.internal, 0x8dbb..=0x8dbe)
    }

    pub(super) fn signed_rgtc(&self) -> bool {
        matches!(self.internal, 0x8dbc | 0x8dbe)
    }

    pub(super) fn upload(
        &mut self,
        fmt: Compression,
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
                let pixels = fmt.decode(bytes, self.format);
                for j in 0..4.min(h - row * 4) {
                    let start = (y + row * 4 + j) * self.size[0] + x + col * 4;
                    for i in 0..4.min(w - col * 4) {
                        self.pixels[start + i] = pixels[j * 4 + i];
                    }
                }
            }
        }
    }
}

/// Byte layout of a rectangular selection from fixed-size compressed blocks.
/// The packed output omits all source blocks outside the selection.
pub struct BlockRows {
    pub start: usize,
    pub stride: usize,
    pub row_bytes: usize,
    pub rows: usize,
}

impl Context {
    pub fn compressed_rows(
        &mut self,
        target: impl Into<Texture>,
        level: i32,
        region: Option<([i32; 3], [i32; 3])>,
    ) -> Option<BlockRows> {
        let Some(im) = self.queried_level(target.into(), level)? else {
            self.error(INVALID_OPERATION);
            return None;
        };
        let Some(fmt) = block_format(im.internal as u32) else {
            self.error(INVALID_OPERATION);
            return None;
        };
        let [width, height] = im.size;
        let ([x, y, z], [w, h, d]) = region.unwrap_or(([0; 3], [width as i32, height as i32, 1]));
        let [x, y, w, h] = [x, y, w, h].map(|n| n as usize);
        // GL 4.6 section 8.11 permits a partial last block only when
        // that axis spans the entire level, including the mip tail.
        if z != 0
            || d != 1
            || x > width
            || y > height
            || w > width - x
            || h > height - y
            || (x | y) & 3 != 0
            || (w & 3 != 0 && w != width)
            || (h & 3 != 0 && h != height)
        {
            self.error(INVALID_VALUE);
            return None;
        }
        let stride = width.div_ceil(4) * fmt.bytes();
        Some(BlockRows {
            start: y / 4 * stride + x / 4 * fmt.bytes(),
            stride,
            row_bytes: w.div_ceil(4) * fmt.bytes(),
            rows: h.div_ceil(4),
        })
    }

    /// An offset selects subimage replacement. Do not touch client data
    /// until all bounds, byte counts and the destination format are valid.
    pub fn compressed_image(
        &mut self,
        target: impl Into<Texture>,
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
        let Some(slot) = self.texture_slot(target.into(), Some(TEXTURE_2D)) else {
            return;
        };
        if offset.is_none() && self.textures.object(slot).immutable {
            return self.error(INVALID_OPERATION);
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
        let levels = &mut self.textures.edit(slot).levels;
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
        let mut im = Image::empty([w, h], channels(format), format as i32);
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

    pub fn read_compressed(
        &mut self,
        target: impl Into<Texture>,
        level: i32,
        write: impl FnOnce(&[u8]),
    ) {
        let Some(im) = self.queried_level(target.into(), level) else {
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

    pub fn texture_level(
        &mut self,
        target: impl Into<Texture>,
        level: i32,
        key: u32,
    ) -> Option<i32> {
        let slot = self.texture_slot(target.into(), None)?;
        if level as usize >= LEVELS
            || (matches!(slot.target, TEXTURE_2D_MULTISAMPLE | TEXTURE_RECTANGLE) && level != 0)
        {
            self.error(INVALID_VALUE);
            return None;
        }
        if slot.target == TEXTURE_BUFFER {
            return self.buffer_texture_level(slot.index, level, key);
        }
        let im = self.textures.object(slot).level(level as usize);
        let bytes = im.map_or(0, |v| v.blocks.len());
        Some(match key {
            0x1000 | 0x1001 => im.map_or(0, |v| v.size[(key - 0x1000) as usize] as i32),
            0x1003 => im.map_or(4, |v| v.internal),
            0x1005 => 0,
            0x9106 => im.map_or(0, |v| v.samples as i32),
            0x9107 => i32::from(im.is_none_or(|v| v.fixed_locations)),
            0x805c..=0x805f | 0x8c10..=0x8c13
                if im
                    .is_none_or(|v| v.color_channels() != 0 || v.depth_bits() != 0 || v.rgtc()) =>
            {
                // Compressed channels are queryable without making
                // the texture a renderable color attachment.
                let channels = im.map_or(0, |v| v.stored_channels());
                if key & 3 >= channels {
                    0
                } else if key < 0x8c10 {
                    8
                } else if im.is_some_and(Image::signed_rgtc) {
                    0x8f9c // GL_SIGNED_NORMALIZED
                } else {
                    0x8c17 // GL_UNSIGNED_NORMALIZED
                }
            }
            0x88f1 => im.map_or(0, |v| v.stencil_bits() as i32),
            0x884a => im.map_or(0, |v| v.depth_bits() as i32),
            0x8c16 => match im.map_or(0, Image::depth_format) {
                0 => 0,
                0x8cac | 0x8cad => 0x1406,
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
