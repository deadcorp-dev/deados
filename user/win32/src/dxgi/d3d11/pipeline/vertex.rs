//! Vertex attributes and typed shader buffers share element decoding.
//! The stored format determines expansion and missing-component defaults.

pub(crate) fn rgb10_channels(word: u32) -> [u32; 4] {
    [
        word & 1023,
        (word >> 10) & 1023,
        (word >> 20) & 1023,
        word >> 30,
    ]
}

pub(crate) fn rgb10_unorm(word: u32) -> [f32; 4] {
    let [r, g, b, a] = rgb10_channels(word).map(|n| n as f32);
    [r / 1023., g / 1023., b / 1023., a / 3.]
}

// Both unsigned encodings share the binary16 exponent. Left-align their
// shorter fractions and leave the sign clear for buffer and texture reads.
pub(crate) fn rg11b10_float(word: u32) -> [f32; 4] {
    [
        half(((word & 2047) << 4) as u16),
        half((((word >> 11) & 2047) << 4) as u16),
        half(((word >> 22) << 5) as u16),
        1.,
    ]
}

#[derive(Clone, Copy)]
enum Encoding {
    Float,
    Half,
    Uint32,
    Sint32,
    Uint16,
    Sint16,
    Uint8,
    Sint8,
    Rgb10A2Uint,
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
pub(crate) struct Format {
    encoding: Encoding,
    pub bytes: u32,
}

impl Format {
    pub fn float2(self) -> bool {
        matches!(self.encoding, Encoding::Float) && self.bytes == 8
    }

    pub fn float4(self) -> bool {
        matches!(self.encoding, Encoding::Float) && self.bytes == 16
    }

    pub fn packed_rgba(self) -> bool {
        matches!(self.encoding, Encoding::Unorm8) && self.bytes == 4
    }

    pub fn from_dxgi(format: u32) -> Option<Self> {
        use Encoding::*;
        let (encoding, bytes) = match format {
            2 => (Float, 16),
            6 => (Float, 12),
            16 => (Float, 8),
            41 => (Float, 4),
            // Full-width UINT and SINT already contain the register bits.
            3 => (Uint32, 16),
            4 => (Sint32, 16),
            7 => (Uint32, 12),
            8 => (Sint32, 12),
            17 => (Uint32, 8),
            18 => (Sint32, 8),
            42 => (Uint32, 4),
            43 => (Sint32, 4),
            12 => (Uint16, 8),
            36 => (Uint16, 4),
            57 => (Uint16, 2),
            14 => (Sint16, 8),
            38 => (Sint16, 4),
            59 => (Sint16, 2),
            30 => (Uint8, 4),
            50 => (Uint8, 2),
            62 => (Uint8, 1),
            32 => (Sint8, 4),
            52 => (Sint8, 2),
            64 => (Sint8, 1),
            25 => (Rgb10A2Uint, 4),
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

    pub fn range(self, bytes: usize, first: u32, count: u32) -> Option<core::ops::Range<usize>> {
        BufferLayout::Typed(self).range(bytes, first, count)
    }

    pub(crate) fn kind(self) -> BufferKind {
        use Encoding::*;
        match self.encoding {
            Uint32 | Uint16 | Uint8 | Rgb10A2Uint => BufferKind::Uint,
            Sint32 | Sint16 | Sint8 => BufferKind::Sint,
            _ => BufferKind::Float,
        }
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
        // Registers use f32 storage. Integer inputs retain the bit pattern
        // through MOV until the shader explicitly converts them.
        let w = match self.kind() {
            BufferKind::Float => 1.,
            _ => f32::from_bits(1),
        };
        let mut v = [0., 0., 0., w];
        match self.encoding {
            Float | Uint32 | Sint32 => {
                for (lane, word) in v.iter_mut().zip(data.chunks_exact(4)) {
                    *lane = f32::from_le_bytes(word.try_into().unwrap());
                }
            }
            Half | Unorm16 | Snorm16 | Uint16 | Sint16 => {
                for (lane, pair) in v.iter_mut().zip(data.chunks_exact(2)) {
                    let bits = u16::from_le_bytes([pair[0], pair[1]]);
                    *lane = match self.encoding {
                        Half => half(bits),
                        Uint16 => f32::from_bits(bits as u32),
                        Sint16 => f32::from_bits(bits as i16 as u32),
                        Unorm16 => bits as f32 / 65535.,
                        _ => (bits as i16 as f32 / 32767.).max(-1.),
                    };
                }
            }
            Unorm8 | Snorm8 | Uint8 | Sint8 | Bgra | Bgrx => {
                for (lane, &byte) in v.iter_mut().zip(data) {
                    *lane = match self.encoding {
                        Uint8 => f32::from_bits(byte as u32),
                        Sint8 => f32::from_bits(byte as i8 as u32),
                        Snorm8 => (byte as i8 as f32 / 127.).max(-1.),
                        _ => byte as f32 / 255.,
                    };
                }
                if matches!(self.encoding, Bgra | Bgrx) {
                    v.swap(0, 2);
                }
                if matches!(self.encoding, Bgrx) {
                    v[3] = 1.;
                }
            }
            Rgb10A2 | Rgb10A2Uint => {
                let word = u32::from_le_bytes(data.try_into().unwrap());
                v = if matches!(self.encoding, Rgb10A2Uint) {
                    rgb10_channels(word).map(f32::from_bits)
                } else {
                    rgb10_unorm(word)
                };
            }
            Rg11B10 => v = rg11b10_float(u32::from_le_bytes(data.try_into().unwrap())),
        }
        v
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BufferKind {
    Float,
    Sint,
    Uint,
    Raw,
    Structured(u16),
}

pub(crate) fn structure_stride(stride: u32) -> Option<u16> {
    (stride % 4 == 0 && (4..=2048).contains(&stride)).then_some(stride as u16)
}

#[derive(Clone, Copy)]
pub(crate) enum BufferLayout {
    Typed(Format),
    Raw,
    Structured(u16),
}

impl BufferLayout {
    pub fn untyped(kind: BufferKind) -> Option<Self> {
        match kind {
            BufferKind::Raw => Some(Self::Raw),
            BufferKind::Structured(stride) => Some(Self::Structured(stride)),
            _ => None,
        }
    }

    pub fn kind(self) -> BufferKind {
        match self {
            Self::Typed(format) => format.kind(),
            Self::Raw => BufferKind::Raw,
            Self::Structured(stride) => BufferKind::Structured(stride),
        }
    }

    pub fn width(self) -> usize {
        match self {
            Self::Typed(format) => format.bytes as usize,
            Self::Raw => 4,
            Self::Structured(stride) => usize::from(stride),
        }
    }

    pub fn range(self, bytes: usize, first: u32, count: u32) -> Option<core::ops::Range<usize>> {
        let width = self.width();
        let end = first.checked_add(count)? as usize;
        if count == 0 || width == 0 || end > bytes / width {
            return None;
        }
        Some(first as usize * width..end * width)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ShaderBuffer<'a> {
    pub layout: BufferLayout,
    pub data: &'a [u8],
}

impl<'a> ShaderBuffer<'a> {
    pub fn new(dxgi: u32, data: &'a [u8], first: u32, count: u32) -> Option<Self> {
        let format = Format::from_dxgi(dxgi)?;
        let range = format.range(data.len(), first, count)?;
        Some(Self {
            layout: BufferLayout::Typed(format),
            data: &data[range],
        })
    }

    pub fn kind(self) -> BufferKind {
        self.layout.kind()
    }

    pub fn load(self, index: u32, field: u32) -> [f32; 4] {
        // LD_RAW addresses bytes. LD_STRUCTURED adds a byte offset
        // inside one record. Limit both to the actual bound slice.
        let (bytes, offset) = match self.layout {
            BufferLayout::Typed(format) => {
                let offset = (index as usize).saturating_mul(format.bytes as usize);
                return format.fetch(self.data, offset);
            }
            BufferLayout::Raw => (self.data, index),
            BufferLayout::Structured(stride) => {
                let width = usize::from(stride);
                let start = (index as usize).saturating_mul(width);
                let Some(record) = self.data.get(start..).and_then(|b| b.get(..width)) else {
                    return [0.; 4];
                };
                (record, field)
            }
        };
        let mut value = [0.; 4];
        if offset % 4 == 0
            && let Some(data) = bytes.get(offset as usize..)
        {
            // The raw view boundary applies separately to each component.
            for (lane, word) in value.iter_mut().zip(data.chunks_exact(4)) {
                *lane = f32::from_le_bytes(word.try_into().unwrap());
            }
        }
        value
    }
}

pub(crate) fn half(bits: u16) -> f32 {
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
        for dxgi in [0, 1, 5, 23, 29, 39, 71, 85, 86, 91, 115, u32::MAX] {
            assert!(Format::from_dxgi(dxgi).is_none());
        }
    }

    #[test]
    fn integer_fetch_extends_bytes_and_shorts_without_float_rounding() {
        let fetch = |format, data: &[u8]| {
            Format::from_dxgi(format)
                .unwrap()
                .fetch(data, 0)
                .map(f32::to_bits)
        };
        for n in 0..=u8::MAX {
            assert_eq!(fetch(62, &[n]), [n as u32, 0, 0, 1]);
            assert_eq!(
                fetch(64, &[n]),
                [(n as i32 - if n >= 128 { 256 } else { 0 }) as u32, 0, 0, 1]
            );
        }
        for n in 0..=u16::MAX {
            let bytes = n.to_le_bytes();
            let signed = n as i32 - if n >= 32768 { 65536 } else { 0 };
            assert_eq!(fetch(57, &bytes), [n as u32, 0, 0, 1]);
            assert_eq!(fetch(59, &bytes), [signed as u32, 0, 0, 1]);
        }
    }

    #[test]
    fn integer_fetch_respects_element_bounds_and_component_defaults() {
        let bytes = [0xff; 17];
        for (dxgi, width, w) in [
            (3, 16, 0),
            (4, 16, 0),
            (7, 12, 1),
            (8, 12, 1),
            (17, 8, 1),
            (18, 8, 1),
            (42, 4, 1),
            (43, 4, 1),
            (12, 8, 0),
            (14, 8, 0),
            (36, 4, 1),
            (38, 4, 1),
            (57, 2, 1),
            (59, 2, 1),
            (30, 4, 0),
            (32, 4, 0),
            (50, 2, 1),
            (52, 2, 1),
            (62, 1, 1),
            (64, 1, 1),
            (25, 4, 0),
        ] {
            let f = Format::from_dxgi(dxgi).unwrap();
            assert_eq!(f.bytes, width);
            let start = bytes.len() - width as usize;
            assert_ne!(f.fetch(&bytes, start)[0].to_bits(), 0);
            for offset in [start + 1, usize::MAX] {
                assert_eq!(f.fetch(&bytes, offset).map(f32::to_bits), [0, 0, 0, w]);
            }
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
                Format::from_dxgi(25)
                    .unwrap()
                    .fetch(&pixel, 0)
                    .map(f32::to_bits),
                [1023, 0, 0, a]
            );
            assert_eq!(
                Format::from_dxgi(24).unwrap().fetch(&pixel, 0),
                [1., 0., 0., a as f32 / 3.]
            );
        }
    }
}
