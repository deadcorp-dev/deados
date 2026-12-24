//! Match the external pixel type to the destination before reading
//! any client memory. Depth images retain the rasterizer's precision.
use super::{Context, Format, Image, Texture};
use alloc::vec::Vec;

// Keep both planes in the rasterizer's native representation. A depth-only
// subimage preserves stencil, even when the destination owns both planes.
type Planes<'a, T> = (&'a mut Vec<T>, Option<&'a mut Vec<u8>>);

pub(super) trait Texel: Sized {
    fn storage(image: &mut Image) -> Option<Planes<'_, Self>>;
    fn convert(self, format: Format) -> Self;
}

impl Texel for [u8; 4] {
    fn storage(image: &mut Image) -> Option<Planes<'_, Self>> {
        (image.depth_bits() == 0).then_some((&mut image.pixels, None))
    }
    fn convert(self, format: Format) -> Self {
        format.convert(self)
    }
}

impl Texel for f32 {
    fn storage(image: &mut Image) -> Option<Planes<'_, Self>> {
        let packed = image.stencil_bits() != 0;
        (image.depth_bits() != 0)
            .then_some((&mut image.depth, packed.then_some(&mut image.stencil)))
    }
    fn convert(self, format: Format) -> Self {
        let Format::Depth(bits) = format else {
            unreachable!()
        };
        crate::raster::quantize_depth(self.clamp(0., 1.), bits)
    }
}

impl Image {
    pub(super) fn reduce_depth(&self, size: [usize; 2]) -> Option<Image> {
        // Average the source footprint at full precision before rounding
        // to the level's storage format. Include the last row/column for
        // odd sizes, and keep singleton axes at one texel.
        let [w, h] = self.size;
        let mut depth = Vec::new();
        depth.try_reserve_exact(size[0] * size[1]).ok()?;
        for y in 0..size[1] {
            for x in 0..size[0] {
                let mut sum = 0f64;
                let mut count = 0;
                for j in y * h / size[1]..(y + 1) * h / size[1] {
                    for i in x * w / size[0]..(x + 1) * w / size[0] {
                        sum += self.depth[j * w + i] as f64;
                        count += 1;
                    }
                }
                depth.push(((sum / count as f64) as f32).convert(self.format));
            }
        }
        // The GL specification leaves generated stencil values undefined.
        let mut stencil = Vec::new();
        if self.stencil_bits() != 0 {
            stencil.try_reserve_exact(depth.len()).ok()?;
            stencil.resize(depth.len(), 0);
        }
        Some(Image {
            stencil,
            depth,
            ..Image::empty(size, self.format, self.internal)
        })
    }
}

impl Context {
    pub fn depth_image(
        &mut self,
        target: u32,
        level: i32,
        internal: i32,
        size: [i32; 2],
        border: i32,
        mut read: impl FnMut(usize, usize) -> f32,
    ) {
        self.define(target, level, internal, size, border, |x, y| {
            (read(x, y), None)
        });
    }

    pub fn depth_sub_image(
        &mut self,
        target: impl Into<Texture>,
        level: i32,
        offset: [i32; 2],
        size: [i32; 2],
        mut read: impl FnMut(usize, usize) -> f32,
    ) {
        self.update(target, level, offset, size, |x, y| (read(x, y), None));
    }

    pub fn packed_image(
        &mut self,
        target: u32,
        level: i32,
        internal: i32,
        size: [i32; 2],
        border: i32,
        mut read: impl FnMut(usize, usize) -> (f32, u8),
    ) {
        self.define(target, level, internal, size, border, |x, y| {
            let (z, s) = read(x, y);
            (z, Some(s))
        });
    }

    pub fn packed_sub_image(
        &mut self,
        target: impl Into<Texture>,
        level: i32,
        offset: [i32; 2],
        size: [i32; 2],
        mut read: impl FnMut(usize, usize) -> (f32, u8),
    ) {
        self.update(target, level, offset, size, |x, y| {
            let (z, s) = read(x, y);
            (z, Some(s))
        });
    }
}
