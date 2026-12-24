//! Capture the complete vertex outputs before clipping. Pending records
//! follow the four assembly slots, so a strip can reuse its last vertices.
use super::*;
use crate::shader::feedback::{COMPONENTS, STREAMS};

mod objects;
use objects::{Object, Recording};

#[derive(Default)]
pub(super) struct Capture {
    pub bound: Object,
    pub inactive: Vec<Object>,
    reserved: Vec<u32>,
    // Primitive assembly cannot straddle a bind, pause or resume.
    vertices: Vec<[u32; COMPONENTS]>,
}

impl Capture {
    pub fn objects(&self) -> impl Iterator<Item = &Object> {
        self.inactive.iter().chain([&self.bound])
    }
}

impl Buffers {
    fn destination(&self, i: usize, bytes: usize) -> Option<(usize, core::ops::Range<usize>)> {
        let b = self.capture.bound.bindings[i];
        let index = b.slot.checked_sub(1)?;
        let object = self.objects.get(index)?;
        let cursor = self
            .capture
            .bound
            .recording
            .as_ref()
            .map_or(0, |run| run.cursor[i]);
        let end = cursor.checked_add(bytes)?;
        if object.busy() || b.size != 0 && end > b.size {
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
        let Some(run) = &mut self.capture.bound.recording else {
            return false;
        };
        let Some(next) = run.count.checked_add(order.len() as i32) else {
            return false;
        };
        run.count = next;
        let mut base = 0;
        for (i, (index, range)) in ranges.into_iter().enumerate() {
            let stride = strides[i];
            if stride == 0 {
                break;
            }
            run.cursor[i] += range.len();
            let dst = self.objects[index].bytes.get_mut(range).unwrap();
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
    pub fn begin_feedback(&mut self, mode: u32) {
        if !self.outside() {
            return;
        }
        if !matches!(mode, 0 | 1 | 4) {
            return self.error(INVALID_ENUM);
        }
        if self.buffers.capture.bound.active() {
            return self.error(INVALID_OPERATION);
        }
        let Some(exe) = self.programs.active() else {
            return self.error(INVALID_OPERATION);
        };
        let strides = exe.feedback_strides();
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
        self.buffers.capture.bound.recording = Some(Recording {
            program: self.programs.start_feedback(mode),
            mode,
            count: 0,
            cursor: [0; STREAMS],
        });
    }

    pub fn end_feedback(&mut self) {
        if !self.outside() {
            return;
        }
        let obj = &mut self.buffers.capture.bound;
        let Some(run) = &obj.recording else {
            return self.error(INVALID_OPERATION);
        };
        // Ending a paused capture first resumes it implicitly.
        if run.program != self.programs.current_id() {
            return self.error(INVALID_OPERATION);
        }
        obj.completed = Some(run.count);
        self.programs.capturing = None;
        self.programs.release_feedback(run.program);
        obj.recording = None;
    }

    pub(crate) fn release_feedback_programs(&mut self) {
        for obj in self.buffers.capture.objects() {
            if let Some(run) = &obj.recording {
                self.programs.release_feedback(run.program);
            }
        }
    }

    pub(crate) fn feedback_draw(&self, mode: u32) -> bool {
        if self.programs.active_compute().is_some() {
            return false;
        }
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
        matches!((capture, mode), (0, 0) | (1, 1..=3) | (4, 4..=9))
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
        if self.programs.capturing.is_some()
            && let Some(exe) = self.programs.active()
        {
            let strides = exe.feedback_strides();
            // Compatibility profile section 13.3.2. Split a quad only
            // for feedback. The rasterizer still receives one polygon
            // with its original provoking vertex and boundary edges.
            if let &[a, b, c, d] = order {
                self.queries.generated(2);
                for tri in [[a, b, c], [a, c, d]] {
                    self.queries
                        .captured(self.buffers.append_primitive(strides, &tri));
                }
            } else {
                self.queries.generated(1);
                self.queries
                    .captured(self.buffers.append_primitive(strides, order));
            }
        } else {
            self.queries.generated(1);
        }
        self.flags & crate::state::DISCARD == 0
    }
}
