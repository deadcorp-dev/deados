//! OpenGL indirect records are four native 32-bit words for arrays and
//! five for elements. Only the indexed base vertex is signed.
use super::{
    Context, DrawParameters, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, Surface, width,
};

impl Context {
    fn indirect_count(&self, offset: isize, limit: i32) -> Result<i32, u32> {
        if offset & 3 != 0 {
            return Err(INVALID_VALUE);
        }
        let slot = self.buffers.parameter;
        if self.programs.capturing.is_some() && self.buffers.capture.bound.references(slot) {
            return Err(INVALID_OPERATION);
        }
        let p = self
            .buffers
            .range(slot, offset as usize, 4)
            .ok_or(INVALID_OPERATION)?;
        // SAFETY: range checks access to the parameter store, including
        // the mapping mode and offset overflow.
        let count = unsafe { p.cast::<i32>().read_unaligned() };
        if count < 0 {
            return Err(INVALID_VALUE);
        }
        Ok(count.min(limit))
    }

    /// # Safety
    /// Without an indirect buffer, the caller provides a readable command
    /// list for the duration of this call. Client attributes must cover all
    /// vertices and divided instance elements selected by these commands.
    pub unsafe fn draw_indirect(
        &mut self,
        s: &mut Surface,
        mode: u32,
        kind: Option<u32>,
        indirect: *const u8,
        count_offset: Option<isize>,
        limit: i32,
        stride: i32,
    ) {
        if !self.outside() {
            return;
        }
        if mode > 9 || kind.is_some_and(|k| !matches!(k, 0x1401 | 0x1403 | 0x1405)) {
            return self.error(INVALID_ENUM);
        }
        if limit < 0 || stride < 0 || stride & 3 != 0 {
            return self.error(INVALID_VALUE);
        }
        if kind.is_some() && self.buffers.active.element == 0 || indirect as usize & 3 != 0 {
            return self.error(INVALID_OPERATION);
        }
        let draws = match count_offset {
            Some(off) => match self.indirect_count(off, limit) {
                Ok(n) => n,
                Err(code) => return self.error(code),
            },
            None => limit,
        };
        if draws == 0 {
            return;
        }
        let size = if kind.is_some() { 20 } else { 16 };
        let step = if stride == 0 { size } else { stride as usize };
        let Some(len) = (draws as usize - 1)
            .checked_mul(step)
            .and_then(|n| n.checked_add(size))
            .filter(|&n| n <= isize::MAX as usize)
        else {
            return self.error(INVALID_OPERATION);
        };
        let slot = self.buffers.indirect;
        if slot == 0 && indirect.is_null()
            || slot != 0
                && self.programs.capturing.is_some()
                && self.buffers.capture.bound.references(slot)
        {
            return self.error(INVALID_OPERATION);
        }
        if self.queries.discard_render() && self.recording.is_none() {
            if !self.draw_sources_available(kind.is_some())
                || !self.feedback_draw(mode)
                || self.programs.active().is_some_and(|exe| !exe.valid())
                || slot != 0 && !self.buffers.covers(slot, indirect as usize, len)
            {
                return self.error(INVALID_OPERATION);
            }
            return;
        }
        let commands = if slot == 0 {
            indirect
        } else {
            let Some(p) = self.buffers.range(slot, indirect as usize, len) else {
                return self.error(INVALID_OPERATION);
            };
            p
        };
        for draw_id in 0..draws as u32 {
            // SAFETY: the complete span through the final record was
            // checked above or is borrowed client memory. Drawing cannot
            // resize or write the argument store, even during capture.
            let (count, instances, start, base_vertex, base_instance) = unsafe {
                let p = commands.add(draw_id as usize * step);
                if kind.is_some() {
                    let [n, k, i, v, b] = p.cast::<[u32; 5]>().read_unaligned();
                    (n, k, i, v as i32, b)
                } else {
                    let [n, k, i, b] = p.cast::<[u32; 4]>().read_unaligned();
                    (n, k, i, 0, b)
                }
            };
            if count == 0 || instances == 0 {
                continue;
            }
            // The common draw path uses signed GLsizei and GLint.
            let (Ok(count), Ok(instances)) = (i32::try_from(count), i32::try_from(instances))
            else {
                return self.error(INVALID_OPERATION);
            };
            let (first, indices) = if let Some(kind) = kind {
                // firstIndex counts indices, while the direct draw takes
                // a byte offset into the required element buffer.
                let Some(offset) = (start as usize).checked_mul(width(kind)) else {
                    return self.error(INVALID_OPERATION);
                };
                (0, Some((kind, offset as *const u8)))
            } else {
                let Ok(first) = i32::try_from(start) else {
                    return self.error(INVALID_OPERATION);
                };
                (first, None)
            };
            let params = DrawParameters {
                instances,
                base_vertex,
                base_instance,
                draw_id,
            };
            // SAFETY: the caller guarantees readable client attributes.
            // Indexed reads go through the checked element buffer path.
            unsafe { self.draw_with(s, mode, first, count, indices, params) };
        }
    }
}
