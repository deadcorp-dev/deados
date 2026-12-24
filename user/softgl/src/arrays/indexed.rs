//! Indexed bindings for uniform, shader storage, atomic counter and
//! transform feedback buffers. The general target is context state too.
use super::*;

impl Buffers {
    pub(super) fn indexed_target(
        &mut self,
        target: u32,
    ) -> Result<(&mut BufferSlot, &mut [IndexedBinding]), u32> {
        Ok(match target {
            0x8a11 => (&mut self.uniform, &mut self.uniforms),
            0x90d2 => (&mut self.storage, &mut self.storage_ranges),
            0x92c0 => (&mut self.counter, &mut self.counter_ranges),
            0x8c8e => (&mut self.feedback, &mut self.capture.bound.bindings),
            _ => return Err(INVALID_ENUM),
        })
    }

    pub(crate) fn indexed_value(&self, key: u32, i: usize) -> Option<i64> {
        let binding = match key {
            0x8a28..=0x8a2a => self.uniforms.get(i)?,
            0x90d3..=0x90d5 => self.storage_ranges.get(i)?,
            0x92c1..=0x92c3 => self.counter_ranges.get(i)?,
            0x8c84 | 0x8c85 | 0x8c8f => self.capture.bound.bindings.get(i)?,
            _ => return None,
        };
        Some(match key {
            0x8a29 | 0x90d4 | 0x92c2 | 0x8c84 => binding.start as i64,
            0x8a2a | 0x90d5 | 0x92c3 | 0x8c85 => binding.size as i64,
            _ => i64::from(self.name(binding.slot)),
        })
    }

    fn set_indexed(
        &mut self,
        target: u32,
        index: usize,
        id: u32,
        range: Option<(isize, isize)>,
        multi: bool,
    ) -> Result<(), u32> {
        let mut binding = IndexedBinding::default();
        if id != 0 {
            binding.slot = self.lookup(id).ok_or(INVALID_OPERATION)?;
            // Multi-bind cannot create an object from a reserved name.
            if multi && !self.objects[binding.slot - 1].bound {
                return Err(INVALID_OPERATION);
            }
        }
        if let Some((start, size)) = range {
            let alignment = match target {
                0x8a11 => UNIFORM_ALIGNMENT,
                0x90d2 => STORAGE_ALIGNMENT,
                _ => 4,
            };
            if start < 0
                || (multi || id != 0)
                    && (size <= 0
                        || start as usize % alignment != 0
                        || target == 0x8c8e && size & 3 != 0)
            {
                return Err(INVALID_VALUE);
            }
            // A buffer may be allocated or resized later. Consumers
            // also check the live store before accessing this range.
            if id != 0 {
                binding.start = start as usize;
                binding.size = size as usize;
            }
        }
        if id != 0 {
            self.objects[binding.slot - 1].bound = true;
        }
        let (general, points) = self.indexed_target(target)?;
        let old = core::mem::replace(&mut points[index], binding);
        if !multi {
            let previous = core::mem::replace(general, binding.slot);
            self.release_deleted(previous);
        }
        self.release_deleted(old.slot);
        Ok(())
    }
}

impl Context {
    fn binding_limit(&mut self, target: u32) -> Result<usize, u32> {
        if target == 0x8c8e && self.buffers.capture.bound.active() {
            return Err(INVALID_OPERATION);
        }
        Ok(self.buffers.indexed_target(target)?.1.len())
    }

    pub fn bind_indexed_buffer(
        &mut self,
        target: u32,
        index: u32,
        id: u32,
        range: Option<(isize, isize)>,
    ) {
        if !self.outside() {
            return;
        }
        match self.binding_limit(target) {
            Err(e) => return self.error(e),
            Ok(limit) if index as usize >= limit => return self.error(INVALID_VALUE),
            _ => {}
        }
        if let Err(e) = self
            .buffers
            .set_indexed(target, index as usize, id, range, false)
        {
            self.error(e);
        }
    }

    pub fn bind_indexed_buffers(
        &mut self,
        target: u32,
        first: u32,
        count: i32,
        mut read: impl FnMut(usize) -> (u32, Option<(isize, isize)>),
    ) {
        if !self.outside() {
            return;
        }
        let limit = match self.binding_limit(target) {
            Ok(limit) => limit,
            Err(e) => return self.error(e),
        };
        if count < 0 {
            return self.error(INVALID_VALUE);
        }
        let first = first as usize;
        if first > limit || count as usize > limit - first {
            return self.error(INVALID_OPERATION);
        }
        // OpenGL 4.6 section 6.1 checks the whole span before reading
        // the arrays, then updates each valid entry independently.
        for j in 0..count as usize {
            let (id, range) = read(j);
            if let Err(e) = self.buffers.set_indexed(target, first + j, id, range, true) {
                self.error(e);
            }
        }
    }
}
