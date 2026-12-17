//! Context-local vertex array objects. Only the element binding travels
//! with the descriptors. ARRAY_BUFFER is captured at pointer setup time.
use super::{
    Array, Attribute, Buffer, BufferSlot, Buffers, Context, INVALID_ENUM, INVALID_OPERATION,
    INVALID_VALUE, OUT_OF_MEMORY,
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct VertexArray {
    pub name: u32,
    pub fixed: [Array; 4],
    pub element: BufferSlot,
    pub(super) attributes: [Attribute; 16],
}

impl VertexArray {
    pub(super) fn inputs(&self) -> impl Iterator<Item = &Array> {
        self.fixed
            .iter()
            .chain(self.attributes.iter().map(|a| &a.array))
    }

    fn references(&self, slot: BufferSlot) -> bool {
        self.element == slot || self.inputs().any(|a| a.buffer == slot)
    }
}

impl Buffers {
    pub(super) fn accepts_pointer(&self, ptr: *const u8) -> bool {
        self.active.name == 0 || self.array != 0 || ptr.is_null()
    }

    // Deletion detaches the current bindings immediately. Other arrays
    // keep the store alive even for attributes that are currently disabled.
    pub(super) fn release_deleted(&mut self, slot: BufferSlot) {
        if slot != 0
            && self.objects[slot - 1].deleted
            && !self.active.references(slot)
            && !self.inactive.iter().any(|vao| vao.references(slot))
        {
            self.objects[slot - 1] = Buffer::default();
        }
    }

    fn has_array(&self, name: u32) -> bool {
        self.active.name == name || self.inactive.iter().any(|a| a.name == name)
    }

    fn select(&mut self, name: u32) -> Result<(), u32> {
        if self.active.name == name {
            return Ok(());
        }
        if let Some(array) = self.inactive.iter_mut().find(|a| a.name == name) {
            core::mem::swap(&mut self.active, array);
            return Ok(());
        }
        // The default array always exists. Its first switch out saves it
        // alongside the other inactive arrays, so returning to it cannot fail.
        let i = self
            .reserved
            .iter()
            .position(|&id| id == name)
            .ok_or(INVALID_OPERATION)?;
        self.inactive.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
        self.reserved.swap_remove(i);
        let array = VertexArray {
            name,
            ..Default::default()
        };
        self.inactive
            .push(core::mem::replace(&mut self.active, array));
        Ok(())
    }
}

impl Context {
    pub fn gen_vertex_arrays(&mut self, count: i32, mut write: impl FnMut(usize, u32)) {
        if !self.outside() {
            return;
        }
        if count < 0 {
            return self.error(INVALID_VALUE);
        }
        let buffers = &mut self.buffers;
        if buffers.reserved.try_reserve(count as usize).is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        let mut name = 0u32;
        for i in 0..count as usize {
            loop {
                let Some(next) = name.checked_add(1) else {
                    return self.error(OUT_OF_MEMORY);
                };
                name = next;
                if !buffers.has_array(name) && !buffers.reserved.contains(&name) {
                    break;
                }
            }
            buffers.reserved.push(name);
            write(i, name);
        }
    }

    pub fn bind_vertex_array(&mut self, name: u32) {
        if !self.outside() {
            return;
        }
        if let Err(e) = self.buffers.select(name) {
            self.error(e);
        }
    }

    pub fn is_vertex_array(&mut self, name: u32) -> bool {
        self.outside() && name != 0 && self.buffers.has_array(name)
    }

    pub fn delete_vertex_arrays(&mut self, count: i32, mut read: impl FnMut(usize) -> u32) {
        if !self.outside() {
            return;
        }
        if count < 0 {
            return self.error(INVALID_VALUE);
        }
        let buffers = &mut self.buffers;
        for i in 0..count as usize {
            let name = read(i);
            if name == 0 {
                continue;
            }
            if let Some(j) = buffers.reserved.iter().position(|&id| id == name) {
                buffers.reserved.swap_remove(j);
                continue;
            }
            if name == buffers.active.name {
                if let Err(e) = buffers.select(0) {
                    return self.error(e);
                }
            }
            if let Some(j) = buffers.inactive.iter().position(|a| a.name == name) {
                let removed = buffers.inactive.swap_remove(j);
                buffers.release_deleted(removed.element);
                for a in removed.inputs() {
                    buffers.release_deleted(a.buffer);
                }
            }
        }
    }

    fn attribute(&mut self, index: u32) -> Option<Attribute> {
        if !self.outside() {
            return None;
        }
        let a = self.buffers.active.attributes.get(index as usize).copied();
        if a.is_none() {
            self.error(INVALID_VALUE);
        }
        a
    }

    pub fn current_attrib(&mut self, index: u32) -> Option<[f32; 4]> {
        if !self.outside() {
            return None;
        }
        // OpenGL 3.0 compatibility vertex submission has no current
        // position. Attribute zero emits a vertex instead.
        if index == 0 {
            self.error(INVALID_OPERATION);
            return None;
        }
        let value = self.generic.get(index as usize).copied();
        if value.is_none() {
            self.error(INVALID_VALUE);
        }
        value
    }

    pub fn attrib_divisor(&mut self, index: u32, divisor: u32) {
        if self.attribute(index).is_some() {
            self.buffers.active.attributes[index as usize].divisor = divisor;
        }
    }

    pub fn attrib_parameter(&mut self, index: u32, name: u32) -> Option<i32> {
        let a = self.attribute(index)?;
        match name {
            0x88fe => Some(a.divisor as i32),
            0x8622 => Some(a.array.enabled as i32),
            0x8623 => Some(a.array.count as i32),
            0x8624 => Some(a.stride),
            0x8625 => Some(a.array.kind as i32),
            0x886a => Some(a.normalized as i32),
            0x889f => Some(self.buffers.name(a.array.buffer) as i32),
            0x88fd => Some(0), // VertexAttribPointer always converts to floating point.
            _ => {
                self.error(INVALID_ENUM);
                None
            }
        }
    }

    pub fn attrib_pointer_value(&mut self, index: u32, name: u32) -> Option<*const u8> {
        let a = self.attribute(index)?;
        if name != 0x8645 {
            self.error(INVALID_ENUM);
            return None;
        }
        Some(a.array.ptr)
    }
}
