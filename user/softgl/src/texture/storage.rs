//! Immutable-format 1D and 2D textures. Build every level and plane before
//! replacing existing mutable storage, including framebuffer attachments.
use super::*;
use crate::framebuffer::{MAX_SAMPLES, storage_samples};

impl Object {
    // GL 4.6 section 8.14.3 clamps the effective range for immutable
    // storage. Parameter queries still expose the application's values.
    pub(super) fn level_range(&self) -> Option<(usize, usize)> {
        let first = self.base_level as usize;
        let last = self.max_level as usize;
        if self.immutable {
            let end = self.levels.len() - 1;
            let first = first.min(end);
            Some((first, last.clamp(first, end)))
        } else {
            (first <= last).then_some((first, last))
        }
    }
}

fn allocate<T: Clone>(plane: &mut Vec<T>, count: usize, value: T) -> Result<(), u32> {
    plane.try_reserve_exact(count).map_err(|_| OUT_OF_MEMORY)?;
    plane.resize(count, value);
    Ok(())
}

impl Image {
    fn storage(size: [usize; 2], internal: u32, samples: usize, fixed: bool) -> Result<Self, u32> {
        let format = match internal {
            0x8229 | 0x822b | 0x8051 | 0x8058 | 0x8c41 | 0x8c43 | 0x81a5 | 0x81a6 | 0x8cac
            | 0x88f0 | 0x8cad | 0x1903 | 0x8227 | 0x1907 | 0x1908 | 0x1902 | 0x84f9 => {
                Format::new(internal as i32).ok_or(INVALID_ENUM)?
            }
            _ if samples == 0 && compressed::block_format(internal).is_some() => {
                compressed::channels(internal)
            }
            _ => return Err(INVALID_ENUM),
        };
        let mut image = Self::empty(size, format, internal as i32);
        image.samples = samples;
        image.fixed_locations = fixed;
        let [w, h] = size;
        let count = w * h * samples.max(1);
        if image.depth_bits() != 0 {
            allocate(&mut image.depth, count, 1.)?;
            if image.stencil_bits() != 0 {
                allocate(&mut image.stencil, count, 0)?;
            }
        } else {
            allocate(&mut image.pixels, count, format.convert([0; 4]))?;
            if let Some(fmt) = compressed::block_format(internal) {
                let bytes = w.div_ceil(4) * h.div_ceil(4) * fmt.bytes();
                allocate(&mut image.blocks, bytes, 0)?;
                image.upload(fmt, [0; 2], size, |_, _| {});
            }
        }
        Ok(image)
    }
}

impl Context {
    pub fn texture_storage_1d(
        &mut self,
        texture: impl Into<Texture>,
        levels: i32,
        internal: u32,
        width: i32,
    ) {
        let Some(slot) = self.texture_slot(texture.into(), Some(TEXTURE_1D)) else {
            return;
        };
        if compressed::block_format(internal).is_some() {
            return self.error(INVALID_ENUM);
        }
        self.allocate_levels(slot, levels, internal, [width, 1], 0, true, true);
    }

    pub fn texture_storage(
        &mut self,
        texture: impl Into<Texture>,
        levels: i32,
        internal: u32,
        extent: [i32; 2],
    ) {
        let Some(slot) = self.plane_slot(texture.into()) else {
            return;
        };
        self.allocate_levels(slot, levels, internal, extent, 0, true, true);
    }

    pub fn multisample_storage(
        &mut self,
        texture: impl Into<Texture>,
        samples: i32,
        internal: u32,
        extent: [i32; 2],
        fixed: bool,
    ) {
        self.allocate_multisample(texture.into(), samples, internal, extent, fixed, true);
    }

    pub fn multisample_image(
        &mut self,
        target: u32,
        samples: i32,
        internal: u32,
        extent: [i32; 2],
        fixed: bool,
    ) {
        self.allocate_multisample(target.into(), samples, internal, extent, fixed, false);
    }

    fn allocate_multisample(
        &mut self,
        texture: Texture,
        samples: i32,
        internal: u32,
        extent: [i32; 2],
        fixed: bool,
        immutable: bool,
    ) {
        let Some(slot) = self.texture_slot(texture, Some(TEXTURE_2D_MULTISAMPLE)) else {
            return;
        };
        if !(1..=MAX_SAMPLES).contains(&samples) {
            return self.error(INVALID_VALUE);
        }
        self.allocate_levels(
            slot,
            1,
            internal,
            extent,
            storage_samples(samples),
            fixed,
            immutable,
        );
    }

    fn allocate_levels(
        &mut self,
        slot: objects::Slot,
        levels: i32,
        internal: u32,
        extent: [i32; 2],
        samples: usize,
        fixed: bool,
        immutable: bool,
    ) {
        if self.recording.is_some()
            || self.textures.object(slot).immutable
            || (immutable && slot.index.is_none())
        {
            return self.error(INVALID_OPERATION);
        }
        let mut size = extent.map(|v| v as usize);
        if levels < 1 || size.iter().any(|&v| v > MAX_SIZE || (immutable && v == 0)) {
            return self.error(INVALID_VALUE);
        }
        if immutable
            && matches!(
                internal,
                0x1903 | 0x8227 | 0x1907 | 0x1908 | 0x1902 | 0x84f9
            )
        {
            return self.error(INVALID_ENUM);
        }
        if immutable
            && (levels as u32 > size[0].max(size[1]).ilog2() + 1
                || slot.target == TEXTURE_RECTANGLE && levels > 1)
        {
            return self.error(INVALID_OPERATION);
        }
        let mut chain = Vec::new();
        if chain.try_reserve_exact(levels as usize).is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        for _ in 0..levels {
            match Image::storage(size, internal, samples, fixed) {
                Ok(image) => chain.push(Some(image)),
                Err(e) => return self.error(e),
            }
            size = size.map(|n| (n / 2).max(1));
        }
        let object = self.textures.edit(slot);
        object.levels = chain;
        object.immutable = immutable;
    }
}
