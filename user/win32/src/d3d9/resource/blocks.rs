//! Lockable levels own their original block bytes. Sampleable levels
//! own BGRA pixels for the same CPU and Gen6 paths as uncompressed input.
//! Only managed and dynamic textures need both representations.
use super::*;
use deados_softgl::BlockFormat;

pub(super) fn pitch(width: u32, fmt: BlockFormat) -> usize {
    width.div_ceil(4) as usize * fmt.bytes()
}

fn lengths(w: u32, h: u32, fmt: BlockFormat, pool: u32, lockable: bool) -> (usize, usize) {
    let pixels = if charged(pool) {
        w as usize * h as usize
    } else {
        0
    };
    let bytes = if lockable {
        pitch(w, fmt) * h.div_ceil(4) as usize
    } else {
        0
    };
    (pixels, bytes)
}

impl Image {
    pub(super) fn texture_bytes(w: u32, h: u32, format: u32, pool: u32, lockable: bool) -> usize {
        if packed_color(format) {
            w as usize * h as usize * if lockable { 6 } else { 4 }
        } else if let Some(fmt) = compression(format) {
            let (pixels, bytes) = lengths(w, h, fmt, pool, lockable);
            pixels * 4 + bytes
        } else {
            w as usize * h as usize * 4
        }
    }

    pub(super) fn texture(
        width: u32,
        height: u32,
        format: u32,
        pool: u32,
        lockable: bool,
    ) -> Result<Self, i32> {
        if packed_color(format) {
            return Self::packed(width, height, format, lockable);
        }
        let Some(fmt) = compression(format) else {
            return Self::new(width, height, format);
        };
        if !(1..=MAX_EXTENT).contains(&width) || !(1..=MAX_EXTENT).contains(&height) {
            return Err(INVALID);
        }
        let (pixels, bytes) = lengths(width, height, fmt, pool, lockable);
        let mut image = Self {
            width,
            height,
            format,
            ..Self::empty()
        };
        image.blocks.try_reserve_exact(bytes).map_err(|_| MEMORY)?;
        image.blocks.resize(bytes, 0);
        image.pixels.try_reserve_exact(pixels).map_err(|_| MEMORY)?;
        // A zero BC1 block selects the opaque black endpoint.
        image.pixels.resize(
            pixels,
            if fmt == BlockFormat::Bc1 {
                0xff000000
            } else {
                0
            },
        );
        Ok(image)
    }

    pub(super) fn block_aligned(&self, [l, t, r, b]: [u32; 4]) -> bool {
        (l | t) & 3 == 0 && (r == self.width || r & 3 == 0) && (b == self.height || b & 3 == 0)
    }

    pub(super) fn decode_written(&mut self, area: [u32; 4]) {
        if packed_color(self.format) {
            self.decode_packed(area);
        } else if let Some(fmt) = compression(self.format) {
            decode(
                fmt,
                &self.blocks,
                self.width,
                area,
                &mut self.pixels,
                self.width,
                self.height,
                area[0],
                area[1],
            );
        }
    }
}

// UpdateTexture scales a dirty rectangle down the mip chain. Round both
// edges out to whole blocks. UpdateSurface already checked alignment.
pub(super) fn copy(fmt: BlockFormat, src: &Image, area: [u32; 4], dst: &mut Image, x: u32, y: u32) {
    if !dst.blocks.is_empty() {
        let len = (area[2].div_ceil(4) - area[0] / 4) as usize * fmt.bytes();
        for row in 0..area[3].div_ceil(4) - area[1] / 4 {
            let from = (area[1] / 4 + row) as usize * pitch(src.width, fmt)
                + area[0] as usize / 4 * fmt.bytes();
            let to = (y / 4 + row) as usize * pitch(dst.width, fmt) + x as usize / 4 * fmt.bytes();
            dst.blocks[to..to + len].copy_from_slice(&src.blocks[from..from + len]);
        }
    }
    decode(
        fmt,
        &src.blocks,
        src.width,
        area,
        &mut dst.pixels,
        dst.width,
        dst.height,
        x,
        y,
    );
}

fn decode(
    fmt: BlockFormat,
    bytes: &[u8],
    width: u32,
    [l, t, r, b]: [u32; 4],
    pixels: &mut [u32],
    w: u32,
    h: u32,
    x: u32,
    y: u32,
) {
    if pixels.is_empty() {
        return;
    }
    for by in t / 4..b.div_ceil(4) {
        for bx in l / 4..r.div_ceil(4) {
            let offset = by as usize * pitch(width, fmt) + bx as usize * fmt.bytes();
            let block = fmt.decode(&bytes[offset..offset + fmt.bytes()]).unwrap();
            let dx = (x / 4 + bx - l / 4) * 4;
            let dy = (y / 4 + by - t / 4) * 4;
            for j in 0..(h - dy).min(4) {
                for i in 0..(w - dx).min(4) {
                    let [red, green, blue, a] = block[(j * 4 + i) as usize];
                    pixels[((dy + j) * w + dx + i) as usize] =
                        u32::from_le_bytes([blue, green, red, a]);
                }
            }
        }
    }
}
