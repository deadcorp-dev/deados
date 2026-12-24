//! DXGI texture families with byte-identical typed views. Resource copies
//! preserve the stored bits. Only a typed view selects the transfer function.
use super::{
    A8_UNORM, BC4_SNORM, BC4_TYPELESS, BC4_UNORM, BC5_SNORM, BC5_TYPELESS, BC5_UNORM, BGRA, D16,
    D24S8, D32, R8_TYPELESS, R8_UNORM, R16_FLOAT, R16_TYPELESS, R16_UNORM, R24_UNORM_X8_TYPELESS,
    R24G8_TYPELESS, R32_FLOAT, R32_TYPELESS, RG8_TYPELESS, RG8_UNORM, RG11B10_FLOAT, RG16_FLOAT,
    RG16_TYPELESS, RG16_UNORM, RGB10A2, RGB10A2_TYPELESS, RGBA16_FLOAT, RGBA16_TYPELESS,
    RGBA16_UNORM, float, unorm,
};

impl super::packed::Color8 {
    // BC1 through BC3 have already been expanded into RGBA8 by the
    // time we upload a shader view. Keep the transfer function separate
    // so the device can decode each sample before filtering.
    pub(in crate::dxgi) fn sampled(format: u32) -> Option<(Self, bool)> {
        let color = match format {
            29 | 71 | 72 | 74 | 75 | 77 | 78 => Self::Rgba,
            91 => Self::Bgra,
            _ => Self::view(format)?,
        };
        Some((color, srgb(format)))
    }

    pub(in crate::dxgi) fn view(format: u32) -> Option<Self> {
        match format {
            R8_UNORM => Some(Self::Red),
            RG8_UNORM => Some(Self::Rg),
            A8_UNORM => Some(Self::Alpha),
            28 => Some(Self::Rgba),
            BGRA => Some(Self::Bgra),
            _ => None,
        }
    }
}

// The two-word storage layout is shared. Only a typed view selects how
// to interpret those words when sampling, writing or averaging pixels.
#[derive(Clone, Copy)]
pub(in crate::dxgi::d3d11) enum Rgba16 {
    Float,
    Unorm,
}

impl Rgba16 {
    pub(in crate::dxgi::d3d11) fn view(format: u32) -> Option<Self> {
        match format {
            RGBA16_FLOAT => Some(Self::Float),
            RGBA16_UNORM => Some(Self::Unorm),
            _ => None,
        }
    }

    pub(in crate::dxgi::d3d11) fn pack(self, color: [f32; 4]) -> [u32; 2] {
        match self {
            Self::Float => float::pack_rgba16(color),
            Self::Unorm => unorm::pack_rgba16(color),
        }
    }

    pub(in crate::dxgi::d3d11) fn unpack(self, pixel: [u32; 2]) -> [f32; 4] {
        match self {
            Self::Float => float::unpack_rgba16(pixel),
            Self::Unorm => unorm::unpack_rgba16(pixel),
        }
    }

    pub(super) fn average(self, samples: &[[u32; 2]]) -> [u32; 2] {
        match self {
            Self::Float => float::average_rgba16(samples),
            Self::Unorm => unorm::average_rgba16(samples),
        }
    }
}

pub(super) fn depth_format(format: u32) -> bool {
    matches!(format, D16 | D24S8 | D32)
}

pub(super) fn volume_format(format: u32) -> bool {
    renderable(format) && !depth_format(format) && linear_format(format) != D24S8
}

pub(super) fn renderable(format: u32) -> bool {
    let family = linear_format(format);
    depth_format(family)
        || matches!(
            family,
            28 | A8_UNORM
                | R8_UNORM
                | RG8_UNORM
                | RG16_FLOAT
                | RGBA16_FLOAT
                | RGB10A2
                | RG11B10_FLOAT
                | BGRA
        )
}

pub(in crate::dxgi::d3d11) fn two_byte_color(format: u32) -> bool {
    matches!(format, RG8_UNORM | R16_FLOAT | R16_UNORM)
}

pub(super) fn scalar_view(format: u32) -> bool {
    matches!(
        format,
        A8_UNORM | R8_UNORM | R16_FLOAT | R16_UNORM | R32_FLOAT | R24_UNORM_X8_TYPELESS
    )
}

// Block fetch transports one word per texel. Compressed inputs use
// their decoded word. The typed unpacker supplies missing components.
pub(in crate::dxgi::d3d11) fn word_fetch(format: u32) -> bool {
    matches!(
        linear_format(format),
        28 | BGRA | RGB10A2 | 71 | 74 | 77 | BC4_UNORM | BC5_UNORM
    )
}

// Only these typed shader views support comparison reads.
pub(in crate::dxgi::d3d11) fn depth_read(format: u32) -> bool {
    matches!(format, R16_UNORM | R32_FLOAT | R24_UNORM_X8_TYPELESS)
}

pub(in crate::dxgi::d3d11) fn linear_format(format: u32) -> u32 {
    match format {
        RGBA16_TYPELESS | RGBA16_UNORM => RGBA16_FLOAT,
        RGB10A2_TYPELESS => RGB10A2,
        27..=29 => 28,
        RG16_TYPELESS | RG16_UNORM => RG16_FLOAT,
        R32_TYPELESS | R32_FLOAT => D32,
        R24G8_TYPELESS | R24_UNORM_X8_TYPELESS => D24S8,
        RG8_TYPELESS => RG8_UNORM,
        R16_TYPELESS | R16_FLOAT | R16_UNORM => D16,
        R8_TYPELESS => R8_UNORM,
        70..=72 => 71,
        73..=75 => 74,
        76..=78 => 77,
        BC4_TYPELESS | BC4_SNORM => BC4_UNORM,
        BC5_TYPELESS | BC5_SNORM => BC5_UNORM,
        90 | 91 => BGRA,
        _ => format,
    }
}

pub(in crate::dxgi::d3d11) fn srgb(format: u32) -> bool {
    matches!(format, 29 | 72 | 75 | 78 | 91)
}

pub(super) fn typeless(format: u32) -> bool {
    matches!(
        format,
        RGBA16_TYPELESS
            | RGB10A2_TYPELESS
            | 27
            | RG16_TYPELESS
            | R32_TYPELESS
            | R24G8_TYPELESS
            | RG8_TYPELESS
            | R16_TYPELESS
            | R8_TYPELESS
            | 70
            | 73
            | 76
            | BC4_TYPELESS
            | BC5_TYPELESS
            | 90
    )
}

pub(super) fn view_format(storage: u32, requested: u32) -> Option<u32> {
    let selected = if requested == 0 { storage } else { requested };
    if typeless(selected)
        || selected != storage
            && (!typeless(storage) || linear_format(storage) != linear_format(selected))
    {
        return None;
    }
    Some(selected)
}
