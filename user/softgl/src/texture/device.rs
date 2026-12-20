//! Device copies of sampled textures. A copy follows the object until any
//! path that changes level storage drops it (Textures::edit and
//! attached_mut), so a handle never names stale texels.
use super::{BLEND, CLAMP, DECAL, Format, LINEAR, REPEAT, REPLACE, Sampler};
use crate::frame;
use deados_abi::graphics::frame as f;

const LEVELS: usize = f::MAX_LEVELS as usize;

impl Sampler<'_> {
    /// The fragment combine the device must apply for this environment
    /// and format. Texels are already expanded to RGBA (texture.rs
    /// Format::convert), so most formats share one mode.
    fn device_combine(&self) -> Option<u32> {
        Some(match (self.env, self.base.format) {
            (_, Format::Depth(_) | Format::Red) => return None,
            (REPLACE, Format::Rgb | Format::Luminance) => f::COMBINE_REPLACE_RGB,
            (REPLACE, Format::Alpha) => f::COMBINE_REPLACE_ALPHA,
            (REPLACE, _) => f::COMBINE_REPLACE,
            (DECAL, Format::Alpha) => f::COMBINE_COLOR,
            (DECAL, _) => f::COMBINE_DECAL,
            // The CPU keeps fragment RGB for alpha textures here.
            (BLEND, Format::Alpha) => return None,
            (BLEND, _) => f::COMBINE_BLEND,
            // Every other environment modulates on the CPU too.
            _ => f::COMBINE_MODULATE,
        })
    }

    fn device_sampler(&self) -> u32 {
        let o = self.obj;
        // GL_CLAMP clamps coordinates to [0, 1]: nearest filtering reads
        // the edge texel and only a linear footprint reaches the border
        // (Mesa makes the same choice for Intel).
        let nearest = o.min & 1 == 0 && o.mag != LINEAR;
        let wrap = |w: u32| match w {
            REPEAT => f::WRAP_REPEAT,
            CLAMP if !nearest => f::WRAP_BORDER,
            _ => f::WRAP_EDGE,
        };
        let mip = match o.min {
            0x2700 | 0x2701 => f::MIP_NEAREST,
            0x2702 | 0x2703 => f::MIP_LINEAR,
            _ => f::MIP_NONE,
        };
        wrap(o.wrap[0])
            | wrap(o.wrap[1]) << 2
            | if o.min & 1 != 0 { f::MIN_LINEAR } else { 0 }
            | if o.mag == LINEAR { f::MAG_LINEAR } else { 0 }
            | mip << f::MIP_SHIFT
    }

    /// Device handle, sampler word and combine mode, creating the copy on
    /// first use. None when the device cannot reproduce this sampler.
    pub(crate) fn device_binding(&self) -> Option<(u32, u32, u32)> {
        let combine = self.device_combine()?;
        if combine == f::COMBINE_COLOR {
            return Some((0, 0, combine));
        }
        let (handle, sampler) = self.device_texture()?;
        Some((handle, sampler, combine))
    }

    /// Device handle and sampler word for a shader read, which sees the
    /// same expanded texels. None when the device cannot sample it.
    pub(crate) fn device_texture(&self) -> Option<(u32, u32)> {
        let base = self.base;
        if matches!(base.format, Format::Depth(_) | Format::Red) {
            return None;
        }
        let max = f::MAX_SIDE as usize;
        if base.srgb() || base.size.iter().any(|&n| n == 0 || n > max) || self.last >= LEVELS {
            return None;
        }
        let levels = self.last + 1;
        let cached = self.obj.device.take();
        let texture = match cached {
            Some(t) if t.levels == levels as u32 => t,
            stale => {
                drop(stale);
                let mut pixels: [&[[u8; 4]]; LEVELS] = [&[]; LEVELS];
                for (n, dst) in pixels[..levels].iter_mut().enumerate() {
                    *dst = &self.level(n)?.pixels;
                }
                frame::create_texture(base.size, &pixels[..levels])?
            }
        };
        let handle = texture.handle;
        self.obj.device.set(Some(texture));
        Some((handle, self.device_sampler()))
    }
}
