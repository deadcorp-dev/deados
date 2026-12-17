//! Capture the complete vertex outputs before clipping. Pending records
//! follow the four assembly slots, so a strip can reuse its last vertices.
use super::*;
use crate::shader::feedback::{COMPONENTS, STREAMS};

#[derive(Default)]
pub(super) struct Capture {
    pub bindings: [IndexedBinding; STREAMS],
    cursor: [usize; STREAMS],
    vertices: Vec<[u32; COMPONENTS]>,
}

impl Capture {
    pub fn references(&self, slot: BufferSlot) -> bool {
        slot != 0 && self.bindings.iter().any(|b| b.slot == slot)
    }
}

impl Buffers {
    pub(crate) fn feedback_query(&self, key: u32, index: usize) -> Option<i32> {
        let b = self.capture.bindings.get(index)?;
        Some(match key {
            0x8c8f => self.name(b.slot) as i32,
            0x8c84 => b.start as i32,
            0x8c85 => b.size as i32,
            _ => return None,
        })
    }

    fn destination(&self, i: usize, bytes: usize) -> Option<(usize, core::ops::Range<usize>)> {
        let b = self.capture.bindings[i];
        let index = b.slot.checked_sub(1)?;
        let object = self.objects.get(index)?;
        let cursor = self.capture.cursor[i];
        let end = cursor.checked_add(bytes)?;
        if object.mapping.is_some() || object.deleted || b.size != 0 && end > b.size {
            return None;
        }
        let range = b.start.checked_add(cursor)?..b.start.checked_add(end)?;
        (range.end <= object.bytes.len()).then_some((index, range))
    }

    fn append_primitive(&mut self, strides: [usize; STREAMS], order: &[usize]) -> bool {
        // Check every stream first. Overflow must not consume space or
        // write even one component in a different stream.
        let mut ranges = core::array::from_fn::<_, STREAMS, _>(|_| (0, 0..0));
        for (i, &stride) in strides.iter().enumerate() {
            if stride == 0 {
                break;
            }
            let Some(dst) = self.destination(i, 4 * stride * order.len()) else {
                return false;
            };
            ranges[i] = dst;
        }
        let mut base = 0;
        for (i, (index, range)) in ranges.into_iter().enumerate() {
            let stride = strides[i];
            if stride == 0 {
                break;
            }
            self.capture.cursor[i] += range.len();
            let dst = &mut self.objects[index].bytes[range];
            for (record, &slot) in dst.chunks_exact_mut(4 * stride).zip(order) {
                let src = &self.capture.vertices[slot][base..base + stride];
                for (bytes, word) in record.chunks_exact_mut(4).zip(src) {
                    bytes.copy_from_slice(&word.to_le_bytes());
                }
            }
            base += stride;
        }
        true
    }
}

impl Context {
    pub(super) fn bind_feedback_buffer(
        &mut self,
        index: u32,
        id: u32,
        range: Option<(isize, isize)>,
    ) {
        if self.programs.capturing.is_some() {
            return self.error(INVALID_OPERATION);
        }
        if index as usize >= STREAMS {
            return self.error(INVALID_VALUE);
        }
        let mut binding = IndexedBinding::default();
        if id != 0 {
            let Some(slot) = self.buffers.lookup(id) else {
                return self.error(INVALID_OPERATION);
            };
            binding.slot = slot;
            let object = &mut self.buffers.objects[slot - 1];
            if let Some((offset, size)) = range {
                if offset < 0
                    || size <= 0
                    || (offset | size) & 3 != 0
                    || offset as usize + size as usize > object.bytes.len()
                {
                    return self.error(INVALID_VALUE);
                }
                binding.start = offset as usize;
                binding.size = size as usize;
            }
            object.bound = true;
        }
        self.buffers.feedback = binding.slot;
        self.buffers.capture.bindings[index as usize] = binding;
    }

    pub fn begin_feedback(&mut self, mode: u32) {
        if !self.outside() {
            return;
        }
        if !matches!(mode, 0 | 1 | 4) {
            return self.error(INVALID_ENUM);
        }
        if self.programs.capturing.is_some() {
            return self.error(INVALID_OPERATION);
        }
        let Some(exe) = self.programs.active() else {
            return self.error(INVALID_OPERATION);
        };
        let strides = exe.feedback_strides();
        self.buffers.capture.cursor = [0; STREAMS];
        if strides[0] == 0
            || strides
                .iter()
                .enumerate()
                .any(|(i, &n)| n > 0 && self.buffers.destination(i, 0).is_none())
        {
            return self.error(INVALID_OPERATION);
        }
        let records = &mut self.buffers.capture.vertices;
        if records.is_empty() {
            if records.try_reserve_exact(4).is_err() {
                return self.error(OUT_OF_MEMORY);
            }
            records.resize(4, [0; COMPONENTS]);
        }
        self.programs.capturing = Some(mode);
    }

    pub fn end_feedback(&mut self) {
        if self.outside() && self.programs.capturing.take().is_none() {
            self.error(INVALID_OPERATION);
        }
    }

    pub(crate) fn feedback_draw(&self, mode: u32) -> bool {
        if self.programs.active().is_some_and(|e| e.vertex_only)
            && self.flags & crate::state::DISCARD == 0
        {
            return false;
        }
        let Some(capture) = self.programs.capturing else {
            return true;
        };
        let Some(exe) = self.programs.active() else {
            return false;
        };
        matches!((capture, mode), (0, 0) | (1, 1..=3) | (4, 4..=6))
            && exe
                .feedback_strides()
                .iter()
                .enumerate()
                .all(|(i, &n)| n == 0 || self.buffers.destination(i, 0).is_some())
    }

    pub(crate) fn feedback_vertex(&mut self) {
        if self.programs.capturing.is_some()
            && let Some(exe) = self.programs.active()
        {
            let records = &mut self.buffers.capture.vertices;
            exe.feedback_vertex(&mut records[self.used]);
            if self.primitive == 2 && self.used == 0 {
                records[3] = records[0];
            }
        }
    }

    pub(crate) fn feedback_keep(&mut self, slot: usize, src: usize) {
        if self.programs.capturing.is_some() {
            self.buffers.capture.vertices[slot] = self.buffers.capture.vertices[src];
        }
    }

    pub(crate) fn rasterize_primitive(&mut self, order: &[usize]) -> bool {
        let written = self.programs.capturing.is_some()
            && self
                .programs
                .active()
                .is_some_and(|e| self.buffers.append_primitive(e.feedback_strides(), order));
        self.queries.primitive(written);
        self.flags & crate::state::DISCARD == 0
    }
}
