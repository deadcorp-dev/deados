//! A multisample texture has one level with an interleaved sample array
//! per texel. It shares the framebuffer layout and has no filter state.
use super::*;

impl Textures {
    fn multisample_object(&self, unit: usize) -> Option<&Object> {
        Some(
            self.current_ms
                .get(unit)?
                .map_or(&self.default_ms, |i| &self.objects[i]),
        )
    }

    pub(super) fn multisample_level(&self, unit: usize) -> Option<&Image> {
        self.multisample_object(unit)?.level(0)
    }

    pub(crate) fn multisample_binding(&self) -> u32 {
        self.multisample_object(self.unit).unwrap().id
    }

    pub(crate) fn multisample_size(&self, unit: usize) -> [usize; 2] {
        self.multisample_level(unit).map_or([0; 2], |im| im.size)
    }

    pub(crate) fn fetch_multisample(&self, unit: usize, xy: [i32; 2], sample: i32) -> Option<Rgba> {
        let im = self.multisample_level(unit)?;
        let [x, y] = xy.map(|v| v as usize);
        if x >= im.size[0] || y >= im.size[1] || sample as usize >= im.samples {
            return None;
        }
        let i = (y * im.size[0] + x) * im.samples + sample as usize;
        // An attached write target can own the plane during a draw.
        if im.depth_bits() != 0 {
            return Some([*im.depth.get(i)?, 0., 0., 1.]);
        }
        let mut bytes = *im.pixels.get(i)?;
        if im.format == Format::Rgb {
            bytes[3] = 255;
        }
        Some(if im.srgb() {
            crate::srgb::rgba(bytes)
        } else {
            F4::rgba(bytes).array()
        })
    }
}
