//! BC1, BC2 and BC3 UNORM decoding. Each block contains 16 pixels in
//! row-major order. Cropping at the end of a mip belongs to the caller.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlockFormat {
    Bc1,
    Bc2,
    Bc3,
}

fn rgb565(c: u16) -> [u8; 4] {
    let r = (c >> 11) as u8;
    let g = ((c >> 5) & 63) as u8;
    let b = (c & 31) as u8;
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2, 255]
}

impl BlockFormat {
    pub const fn bytes(self) -> usize {
        if matches!(self, Self::Bc1) { 8 } else { 16 }
    }

    pub fn decode(self, data: &[u8]) -> Option<[[u8; 4]; 16]> {
        if data.len() != self.bytes() {
            return None;
        }
        let (alpha, color) = data.split_at(data.len() - 8);
        let a = u16::from_le_bytes([color[0], color[1]]);
        let b = u16::from_le_bytes([color[2], color[3]]);
        let mut table = [rgb565(a), rgb565(b), [255; 4], [255; 4]];
        let transparent = self == Self::Bc1 && a <= b;
        for i in 0..3 {
            let (x, y) = (u16::from(table[0][i]), u16::from(table[1][i]));
            if transparent {
                table[2][i] = ((x + y) / 2) as u8;
            } else {
                table[2][i] = ((2 * x + y + 1) / 3) as u8;
                table[3][i] = ((x + 2 * y + 1) / 3) as u8;
            }
        }
        if transparent {
            table[3] = [0; 4];
        }
        let indices = u32::from_le_bytes(color[4..].try_into().ok()?);
        let mut out = core::array::from_fn(|i| table[((indices >> (2 * i)) & 3) as usize]);
        match self {
            Self::Bc1 => (),
            Self::Bc2 => {
                for (i, p) in out.iter_mut().enumerate() {
                    p[3] = ((alpha[i / 2] >> (4 * (i & 1))) & 15) * 17;
                }
            }
            Self::Bc3 => {
                let mut values = [alpha[0], alpha[1], 0, 0, 0, 0, 0, 255];
                let (x, y) = (u16::from(alpha[0]), u16::from(alpha[1]));
                let d = if x > y { 7 } else { 5 };
                for i in 1..d {
                    values[1 + i as usize] = (((d - i) * x + i * y + d / 2) / d) as u8;
                }
                let mut bits = u64::from_le_bytes(alpha.try_into().ok()?) >> 16;
                for p in &mut out {
                    p[3] = values[(bits & 7) as usize];
                    bits >>= 3;
                }
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::BlockFormat::*;

    #[test]
    fn endpoints_and_short_blocks() {
        let mut data = [0; 16];
        data[8..].copy_from_slice(&[0x1f, 0, 0, 0xf8, 0xe4, 0xe4, 0xe4, 0xe4]);
        for format in [Bc1, Bc2, Bc3] {
            for n in 0..=16 {
                assert_eq!(format.decode(&data[..n]).is_some(), n == format.bytes());
            }
        }
        let row = Bc1.decode(&data[8..]).unwrap();
        assert_eq!(row[0], [0, 0, 255, 255]);
        assert_eq!(row[1], [255, 0, 0, 255]);
        assert_eq!(row[2], [127, 0, 127, 255]);
        assert_eq!(row[3], [0; 4]);
        data[..8].copy_from_slice(&[0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe]);
        let pixels = Bc2.decode(&data).unwrap();
        assert_eq!(pixels[2], [85, 0, 170, 34]);
        assert_eq!(pixels[15], [170, 0, 85, 255]);
        assert_eq!(pixels.map(|p| p[3]), core::array::from_fn(|i| 17 * i as u8));
    }

    #[test]
    fn both_interpolation_modes_cross_byte_boundaries() {
        let mut data = [0; 16];
        data[..8].copy_from_slice(&[255, 0, 0x88, 0xc6, 0xfa, 0x88, 0xc6, 0xfa]);
        for (pair, expected) in [
            ([255, 0], [255, 0, 219, 182, 146, 109, 73, 36]),
            ([10, 254], [10, 254, 59, 108, 156, 205, 0, 255]),
            ([77, 77], [77, 77, 77, 77, 77, 77, 0, 255]),
        ] {
            data[..2].copy_from_slice(&pair);
            let alpha = Bc3.decode(&data).unwrap().map(|p| p[3]);
            assert_eq!(alpha[..8], expected);
            assert_eq!(alpha[8..], expected);
        }
    }
}
