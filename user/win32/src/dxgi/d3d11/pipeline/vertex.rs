//! Float and normalized vertex-buffer formats. The IA supplies one
//! float4 register per element regardless of the stored element width.

#[derive(Clone, Copy)]
enum Encoding {
    Float,
    Half,
    Unorm8,
    Snorm8,
    Unorm16,
    Snorm16,
    Rgb10A2,
    Rg11B10,
    Bgra,
    Bgrx,
}

#[derive(Clone, Copy)]
pub(super) struct Format {
    encoding: Encoding,
    pub bytes: u32,
}

impl Format {
    pub fn from_dxgi(format: u32) -> Option<Self> {
        use Encoding::*;
        let (encoding, bytes) = match format {
            2 => (Float, 16),
            6 => (Float, 12),
            16 => (Float, 8),
            41 => (Float, 4),
            10 => (Half, 8),
            34 => (Half, 4),
            54 => (Half, 2),
            11 => (Unorm16, 8),
            35 => (Unorm16, 4),
            56 => (Unorm16, 2),
            13 => (Snorm16, 8),
            37 => (Snorm16, 4),
            58 => (Snorm16, 2),
            28 => (Unorm8, 4),
            49 => (Unorm8, 2),
            61 => (Unorm8, 1),
            31 => (Snorm8, 4),
            51 => (Snorm8, 2),
            63 => (Snorm8, 1),
            24 => (Rgb10A2, 4),
            26 => (Rg11B10, 4),
            87 => (Bgra, 4),
            88 => (Bgrx, 4),
            _ => return None,
        };
        Some(Self { encoding, bytes })
    }

    pub fn fetch(self, buffer: &[u8], offset: usize) -> [f32; 4] {
        use Encoding::*;
        // Bounds apply to the entire element. Decode a zero element on a
        // short or unbound stream so absent components retain their defaults.
        let width = self.bytes as usize;
        let data = buffer
            .get(offset..)
            .and_then(|b| b.get(..width))
            .unwrap_or(&[0; 16][..width]);
        let mut v = [0., 0., 0., 1.];
        match self.encoding {
            Float => {
                for (lane, word) in v.iter_mut().zip(data.chunks_exact(4)) {
                    *lane = f32::from_le_bytes(word.try_into().unwrap());
                }
            }
            Half | Unorm16 | Snorm16 => {
                for (lane, pair) in v.iter_mut().zip(data.chunks_exact(2)) {
                    let bits = u16::from_le_bytes([pair[0], pair[1]]);
                    *lane = match self.encoding {
                        Half => half(bits),
                        Unorm16 => bits as f32 / 65535.,
                        _ => (bits as i16 as f32 / 32767.).max(-1.),
                    };
                }
            }
            Unorm8 | Snorm8 | Bgra | Bgrx => {
                for (lane, &byte) in v.iter_mut().zip(data) {
                    *lane = if matches!(self.encoding, Snorm8) {
                        (byte as i8 as f32 / 127.).max(-1.)
                    } else {
                        byte as f32 / 255.
                    };
                }
                if matches!(self.encoding, Bgra | Bgrx) {
                    v.swap(0, 2);
                }
                if matches!(self.encoding, Bgrx) {
                    v[3] = 1.;
                }
            }
            Rgb10A2 => {
                let word = u32::from_le_bytes(data.try_into().unwrap());
                v = [
                    (word & 1023) as f32 / 1023.,
                    ((word >> 10) & 1023) as f32 / 1023.,
                    ((word >> 20) & 1023) as f32 / 1023.,
                    (word >> 30) as f32 / 3.,
                ];
            }
            Rg11B10 => {
                // Both unsigned encodings share the binary16 exponent.
                // Left-align their shorter fractions and leave the sign clear.
                let word = u32::from_le_bytes(data.try_into().unwrap());
                v[0] = half(((word & 2047) << 4) as u16);
                v[1] = half((((word >> 11) & 2047) << 4) as u16);
                v[2] = half(((word >> 22) << 5) as u16);
            }
        }
        v
    }
}

fn half(bits: u16) -> f32 {
    let sign = (bits as u32 & 0x8000) << 16;
    let exponent = (bits as u32 >> 10) & 31;
    let fraction = bits as u32 & 1023;
    let magnitude = match exponent {
        // Binary16 subnormals are exact multiples of 2^-24.
        0 => (fraction as f32 * (1. / 16777216.)).to_bits(),
        31 => 0x7f800000 | fraction << 13,
        _ => ((exponent + 112) << 23) | fraction << 13,
    };
    f32::from_bits(sign | magnitude)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_floats_preserve_subnormals_sign_and_special_values() {
        assert_eq!(half(0x8000).to_bits(), 0x8000_0000);
        assert_eq!(half(1), 1. / 16777216.);
        assert_eq!(half(0x83ff), -1023. / 16777216.);
        assert_eq!(half(0x0400), 1. / 16384.);
        assert_eq!(half(0x7bff), 65504.);
        assert_eq!(half(0xfc00), f32::NEG_INFINITY);
        assert!(half(0x7c01).is_nan());
        let packed = Format::from_dxgi(26).unwrap();
        let data = (1u32 | (0x7c0 << 11) | (0x3e1 << 22)).to_le_bytes();
        let v = packed.fetch(&data, 0);
        assert_eq!(v[0], 1. / 1048576.);
        assert_eq!(v[1], f32::INFINITY);
        assert!(v[2].is_nan());
        assert_eq!(v[3], 1.);
    }

    #[test]
    fn short_reads_keep_only_the_missing_component_defaults() {
        let data = [255; 17];
        for (dxgi, width, alpha) in [
            (61, 1, 1.),
            (49, 2, 1.),
            (28, 4, 0.),
            (11, 8, 0.),
            (6, 12, 1.),
            (2, 16, 0.),
            (88, 4, 1.),
        ] {
            let f = Format::from_dxgi(dxgi).unwrap();
            assert_eq!(f.bytes, width);
            let start = data.len() - width as usize;
            assert_ne!(f.fetch(&data, start)[0], 0.);
            for offset in [start + 1, data.len(), usize::MAX] {
                assert_eq!(f.fetch(&data, offset), [0., 0., 0., alpha]);
            }
        }
        for dxgi in [0, 1, 3, 29, 42, 71, 85, 86, 91, 115, u32::MAX] {
            assert!(Format::from_dxgi(dxgi).is_none());
        }
    }

    #[test]
    fn normalized_endpoints_and_packed_channels_are_independent() {
        let bytes = [0x80, 0x81, 0, 0x7f];
        assert_eq!(
            Format::from_dxgi(31).unwrap().fetch(&bytes, 0),
            [-1., -1., 0., 1.]
        );
        let words = [0, 128, 1, 128, 0, 0, 255, 127];
        assert_eq!(
            Format::from_dxgi(13).unwrap().fetch(&words, 0),
            [-1., -1., 0., 1.]
        );
        for a in 0..4u32 {
            let pixel = ((a << 30) | 1023).to_le_bytes();
            assert_eq!(
                Format::from_dxgi(24).unwrap().fetch(&pixel, 0),
                [1., 0., 0., a as f32 / 3.]
            );
        }
    }
}
