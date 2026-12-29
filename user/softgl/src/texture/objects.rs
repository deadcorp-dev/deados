//! Texture commands use either the active unit's binding or an existing
//! object name. Resolve once per command, without borrowing a binding
//! from another unit or changing a parked share group's references.
use super::*;

#[derive(Clone, Copy)]
pub enum Texture {
    Bound(u32),
    Named(u32),
}

impl From<u32> for Texture {
    fn from(target: u32) -> Self {
        Self::Bound(target)
    }
}

// Valid until the next insertion or removal in the sorted name table.
#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub(super) target: u32,
    pub(super) index: Option<usize>,
}

impl Textures {
    pub(super) fn resolve(&self, texture: Texture) -> Result<Slot, u32> {
        Ok(match texture {
            Texture::Bound(target) => {
                let index = match target {
                    TEXTURE_BUFFER => self.current_buffer[self.unit],
                    TEXTURE_1D => self.current_line[self.unit],
                    TEXTURE_RECTANGLE => self.current_rect[self.unit],
                    TEXTURE_2D => self.current[self.unit],
                    TEXTURE_2D_MULTISAMPLE => self.current_ms[self.unit],
                    _ => return Err(INVALID_ENUM),
                };
                Slot { target, index }
            }
            Texture::Named(id) => {
                let i = self.lookup(id).map_err(|_| INVALID_OPERATION)?;
                let target = self.objects[i].target;
                if target == 0 {
                    return Err(INVALID_OPERATION);
                }
                Slot {
                    target,
                    index: Some(i),
                }
            }
        })
    }

    pub(super) fn object(&self, slot: Slot) -> &Object {
        match slot.index {
            Some(i) => &self.objects[i],
            None if slot.target == TEXTURE_2D => &self.default,
            None if slot.target == TEXTURE_1D => &self.default_line,
            None if slot.target == TEXTURE_RECTANGLE => &self.default_rect,
            None if slot.target == TEXTURE_BUFFER => &self.default_buffer,
            None => &self.default_ms,
        }
    }

    pub(super) fn object_mut(&mut self, slot: Slot) -> &mut Object {
        match slot.index {
            Some(i) => &mut self.objects[i],
            None if slot.target == TEXTURE_2D => &mut self.default,
            None if slot.target == TEXTURE_1D => &mut self.default_line,
            None if slot.target == TEXTURE_RECTANGLE => &mut self.default_rect,
            None if slot.target == TEXTURE_BUFFER => &mut self.default_buffer,
            None => &mut self.default_ms,
        }
    }

    pub(super) fn edit(&mut self, slot: Slot) -> &mut Object {
        self.images.invalidate(self.object(slot).serial);
        let object = self.object_mut(slot);
        object.device.set(None);
        object
    }
}

impl Context {
    pub(super) fn texture_slot(&mut self, texture: Texture, target: Option<u32>) -> Option<Slot> {
        if !self.outside() {
            return None;
        }
        let error = match self.textures.resolve(texture) {
            Ok(slot) if target.is_none_or(|t| t == slot.target) => return Some(slot),
            Ok(_) if matches!(texture, Texture::Named(_)) => INVALID_OPERATION,
            Ok(_) => INVALID_ENUM,
            Err(e) => e,
        };
        self.error(error);
        None
    }

    // Commands applying to ordinary targets still exclude
    // multisample images and buffer views. A named command reports a target mismatch
    // as INVALID_OPERATION, while a bound call takes a target enum.
    pub(super) fn ordinary_slot(&mut self, texture: Texture) -> Option<Slot> {
        let slot = self.texture_slot(texture, None)?;
        if !matches!(slot.target, TEXTURE_1D | TEXTURE_RECTANGLE | TEXTURE_2D) {
            self.error(match texture {
                Texture::Bound(_) => INVALID_ENUM,
                Texture::Named(_) => INVALID_OPERATION,
            });
            return None;
        }
        Some(slot)
    }

    pub fn texture_target(&mut self, texture: Texture) -> Option<u32> {
        Some(self.texture_slot(texture, None)?.target)
    }

    // Rectangle and 2D textures share two-dimensional pixel transfers.
    // Keep exact targets for commands such as compressed image replacement.
    pub(super) fn plane_slot(&mut self, texture: Texture) -> Option<Slot> {
        let slot = self.ordinary_slot(texture)?;
        if slot.target == TEXTURE_1D {
            self.error(match texture {
                Texture::Bound(_) => INVALID_ENUM,
                Texture::Named(_) => INVALID_OPERATION,
            });
            return None;
        }
        Some(slot)
    }

    pub fn image_target_matches(&mut self, texture: Texture, target: u32) -> bool {
        if target == TEXTURE_2D {
            self.plane_slot(texture).is_some()
        } else {
            self.texture_slot(texture, Some(target)).is_some()
        }
    }

    pub fn create_textures(&mut self, target: u32, count: usize, emit: impl FnMut(usize, u32)) {
        if !matches!(
            target,
            TEXTURE_1D | TEXTURE_RECTANGLE | TEXTURE_2D | TEXTURE_2D_MULTISAMPLE | TEXTURE_BUFFER
        ) {
            return self.error(INVALID_ENUM);
        }
        self.reserve_textures(target, count, emit);
    }

    fn set_unit(&mut self, unit: usize, slot: Slot) {
        let t = &mut self.textures;
        let binding = match slot.target {
            TEXTURE_BUFFER => &mut t.current_buffer[unit],
            TEXTURE_1D => &mut t.current_line[unit],
            TEXTURE_RECTANGLE => &mut t.current_rect[unit],
            TEXTURE_2D => &mut t.current[unit],
            _ => &mut t.current_ms[unit],
        };
        if let Some(old) = core::mem::replace(binding, slot.index)
            && t.objects[old].deleted
        {
            let serial = t.objects[old].serial;
            self.release_texture(serial);
        }
    }

    pub(super) fn bind_slot(&mut self, target: u32, index: Option<usize>) {
        self.set_unit(self.textures.unit, Slot { target, index });
    }

    pub fn bind_texture_unit(&mut self, unit: u32, id: u32) {
        if !self.outside() {
            return;
        }
        let unit = unit as usize;
        if unit >= self.textures.current.len() {
            return self.error(INVALID_VALUE);
        }
        if id == 0 {
            for target in [
                TEXTURE_1D,
                TEXTURE_RECTANGLE,
                TEXTURE_2D,
                TEXTURE_2D_MULTISAMPLE,
                TEXTURE_BUFFER,
            ] {
                self.set_unit(
                    unit,
                    Slot {
                        target,
                        index: None,
                    },
                );
            }
        } else if let Some(slot) = self.texture_slot(Texture::Named(id), None) {
            self.set_unit(unit, slot);
        }
    }

    pub fn bind_textures(&mut self, first: u32, count: i32, mut name: impl FnMut(usize) -> u32) {
        if !self.outside() {
            return;
        }
        if count < 0 {
            return self.error(INVALID_VALUE);
        }
        let limit = self.textures.current.len() as u32;
        if first > limit || count as u32 > limit - first {
            return self.error(INVALID_OPERATION);
        }
        // Bad names affect only their unit. Releasing a retired generation
        // can move other objects between consecutive bindings.
        for i in 0..count as u32 {
            self.bind_texture_unit(first + i, name(i as usize));
        }
    }
}
