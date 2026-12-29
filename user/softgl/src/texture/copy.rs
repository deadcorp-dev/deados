//! OpenGL 4.6 compatibility, section 8.6. A copy reads the selected
//! framebuffer at execution. It never uses client pixel buffer bindings.
use super::*;
use crate::framebuffer::Access;

impl Image {
    fn copy_access(&self) -> Access {
        if self.stencil_bits() != 0 {
            Access::ReadPacked
        } else if self.depth_bits() != 0 {
            Access::ReadDepth
        } else {
            Access::ReadColor
        }
    }
}

impl Context {
    /// Only a whole linear RGB or RGBA level can adopt the window copy.
    /// The window has opaque alpha. Other formats require conversion.
    fn window_copy(
        &self,
        s: &mut Surface,
        image: &Image,
        origin: [i32; 2],
    ) -> Result<Option<Capture>, u32> {
        if self.targets.read != 0
            || self.state.read == 0
            || image.srgb()
            || !matches!(image.format, Format::Rgb | Format::Rgba)
        {
            return Ok(None);
        }
        let source = s
            .window_source(origin, image.size, true)
            .map_err(|_| INVALID_OPERATION)?;
        Ok(source.and_then(|(api, src)| Capture::new(api, src, image.size)))
    }

    pub(crate) fn copy_image(
        &mut self,
        s: &mut Surface,
        target: u32,
        level: i32,
        internal: u32,
        [x, y, w, h]: [i32; 4],
        border: i32,
    ) {
        let Some(slot) = self.ordinary_slot(target.into()) else {
            return;
        };
        if compressed::block_format(internal).is_some() {
            return self.error(INVALID_OPERATION);
        }
        let Some(format) = Format::new(internal as i32).filter(|_| internal > 4) else {
            return self.error(INVALID_ENUM);
        };
        let n = level as usize;
        if !valid_extent(n, [w, h], border)
            || slot.target == TEXTURE_RECTANGLE && n != 0
            || slot.target == TEXTURE_1D && h != 1
        {
            return self.error(INVALID_VALUE);
        }
        if self.textures.object(slot).immutable {
            return self.error(INVALID_OPERATION);
        }
        let mut image = Image::empty([w as usize, h as usize], format, internal as i32);
        let access = image.copy_access();
        if access == Access::ReadColor && image.srgb() != self.read_srgb() {
            return self.error(INVALID_OPERATION);
        }
        match self.window_copy(s, &image, [x, y]) {
            Err(code) => return self.error(code),
            Ok(Some(copy)) => image.capture = Some(copy),
            Ok(None) => {
                let u = |i: usize| x.saturating_add(i as i32);
                let v = |j: usize| y.saturating_add(j as i32);
                let mut ready = false;
                self.with_target(s, access, |c, source| {
                    let result = if access == Access::ReadColor {
                        image.populate(|i, j| (source.rgba(u(i), v(j)), None))
                    } else {
                        image.populate(|i, j| {
                            (
                                source.depth_at(u(i), v(j)),
                                (access == Access::ReadPacked)
                                    .then(|| source.stencil_at(u(i), v(j))),
                            )
                        })
                    };
                    match result {
                        Ok(()) => ready = true,
                        Err(code) => c.error(code),
                    }
                });
                if !ready {
                    return;
                }
            }
        }
        // Return borrowed attachment storage before replacing a level.
        self.replace_level(slot, n, image);
    }

    pub fn copy_sub_image(
        &mut self,
        s: &mut Surface,
        target: impl Into<Texture>,
        level: i32,
        offset: [i32; 2],
        origin: [i32; 2],
        size: [i32; 2],
    ) {
        let target = target.into();
        let Some(slot) = self.ordinary_slot(target) else {
            return;
        };
        if level as usize >= LEVELS
            || slot.target == TEXTURE_RECTANGLE && level != 0
            || offset.iter().chain(&size).any(|&v| v < 0)
        {
            return self.error(INVALID_VALUE);
        }
        let Some(image) = self.textures.object(slot).level(level as usize) else {
            return self.error(INVALID_OPERATION);
        };
        if !image.blocks.is_empty() || !image.resident() {
            return self.error(INVALID_OPERATION);
        }
        if (0..2).any(|i| offset[i] as usize + size[i] as usize > image.size[i]) {
            return self.error(INVALID_VALUE);
        }
        let dims = size.map(|n| n as usize);
        if self.targets.read == 0
            && self.state.read != 0
            && let Some(copy) = image.capture.as_ref().filter(|c| c.writable())
        {
            // Switching targets submits earlier users before the patch.
            // Invalidate cached texture copies only after recording succeeds.
            match s.window_source(origin, dims, true) {
                Ok(Some((_, src))) => {
                    if copy.draw(src, image.size, offset.map(|n| n as usize), dims) {
                        self.textures.edit(slot);
                        return;
                    }
                }
                Ok(None) => {}
                Err(()) => return self.error(INVALID_OPERATION),
            }
        } else if offset == [0, 0] && dims == image.size {
            match self.window_copy(s, image, origin) {
                Ok(Some(copy)) => {
                    let mut replacement = Image::empty(image.size, image.format, image.internal);
                    replacement.capture = Some(copy);
                    return self.replace_level(slot, level as usize, replacement);
                }
                Ok(None) => {}
                Err(code) => return self.error(code),
            }
        }
        let access = image.copy_access();
        let u = |i: usize| origin[0].saturating_add(i as i32);
        let v = |j: usize| origin[1].saturating_add(j as i32);
        self.with_target(s, access, |c, source| {
            if access == Access::ReadColor {
                c.write_region(target, level, offset, size, |x, y| {
                    (source.rgba(u(x), v(y)), None)
                });
            } else {
                c.write_region(target, level, offset, size, |x, y| {
                    (
                        source.depth_at(u(x), v(y)),
                        (access == Access::ReadPacked).then(|| source.stencil_at(u(x), v(y))),
                    )
                });
            }
        })
    }
}
