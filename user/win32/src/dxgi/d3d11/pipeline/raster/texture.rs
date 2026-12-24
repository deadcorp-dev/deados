//! A frame draw can sample two independently addressed 1D or 2D views.
//! Keep one immutable device image per sample position. Compare the
//! visible levels, so changing a view, updating part of a resource or
//! recycling a COM address cannot make a later draw read stale texels.
use super::*;
use crate::graphics_api::frame::API;
use alloc::vec::Vec;
use deados_abi::graphics::frame as f;
use deados_softgl::frames::FrameSampler;

pub(super) fn sampler(s: &SamplerDesc, levels: u32, format: u32) -> Option<FrameSampler> {
    if s.filter & !filter::DEFAULT != 0 || levels == 0 {
        return None;
    }
    let spatial = [
        s.filter & filter::MIN_LINEAR != 0,
        s.filter & filter::MAG_LINEAR != 0,
    ];
    let mip = if levels == 1 {
        f::MIP_NONE
    } else if s.filter & filter::MIP_LINEAR != 0 {
        f::MIP_LINEAR
    } else {
        f::MIP_NEAREST
    };
    // Bias can change the spatial filter even on a single-mip view.
    let bias = if filter::needs_lod(s.filter, levels) {
        s.bias
    } else {
        0.
    };
    let sampling = deados_softgl::frames::sampler_filter(
        spatial,
        mip,
        bias,
        s.min_lod,
        s.max_lod,
        levels - 1,
    )?;
    crate::graphics_api::frame::d3d_sampler(&API, [s.address[0], s.address[1]], sampling, || {
        fragment::border_color(format, s.border)
    })
}

pub(super) type Bindings = ((usize, usize), Option<(usize, usize)>);

impl program::TextureDraw {
    pub(super) fn bindings(&self) -> Bindings {
        (
            (self.slot, self.sampler),
            self.second.as_ref().map(|s| (s.slot, s.sampler)),
        )
    }

    pub(super) fn coordinates(&self) -> Option<[[f32; 4]; 3]> {
        let coords: [[f32; 4]; 3] = core::array::from_fn(|i| {
            let [s, t] = self.coords[i];
            let [u, v] = self.second.as_ref().map_or([0., 1.], |b| b.coords[i]);
            [s, t, u, v]
        });
        coords
            .iter()
            .flatten()
            .all(|n| n.is_finite())
            .then_some(coords)
    }

    pub(super) fn combine(&self) -> u32 {
        if let Some(s) = &self.second {
            match s.op {
                program::SampleOp::Add => f::COMBINE_TEXTURE_ADD,
                program::SampleOp::Multiply => f::COMBINE_TEXTURE_MUL,
                program::SampleOp::TintFirst => f::COMBINE_MODULATE_TEXTURE,
                program::SampleOp::TintProduct => f::COMBINE_TEXTURE_MUL_COLOR,
            }
        } else if self.tint.is_some() {
            f::COMBINE_MODULATE
        } else {
            f::COMBINE_REPLACE
        }
    }
}

// Both the immediate context and D3D12 receive the same decoded
// words. Keep the sampler format and the required conversion together.
#[derive(Clone, Copy)]
pub(in crate::dxgi) enum TextureUpload {
    Direct(f::TextureFormat),
    Expand(Color8, bool),
    R16Unorm,
    RgFloat(u32),
}

impl TextureUpload {
    pub(in crate::dxgi) fn new(format: u32) -> Option<Self> {
        match format {
            // Decoded BC4U/BC5U already use the two little-endian UNORM16
            // lanes of the native format. BC4U has a zero green lane.
            RG16_UNORM | BC4_UNORM | BC5_UNORM => Some(Self::Direct(f::TextureFormat::Rg16Unorm)),
            // The packed DXGI words are already in VirGL channel order.
            RGBA16_UNORM => Some(Self::Direct(f::TextureFormat::Rgba16Unorm)),
            RGBA16_FLOAT => Some(Self::Direct(f::TextureFormat::Rgba16Float)),
            RGB10A2 => Some(Self::Direct(f::TextureFormat::Rgb10a2Unorm)),
            RG11B10_FLOAT => Some(Self::Direct(f::TextureFormat::Rg11b10Float)),
            R16_UNORM => Some(Self::R16Unorm),
            R16_FLOAT | RG16_FLOAT | R32_FLOAT | BC4_SNORM | BC5_SNORM => {
                Some(Self::RgFloat(format))
            }
            _ => {
                let (color, srgb) = Color8::sampled(format)?;
                if color == Color8::Rgba {
                    Some(Self::Direct(f::TextureFormat::rgba8(srgb)))
                } else {
                    Some(Self::Expand(color, srgb))
                }
            }
        }
    }

    pub(in crate::dxgi) fn format(self) -> f::TextureFormat {
        match self {
            Self::Direct(format) => format,
            Self::Expand(_, srgb) => f::TextureFormat::rgba8(srgb),
            Self::R16Unorm => f::TextureFormat::Rg16Unorm,
            Self::RgFloat(_) => f::TextureFormat::Rg32Float,
        }
    }

    // A row can start in either halfword. Keep every red bit and
    // supply zero for the missing green channel.
    pub(in crate::dxgi) fn r16(words: &[u32], count: usize) -> impl Iterator<Item = [u8; 4]> {
        (0..count).map(move |i| packed::read16(words, i).to_le_bytes())
    }

    // Use the same typed loads as software. Neither signed BC endpoints
    // nor floating-point taps can be clamped before interpolation.
    pub(in crate::dxgi) fn rg_float(
        words: &[u32],
        count: usize,
        format: u32,
    ) -> impl Iterator<Item = [u8; 4]> {
        (0..count).flat_map(move |i| {
            let [r, g, ..] = fragment::read_color(words, i, format);
            [r.to_le_bytes(), g.to_le_bytes()]
        })
    }
}

pub(super) struct Image {
    handle: u32,
    shape: [u32; 3],
    format: f::TextureFormat,
    words: Vec<[u8; 4]>,
}

impl Drop for Image {
    fn drop(&mut self) {
        (API.release_texture)(self.handle);
    }
}

impl Image {
    pub(super) fn bind(
        cache: &mut Option<Self>,
        view: TextureSource<'_>,
        stats: &mut frame::Stats,
    ) -> Option<u32> {
        let t = view.desc;
        let shape = [t.width, t.height, t.mips];
        if !matches!(
            view.kind,
            program::TextureKind::Line | program::TextureKind::Flat
        ) || t.samples != 1
            || t.slices != 1
            || t.width > f::MAX_SIDE
            || t.height > f::MAX_SIDE
            || !(1..=f::MAX_LEVELS).contains(&t.mips)
        {
            return None;
        }
        // Each mip in CPU storage starts on a 16-byte boundary. Neither
        // inter-level padding nor mips outside the view reach the sampler.
        let pixels = view.pixels(0);
        let levels = || {
            (0..t.mips).map(|i| {
                let at = t.offset_words(i);
                let level = t.level(i);
                let count = level.width as usize * level.height as usize;
                (&pixels[at..at + level.words()], count)
            })
        };
        let upload = TextureUpload::new(t.format)?;
        let format = upload.format();
        match upload {
            TextureUpload::Direct(_) => Self::upload(cache, shape, format, stats, || {
                // level.words() excludes inter-level padding and accounts
                // for both words of an RGBA16 sample.
                levels().flat_map(|(words, _)| words.iter().map(|w| w.to_le_bytes()))
            }),
            TextureUpload::R16Unorm => Self::upload(cache, shape, format, stats, || {
                levels().flat_map(|(words, n)| TextureUpload::r16(words, n))
            }),
            TextureUpload::RgFloat(source) => Self::upload(cache, shape, format, stats, || {
                levels().flat_map(|(words, n)| TextureUpload::rg_float(words, n, source))
            }),
            TextureUpload::Expand(color, _) => Self::upload(cache, shape, format, stats, || {
                levels().flat_map(|(words, count)| color.texels(words, count))
            }),
        }
    }

    fn upload<I: Iterator<Item = [u8; 4]>>(
        cache: &mut Option<Self>,
        shape: [u32; 3],
        format: f::TextureFormat,
        stats: &mut frame::Stats,
        convert: impl Fn() -> I,
    ) -> Option<u32> {
        if let Some(old) = cache.as_ref()
            && old.shape == shape
            && old.format == format
            && old.words.iter().copied().eq(convert())
        {
            return Some(old.handle);
        }
        let [width, height, mips] = shape;
        // Dimensions are bounded by MAX_SIDE and each texel takes at most
        // two words. Exclude padding between the CPU subresources.
        let sizes = || {
            (0..mips)
                .map(|i| ((width >> i).max(1) * (height >> i).max(1) * format.words()) as usize)
        };
        let mut words = Vec::new();
        words.try_reserve_exact(sizes().sum()).ok()?;
        words.extend(convert());
        // No pending packet refers to the previous image. Release it before
        // allocating a replacement on a device with a bounded handle table.
        *cache = None;
        let handle = (API.create_texture)(width, height, mips, format).filter(|&v| v != 0)?;
        let image = Self {
            handle,
            shape,
            format,
            words,
        };
        let mut at = 0;
        for (i, count) in sizes().enumerate() {
            let end = at + count;
            if !(API.upload_texture)(handle, i as u32, &image.words[at..end]) {
                return None;
            }
            at = end;
        }
        *cache = Some(image);
        stats.textures += 1;
        stats.levels += u64::from(mips);
        Some(handle)
    }
}
