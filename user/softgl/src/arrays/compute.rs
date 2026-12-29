//! OpenGL 4.6 section 19. Indirect arguments are three packed GLuints.
//! Resolve all addresses against the bound generation, including after
//! store replacement or deletion by another context.
use super::{BufferSlot, Buffers, Context, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY};
use crate::{
    CoverageSource,
    shader::compute::{Dense, Instance, MAX_GROUPS, Plan},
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

    fn dispatch_groups(&self, offset: isize, discard: bool) -> Result<[u32; 3], u32> {
        if offset < 0 || offset & 3 != 0 {
            return Err(INVALID_VALUE);
        }
        let b = &self.objects[self.dispatch.checked_sub(1).ok_or(INVALID_OPERATION)?];
        if b.busy() {
            return Err(INVALID_OPERATION);
        }
        let start = offset as usize;
        if discard {
            // Validate the record without resolving device-owned arguments.
            return (start + 12 <= b.bytes.len())
                .then_some([0; 3])
                .ok_or(INVALID_OPERATION);
        }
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
                let active = pending.len() - start;
                for column in &mut inputs {
                    column[active..].fill(0);
                }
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

    /// Validate the complete contiguous views before touching the device.
    /// The new destination is published only after both dispatch and any
    /// splice into the old generation have been accepted.
    fn stream_dispatch(
        &mut self,
        call: crate::stream::Transport,
        destination: usize,
        job: Dense,
    ) -> Option<()> {
        let n = job.count as usize;
        if n == 0 || n > crate::stream::MAX_WORDS {
            return None;
        }
        let view = |binding, start: u32| {
            let last = start.checked_add(job.count - 1)?;
            let (slot, end) = self.word_address(binding, last).ok()?;
            let buffer = &self.objects[slot];
            if end % 4 != 0 || buffer.mapping.is_some() {
                return None;
            }
            Some((slot, end / 4 + 1 - n))
        };
        let (src, first) = view(job.source, job.first)?;
        let (dst, at) = view(destination, job.destination)?;
        let whole = at == 0 && self.objects[dst].bytes.len() == n * 4;
        if src == dst && first != at && first.abs_diff(at) < n {
            return None;
        }
        if let Some((binding, start)) = job.second {
            // Keep both generations pinned until acceptance. The result
            // can replace either input, including a repeated binding.
            let (rhs, offset) = view(binding, start)?;
            if rhs == dst && offset != at && offset.abs_diff(at) < n {
                return None;
            }
            let a = &self.objects[src].bytes;
            let b = &self.objects[rhs].bytes;
            let left = a.pending.take();
            let right = if src == rhs { None } else { b.pending.take() };
            // Both byte ranges were validated above. Borrow their host
            // storage only if there is no newer device generation.
            let second = if src == rhs { &left } else { &right };
            let x = a.stream_input(left.as_ref(), first, n);
            let y = b.stream_input(second.as_ref(), offset, n);
            let next = if whole {
                crate::stream::Stream::combine(call, &job.ops, n, x, y)
            } else {
                // In-place assignments can use either input as the
                // parent. Take a third generation only if it is distinct.
                let target = &self.objects[dst].bytes.pending;
                let prior = if dst != src && dst != rhs {
                    target.take()
                } else {
                    None
                };
                let old = if dst == src {
                    &left
                } else if dst == rhs {
                    second
                } else {
                    &prior
                };
                let result = old.as_ref().and_then(|stream| {
                    stream.combine_range(0, stream.words(), at, n, x, y, &job.ops)
                });
                if prior.is_some() {
                    target.set(prior);
                }
                result
            };
            a.pending.set(left);
            if src != rhs {
                b.pending.set(right);
            }
            self.objects[dst].bytes.pending.set(Some(next?));
            return Some(());
        }
        if !whole && self.objects[dst].bytes.pending.get_mut().is_none() {
            return None;
        }
        if !whole
            && src != dst
            && let Some(input) = self.objects[src].bytes.pending.take()
        {
            let target = &mut self.objects[dst].bytes.pending;
            let result = target.get_mut().as_ref().and_then(|old| {
                old.transform_range(0, old.words(), at, &input, first, n, Some(&job.ops))
            });
            self.objects[src].bytes.pending.set(Some(input));
            self.objects[dst].bytes.pending.set(Some(result?));
            return Some(());
        }
        let store = &mut self.objects[src].bytes;
        let result = if let Some(stream) = store.pending.get_mut() {
            if src == dst {
                if first == at {
                    return stream.run_range(&job.ops, at, n);
                }
                // Both disjoint intervals belong to the same immutable
                // generation. Commit only after the combined job succeeds.
                *stream = stream.transform_range(
                    0,
                    stream.words(),
                    at,
                    stream,
                    first,
                    n,
                    Some(&job.ops),
                )?;
                return Some(());
            }
            stream.derive_range(&job.ops, first, n)?
        } else {
            // SAFETY: word_address checked the last word of this aligned
            // subrange in the unmapped, 64-byte-aligned store.
            let input = unsafe {
                core::slice::from_raw_parts(store.as_mut_ptr().cast::<u32>().add(first), n)
            };
            crate::stream::Stream::upload(call, input, &job.ops)?
        };
        let target = &mut self.objects[dst].bytes.pending;
        let next = if whole {
            result
        } else {
            let old = target.get_mut().as_ref()?;
            old.copy_range(0, old.words(), at, &result, 0, n)?
        };
        target.set(Some(next));
        Some(())
    }

    fn dispatch(
        &mut self,
        c: &Instance,
        groups: [u32; 3],
        device: &mut CoverageSource,
    ) -> Result<Option<bool>, u32> {
        // Bound both CPU work and staged output. Never expose a partial
        // dispatch, even if an address fails on the last invocation.
        let lanes = groups
            .into_iter()
            .chain(c.local)
            .try_fold(1u32, u32::checked_mul)
            .filter(|&n| n <= 1 << 20)
            .ok_or(OUT_OF_MEMORY)?;
        let plan = c.plan(groups, device.accepts_words(), device.accepts_word_prefix());
        if let Some(call) = device.stream
            && let Some(job) = c.dense_stream(&plan, groups, lanes)
            && (job.count == 0 || self.stream_dispatch(call, c.destination(), job).is_some())
        {
            return Ok(None);
        }
        let mut pending = Vec::new();
        pending
            .try_reserve_exact(lanes as usize)
            .map_err(|_| OUT_OF_MEMORY)?;
        let mut accelerated = plan.device();
        if !self.evaluate(c, groups, lanes, &plan, device, &mut pending)? {
            pending.clear();
            accelerated = false;
            self.evaluate(
                c,
                groups,
                lanes,
                &c.plan(groups, false, false),
                device,
                &mut pending,
            )?;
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
            let discard = self.queries.discard_render();
            let groups = match grid {
                ComputeGrid::Direct(g) => g,
                ComputeGrid::Indirect(offset) => self.buffers.dispatch_groups(offset, discard)?,
            };
            let c = self.programs.active_compute().ok_or(INVALID_OPERATION)?;
            if groups.into_iter().zip(MAX_GROUPS).any(|(n, max)| n > max) {
                return Err(INVALID_VALUE);
            }
            if discard || groups.contains(&0) {
                return Ok(None);
            }
            self.buffers.dispatch(c, groups, device)
        })();
        result.unwrap_or_else(|e| {
            self.error(e);
            None
        })
    }
}
