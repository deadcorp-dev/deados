//! Context-local transform feedback objects. The generic buffer target and
//! the vertex assembly scratch space stay with the context on every bind.
use super::*;
use crate::query::VERTEX_STREAMS;

const TARGET: u32 = 0x8e22;
const PAUSED: u32 = 0x8e23;
const ACTIVE: u32 = 0x8e24;
const BINDING: u32 = 0x8e25;

pub(super) struct Recording {
    pub program: u32,
    pub mode: u32,
    pub count: i32,
    pub cursor: [usize; STREAMS],
}

#[derive(Default)]
pub(in crate::arrays) struct Object {
    pub name: u32,
    pub bindings: [IndexedBinding; STREAMS],
    pub(super) recording: Option<Recording>,
    pub(super) completed: Option<i32>,
}

impl Object {
    pub(in crate::arrays) fn active(&self) -> bool {
        self.recording.is_some()
    }

    pub(in crate::arrays) fn references(&self, slot: BufferSlot) -> bool {
        slot != 0 && self.bindings.iter().any(|b| b.slot == slot)
    }
}

impl Capture {
    fn object(&self, name: u32) -> Option<&Object> {
        if self.bound.name == name {
            Some(&self.bound)
        } else {
            self.inactive.iter().find(|o| o.name == name)
        }
    }

    fn object_mut(&mut self, name: u32) -> Option<&mut Object> {
        if self.bound.name == name {
            Some(&mut self.bound)
        } else {
            self.inactive.iter_mut().find(|o| o.name == name)
        }
    }

    fn select(&mut self, name: u32) -> Result<(), u32> {
        if name == self.bound.name {
            return Ok(());
        }
        // Switching away from zero parks the default object too. Returning
        // to it, including on deletion, never requires an allocation.
        if let Some(next) = self.inactive.iter_mut().find(|o| o.name == name) {
            core::mem::swap(&mut self.bound, next);
            return Ok(());
        }
        let i = self
            .reserved
            .iter()
            .position(|&id| id == name)
            .ok_or(INVALID_OPERATION)?;
        self.inactive.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
        self.reserved.swap_remove(i);
        let next = Object {
            name,
            ..Default::default()
        };
        self.inactive
            .push(core::mem::replace(&mut self.bound, next));
        Ok(())
    }
}

impl Context {
    pub fn gen_feedback_objects(
        &mut self,
        n: i32,
        create: bool,
        mut write: impl FnMut(usize, u32),
    ) {
        if !self.outside() {
            return;
        }
        if n < 0 {
            return self.error(INVALID_VALUE);
        }
        let c = &mut self.buffers.capture;
        let capacity = if create {
            c.inactive.try_reserve(n as usize)
        } else {
            c.reserved.try_reserve(n as usize)
        };
        if capacity.is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        let mut name = 0u32;
        for i in 0..n as usize {
            loop {
                let Some(next) = name.checked_add(1) else {
                    return self.error(OUT_OF_MEMORY);
                };
                name = next;
                if c.object(name).is_none() && !c.reserved.contains(&name) {
                    break;
                }
            }
            if create {
                c.inactive.push(Object {
                    name,
                    ..Default::default()
                });
            } else {
                c.reserved.push(name);
            }
            write(i, name);
        }
    }

    pub fn is_feedback_object(&mut self, name: u32) -> bool {
        self.outside() && name != 0 && self.buffers.capture.object(name).is_some()
    }

    pub fn bind_feedback_object(&mut self, target: u32, name: u32) {
        if !self.outside() {
            return;
        }
        if target != TARGET {
            return self.error(INVALID_ENUM);
        }
        if self.programs.capturing.is_some() {
            return self.error(INVALID_OPERATION);
        }
        if let Err(e) = self.buffers.capture.select(name) {
            self.error(e);
        }
    }

    pub fn delete_feedback_objects(&mut self, n: i32, mut read: impl FnMut(usize) -> u32) {
        if !self.outside() {
            return;
        }
        if n < 0 {
            return self.error(INVALID_VALUE);
        }
        // A paused object can be active even while another is bound. Reject
        // the complete request before detaching any of its buffer stores.
        let mut names = Vec::new();
        if names.try_reserve_exact(n as usize).is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        for i in 0..n as usize {
            let name = read(i);
            if name == 0 {
                continue;
            }
            if self
                .buffers
                .capture
                .object(name)
                .is_some_and(Object::active)
            {
                return self.error(INVALID_OPERATION);
            }
            names.push(name);
        }
        for name in names {
            let c = &mut self.buffers.capture;
            if let Some(i) = c.reserved.iter().position(|&id| id == name) {
                c.reserved.swap_remove(i);
                continue;
            }
            if c.bound.name == name
                && let Err(e) = c.select(0)
            {
                return self.error(e);
            }
            if let Some(i) = c.inactive.iter().position(|o| o.name == name) {
                let old = c.inactive.swap_remove(i);
                for b in old.bindings {
                    self.buffers.release_deleted(b.slot);
                }
            }
        }
    }

    pub fn pause_feedback(&mut self) {
        if self.outside() && self.programs.capturing.take().is_none() {
            self.error(INVALID_OPERATION);
        }
    }

    pub fn resume_feedback(&mut self) {
        if !self.outside() {
            return;
        }
        let Some(run) = &self.buffers.capture.bound.recording else {
            return self.error(INVALID_OPERATION);
        };
        if self.programs.capturing.is_some() || self.programs.current_id() != run.program {
            return self.error(INVALID_OPERATION);
        }
        self.programs.capturing = Some(run.mode);
    }

    fn feedback_state(&self, obj: &Object, key: u32) -> Option<i32> {
        match key {
            PAUSED => Some(i32::from(
                obj.active()
                    && (obj.name != self.buffers.capture.bound.name
                        || self.programs.capturing.is_none()),
            )),
            ACTIVE => Some(i32::from(obj.active())),
            _ => None,
        }
    }

    pub(crate) fn current_feedback_state(&self, key: u32) -> Option<i32> {
        let obj = &self.buffers.capture.bound;
        match key {
            BINDING => Some(obj.name as i32),
            0x8e70 => Some(STREAMS as i32),
            0x8e71 => Some(VERTEX_STREAMS as i32),
            _ => self.feedback_state(obj, key),
        }
    }

    pub fn feedback_query(
        &mut self,
        name: u32,
        key: u32,
        index: Option<u32>,
        wide: bool,
    ) -> Option<i64> {
        if !self.outside() {
            return None;
        }
        let Some(obj) = self.buffers.capture.object(name) else {
            self.error(INVALID_OPERATION);
            return None;
        };
        if let Some(i) = index {
            let Some(b) = obj.bindings.get(i as usize) else {
                self.error(INVALID_VALUE);
                return None;
            };
            match (key, wide) {
                (0x8c8f, false) => return Some(i64::from(self.buffers.name(b.slot))),
                (0x8c84, true) => return Some(b.start as i64),
                (0x8c85, true) => return Some(b.size as i64),
                _ => {}
            }
        } else if let Some(value) = self.feedback_state(obj, key) {
            return Some(i64::from(value));
        }
        self.error(INVALID_ENUM);
        None
    }

    pub fn feedback_buffer(
        &mut self,
        name: u32,
        index: u32,
        id: u32,
        range: Option<(isize, isize)>,
    ) {
        if !self.outside() {
            return;
        }
        let b = &mut self.buffers;
        let mut next = IndexedBinding::default();
        if id != 0 {
            let Some(slot) = b.lookup(id).filter(|&s| b.objects[s - 1].bound) else {
                return self.error(INVALID_VALUE);
            };
            next.slot = slot;
        }
        let Some(obj) = b.capture.object_mut(name) else {
            return self.error(INVALID_OPERATION);
        };
        if obj.active() {
            return self.error(INVALID_OPERATION);
        }
        let Some(binding) = obj.bindings.get_mut(index as usize) else {
            return self.error(INVALID_VALUE);
        };
        if let Some((start, size)) = range {
            if start < 0 || size <= 0 || (start | size) & 3 != 0 {
                return self.error(INVALID_VALUE);
            }
            if id != 0 {
                next.start = start as usize;
                next.size = size as usize;
            }
        }
        let old = core::mem::replace(binding, next);
        b.release_deleted(old.slot);
    }

    /// # Safety
    /// The current client vertex arrays must cover the last completed
    /// capture's vertex count and the supplied instance count.
    pub unsafe fn draw_feedback(
        &mut self,
        s: &mut Surface,
        mode: u32,
        name: u32,
        stream: u32,
        instances: i32,
    ) {
        if !self.outside() {
            return;
        }
        if stream >= VERTEX_STREAMS || instances < 0 {
            return self.error(INVALID_VALUE);
        }
        let Some(obj) = self.buffers.capture.object(name) else {
            return self.error(INVALID_VALUE);
        };
        let Some(count) = obj.completed else {
            return self.error(INVALID_OPERATION);
        };
        // OpenGL 4.6 section 13.3.3. Vertex shaders emit only to stream
        // zero. The source of vertex data is always the current array.
        let count = if stream == 0 { count } else { 0 };
        // SAFETY: the caller provides the same readable arrays as DrawArraysInstanced.
        unsafe { self.draw_instanced(s, mode, 0, count, None, instances) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleted_store_survives_parked_feedback_bindings_and_name_reuse() {
        let mut a = Context::new(8, 8);
        let mut b = Context::new(8, 8);
        a.bind_buffer(0x8c8e, 11);
        a.buffer_data(0x8c8e, 24, 0x88e8, |b| b.fill(17));
        let old = a.buffers.feedback;
        let mut name = 0;
        a.gen_feedback_objects(1, true, |_, id| name = id);
        a.feedback_buffer(name, 1, 11, Some((4, 8)));
        a.feedback_buffer(name, 2, 11, None);
        a.bind_buffer(0x8c8e, 0);
        // SAFETY: b is the sole owner until the second transfer.
        unsafe { a.transfer_shared(&mut b, false) };
        assert_eq!(b.buffers.objects[old - 1].parked, 2);
        b.delete_buffer(11);
        b.bind_buffer(0x8c8e, 11);
        b.buffer_data(0x8c8e, 8, 0x88e8, |b| b.fill(5));
        assert_ne!(b.buffers.feedback, old);
        unsafe { b.transfer_shared(&mut a, true) };
        drop(b);
        assert_eq!(a.buffers.objects[old - 1].parked, 0);
        a.feedback_buffer(name, 1, 11, None);
        assert_eq!(
            a.buffers.objects[old - 1].bytes.get(0..24).unwrap(),
            &[17; 24]
        );
        a.delete_feedback_objects(1, |_| name);
        assert_eq!(a.buffers.objects[old - 1].bytes.capacity(), 0);
        assert!(a.is_buffer(11));
        assert_eq!(a.take_error(), 0);
    }
}
