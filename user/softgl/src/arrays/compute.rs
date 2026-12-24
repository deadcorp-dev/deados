//! OpenGL 4.6 section 19. Indirect arguments are three packed GLuints.
//! Resolve all addresses against the bound generation, including after
//! store replacement or deletion by another context.
use super::{BufferSlot, Buffers, Context, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY};
use crate::{
    CoverageSource,
    shader::compute::{Instance, MAX_GROUPS, Plan},
};
use alloc::vec::Vec;

#[derive(Clone, Copy)]
pub enum ComputeGrid {
    Direct([u32; 3]),
    Indirect(isize),
}

impl Buffers {
    fn word_address(&self, binding: usize, index: u32) -> Result<(BufferSlot, usize), u32> {
        let range = &self.storage_ranges[binding];
        let slot = range.slot.checked_sub(1).ok_or(INVALID_OPERATION)?;
        let b = &self.objects[slot];
        let offset = (index as usize).checked_mul(4).ok_or(INVALID_OPERATION)?;
        let end = offset.checked_add(4).ok_or(INVALID_OPERATION)?;
        if b.busy()
            || range.size != 0 && end > range.size
            || end > b.bytes.len().saturating_sub(range.start)
        {
            return Err(INVALID_OPERATION);
        }
        Ok((slot, range.start + offset))
    }
    fn word(&self, binding: usize, index: u32) -> Result<u32, u32> {
        let (slot, at) = self.word_address(binding, index)?;
        let bytes = self.objects[slot]
            .bytes
            .get(at..at + 4)
            .ok_or(INVALID_OPERATION)?;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
    }

    fn dispatch_groups(&self, offset: isize) -> Result<[u32; 3], u32> {
        if offset < 0 || offset & 3 != 0 {
            return Err(INVALID_VALUE);
        }
        let b = &self.objects[self.dispatch.checked_sub(1).ok_or(INVALID_OPERATION)?];
        if b.busy() {
            return Err(INVALID_OPERATION);
        }
        let start = offset as usize;
        let bytes = b.bytes.get(start..start + 12).ok_or(INVALID_OPERATION)?;
        Ok(core::array::from_fn(|i| {
            u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap())
        }))
    }

    fn evaluate(
        &self,
        c: &Instance,
        groups: [u32; 3],
        lanes: u32,
        plan: &Plan,
        device: &mut CoverageSource,
        pending: &mut Vec<(usize, u32)>,
    ) -> Result<bool, u32> {
        let mut inputs = [[0; 256]; 2];
        let mut result = [0; 256];
        for base in (0..lanes).step_by(256) {
            let start = pending.len();
            for lane in base..lanes.min(base + 256) {
                let Some((index, words)) = c.lane(plan, groups, lane, |b, i| self.word(b, i))?
                else {
                    continue;
                };
                let (_, at) = self.word_address(c.destination(), index)?;
                let i = pending.len() - start;
                inputs[0][i] = words[0];
                inputs[1][i] = words[1];
                pending.push((at, words[0]));
            }
            if plan.device() && start != pending.len() {
                let rhs = plan.paired().then_some(&inputs[1]);
                if device
                    .words(base, &plan.ops, &inputs[0], rhs, &mut result)
                    .is_none()
                {
                    return Ok(false);
                }
                for ((_, word), &value) in pending[start..].iter_mut().zip(&result) {
                    *word = value;
                }
            }
        }
        Ok(true)
    }

    fn dispatch(
        &mut self,
        c: &Instance,
        groups: [u32; 3],
        device: &mut CoverageSource,
    ) -> Result<Option<bool>, u32> {
        if groups.into_iter().zip(MAX_GROUPS).any(|(n, max)| n > max) {
            return Err(INVALID_VALUE);
        }
        if groups.contains(&0) {
            return Ok(None);
        }
        // Bound both CPU work and staged output. Never expose a partial
        // dispatch, even if an address fails on the last invocation.
        let lanes = groups
            .into_iter()
            .chain(c.local)
            .try_fold(1u32, u32::checked_mul)
            .filter(|&n| n <= 1 << 20)
            .ok_or(OUT_OF_MEMORY)?;
        let mut pending = Vec::new();
        pending
            .try_reserve_exact(lanes as usize)
            .map_err(|_| OUT_OF_MEMORY)?;
        let plan = c.plan(device.accepts_words());
        let mut accelerated = plan.device();
        if !self.evaluate(c, groups, lanes, &plan, device, &mut pending)? {
            pending.clear();
            accelerated = false;
            self.evaluate(c, groups, lanes, &c.plan(false), device, &mut pending)?;
        }
        if pending.is_empty() {
            return Ok(None);
        }
        let slot = self.storage_ranges[c.destination()].slot;
        let store = &mut self.objects[slot - 1].bytes;
        // The store has not changed since every offset was checked above.
        for (at, value) in pending {
            store
                .get_mut(at..at + 4)
                .unwrap()
                .copy_from_slice(&value.to_le_bytes());
        }
        Ok(accelerated.then_some(c.floating()))
    }
}

impl Context {
    /// Returns the scalar type (true for float) only for completed device
    /// dispatches. Empty grids, errors and software fallback have no marker.
    pub fn dispatch_compute(
        &mut self,
        grid: ComputeGrid,
        device: &mut CoverageSource,
    ) -> Option<bool> {
        if !self.outside() {
            return None;
        }
        let result = (|| {
            let groups = match grid {
                ComputeGrid::Direct(g) => g,
                ComputeGrid::Indirect(offset) => self.buffers.dispatch_groups(offset)?,
            };
            let c = self.programs.active_compute().ok_or(INVALID_OPERATION)?;
            self.buffers.dispatch(c, groups, device)
        })();
        result.unwrap_or_else(|e| {
            self.error(e);
            None
        })
    }
}
