//! Device copies of sampled textures. A copy follows the object until any
//! path that changes level storage drops it (Textures::edit and
//! attached_mut), so a handle never names stale texels.
use super::{
    ADD, BLEND, BORDER, CLAMP, COMBINE, DECAL, EDGE, Format, MIRROR, MIRROR_EDGE, MODULATE, REPEAT,
    REPLACE, Sampler,
};
use crate::frame;
use deados_abi::graphics::frame as f;

const LEVELS: usize = f::MAX_LEVELS as usize;

impl Sampler<'_> {
    /// The fragment combine the device must apply for this environment
    /// and format. Texels are already expanded to RGBA (texture.rs
    /// Format::convert), so most formats share one mode.
    pub(crate) fn device_combine(&self) -> Option<u32> {
        Some(match (self.env.mode, self.base.format) {
            (_, Format::Depth(_)) | (COMBINE, Format::Alpha) => return None,
            (COMBINE, _) => match self.env.texture_operations()? {
                (REPLACE, REPLACE) => f::COMBINE_REPLACE,
                (MODULATE, MODULATE) => f::COMBINE_MODULATE,
                _ => return None,
            },
            (ADD, _) => return None,
            (REPLACE, Format::Red | Format::Rg | Format::Rgb | Format::Luminance) => {
                f::COMBINE_REPLACE_RGB
            }
            (REPLACE, Format::Alpha) => f::COMBINE_REPLACE_ALPHA,
            (REPLACE, _) => f::COMBINE_REPLACE,
            (DECAL, Format::Alpha) => f::COMBINE_COLOR,
            (DECAL, _) => f::COMBINE_DECAL,
            // The CPU keeps fragment RGB for alpha textures here.
            (BLEND, Format::Alpha | Format::Intensity) => return None,
            (BLEND, _) if self.env.color[..3] != [0.; 3] => return None,
            (BLEND, _) => f::COMBINE_BLEND,
            // Every other environment modulates on the CPU too.
            _ => f::COMBINE_MODULATE,
        })
    }

    /// The pair programs have no clamp between the two environments.
    pub(crate) fn normalized_texels(&self) -> bool {
        !self.base.signed_rgtc()
    }

    pub(crate) fn device_pair_op(&self) -> Option<u32> {
        match (self.env.mode, self.base.format) {
            (_, Format::Depth(_)) | (COMBINE, Format::Alpha) => None,
            // Conventional GL_ADD sums alpha only for intensity images.
            (ADD, Format::Intensity) => Some(f::COMBINE_TEXTURE_ADD),
            (ADD, Format::Rgba | Format::LuminanceAlpha) => Some(f::COMBINE_TEXTURE_ADD_RGB),
            (COMBINE, _) => match self.env.texture_operations()? {
                (ADD, ADD) => Some(f::COMBINE_TEXTURE_ADD),
                (ADD, MODULATE) => Some(f::COMBINE_TEXTURE_ADD_RGB),
                (MODULATE, MODULATE) => Some(f::COMBINE_TEXTURE_MUL),
                _ => None,
            },
            _ if self.device_combine()? == f::COMBINE_MODULATE => Some(f::COMBINE_TEXTURE_MUL),
            _ => None,
        }
    }

    pub(crate) fn device_sampler(&self) -> Option<frame::FrameSampler> {
        let o = self.state;
        let mip = match o.min {
            0x2700 | 0x2701 => f::MIP_NEAREST,
            0x2702 | 0x2703 => f::MIP_LINEAR,
            _ => f::MIP_NONE,
        };
        let filter = o.device_filter(mip, self.last as u32)?;
        // GL_CLAMP limits coordinates to [0, 1] before filtering. Nearest
        // can use the edge texel. Linear needs half a border even far
        // outside the image, where WRAP_BORDER would return a full one.
        let nearest = filter & (f::MIN_LINEAR | f::MAG_LINEAR) == 0;
        let wrap = |w: u32| match w {
            REPEAT => Some(f::WRAP_REPEAT),
            MIRROR | MIRROR_EDGE => Some(f::WRAP_MIRROR),
            EDGE => Some(f::WRAP_EDGE),
            CLAMP if nearest => Some(f::WRAP_EDGE),
            BORDER | CLAMP => Some(f::WRAP_BORDER),
            _ => None,
        };
        let word = wrap(o.wrap[0])? | wrap(o.wrap[1])? << 2 | filter;
        frame::FrameSampler::new(
            word,
            || self.base.color_border(o.border.floats()),
            frame::color_border,
        )?
        .limit_coords(
            o.wrap.map(|w| w == MIRROR_EDGE || (w == CLAMP && !nearest)),
            frame::address_modes,
        )
    }

    /// Device handle, sampler word and combine mode, creating the copy on
    /// first use. None when the device cannot reproduce this sampler.
    pub(crate) fn device_binding(&self) -> Option<(u32, frame::FrameSampler, u32)> {
        let combine = self.device_combine()?;
        if combine == f::COMBINE_COLOR {
            return Some((0, frame::FrameSampler::default(), combine));
        }
        let (handle, sampler) = self.device_texture()?;
        Some((handle, sampler, combine))
    }

    /// Validate both samplers before uploading. Two units can name the
    /// same texture with different minification filters. In that case the
    /// larger view must supply both handles, since replacing a base-only
    /// upload would retire the handle already selected for the other unit.
    pub(crate) fn device_pair(
        &self,
        other: &Self,
        api: &frame::FrameApi,
    ) -> Option<([u32; 2], frame::FrameSampler)> {
        let sampling = self.device_sampler()?.pair(other.device_sampler()?, api)?;
        let handles = if core::ptr::eq(self.obj, other.obj) {
            let full = if self.last >= other.last { self } else { other };
            [full.device_texture()?.0; 2]
        } else {
            [self.device_texture()?.0, other.device_texture()?.0]
        };
        Some((handles, sampling))
    }

    /// Device handle and sampler for a shader read, which sees the
    /// same expanded texels. None when the device cannot sample it.
    pub(crate) fn device_texture(&self) -> Option<(u32, frame::FrameSampler)> {
        let base = self.base;
        if matches!(base.format, Format::Depth(_)) {
            return None;
        }
        let sampler = self.device_sampler()?;
        let max = f::MAX_SIDE as usize;
        if base.size.iter().any(|&n| n == 0 || n > max) || self.last >= LEVELS {
            return None;
        }
        let levels = self.last + 1;
        if levels == 1
            && let Some(view) = base.capture.as_ref().and_then(|copy| copy.direct_view())
        {
            return Some((view, sampler));
        }
        let format = if base.signed_rgtc() {
            f::TextureFormat::Rg32Float
        } else if base.rgtc() {
            f::TextureFormat::Rg16Unorm
        } else {
            f::TextureFormat::rgba8(base.srgb())
        };
        let cached = self.obj.device.take();
        let texture = match cached {
            // MIP_NONE cannot reach the rest of an existing chain. Image
            // edits and base/max level changes invalidate this copy. A
            // later mip filter still needs the entire visible range.
            Some(t)
                if t.format == format && (t.levels == levels as u32 || self.state.min < 0x2700) =>
            {
                t
            }
            stale => {
                drop(stale);
                if levels == 1
                    && let Some(copy) = &base.capture
                {
                    match copy.view(base.size) {
                        Ok(Some(view)) => {
                            let handle = view.handle;
                            self.obj.device.set(Some(view));
                            return Some((handle, sampler));
                        }
                        Ok(None) => {}
                        Err(()) => {
                            frame::count(|s| s.failed = true);
                            self.textures.copy_error.set(crate::INVALID_OPERATION);
                            return None;
                        }
                    }
                }
                let mut pixels: [&[[u8; 4]]; LEVELS] = [&[]; LEVELS];
                for (n, dst) in pixels[..levels].iter_mut().enumerate() {
                    *dst = self.level(n)?.colors();
                }
                frame::create_typed_texture(base.size, &pixels[..levels], format)?
            }
        };
        let handle = texture.handle;
        self.obj.device.set(Some(texture));
        Some((handle, sampler))
    }
}
