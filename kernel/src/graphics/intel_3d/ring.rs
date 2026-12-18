//! Gen6 render command streamer. Construct a private ring and the GGTT
//! entries it needs for the CPU checkpoint and the opt-in board test.
//! SNB PRM Vol 1 Part 3 sections 1.1.2, 1.1.6 and 1.2.7.
use super::{CLEAR, Case, ONE, Page, Placement, Probe, WORDS};
use crate::graphics::intel_blt::scratch::entry;

mod canvas;
pub(in crate::graphics) mod engine;
mod replay;
pub use canvas::{Canvas, PAGES as CANVAS_PAGES, rehearse_canvas};

const PAGE: u32 = 4096;
pub(in crate::graphics) const PAIRS: usize = 5;
pub const PAGES: usize = PAIRS * 2;
pub const BYTES: usize = PAGES * PAGE as usize;
pub const OUTPUT_OFFSET: usize = core::mem::offset_of!(Backing, color);
const STATE: usize = core::mem::offset_of!(Backing, state);

/// Only the relocated state page (including vertex and sampler inputs)
/// is immutable to the GPU. Ring, commands, targets, guards and completion
/// are always reset. Skip the status page after the first publication.
pub struct Upload {
    changed: u64,
    first: bool,
    end: usize,
}

impl Upload {
    pub fn ranges(&self, mut write: impl FnMut(usize, usize)) {
        let mut start = if self.first { 0 } else { PAGE as usize };
        for line in 0..64 {
            if self.changed & (1 << line) == 0 {
                let end = STATE + line * 64;
                if start < end {
                    write(start, end - start);
                }
                start = end + 64;
            }
        }
        write(start, self.end - start);
    }
}
pub const FENCE_OFFSET: usize = core::mem::offset_of!(Backing, sync) + super::FINAL_SLOT * 64;
pub const CANVAS_FENCE: usize = core::mem::offset_of!(Canvas, sync) + super::FINAL_SLOT * 64;
const CANARY: u32 = 0xa5a5_a5a5;
const BATCH_START: u32 = 0x31 << 23; // GGTT, kernel-generated only
const START: usize = 32;
pub(in crate::graphics) const TAIL: u32 = (START as u32 + 2) * 4;

// The five regions can occupy separate gaps in the upper GGTT. Each
// target has one or four data pages followed by a dedicated guard.
// Place state immediately after batch. A virtual MI_BATCH_BUFFER_START
// requires one valid translation after the batch page for instruction
// overfetch (Vol 1 Part 3, p. 100). Only the first page contains commands.
#[repr(C, align(4096))]
pub struct Backing<const N: usize = WORDS> {
    status: Page,
    ring: Page,
    batch: Page,
    state: Page,
    color: [u32; N],
    color_guard: Page,
    depth: [u32; N],
    depth_guard: Page,
    sync: Page,
    sync_guard: Page,
}

impl<const N: usize> Backing<N> {
    // The failed frame is always discarded. Only permit a later submission
    // when every difference is an actual far fragment covering a near one.
    // The physical Y layout permits counting depth values, not locating them.
    fn only_lost_overlaps(&self, batch: super::Batch) -> bool {
        let (bad, [near, far, clear], [n, f, c, invalid]) = self.batch_differences(batch);
        if bad == 0 || invalid != 0 || c != clear || n > near || near - n > bad || f < far {
            return false;
        }
        self.color[..batch.side().pow(2)]
            .iter()
            .enumerate()
            .all(|(pixel, &actual)| {
                let (expected, layer) = batch.reference(pixel);
                expected == actual || (layer == 0 && batch.far_color(pixel) == Some(actual))
            })
    }

    /// Only for a stopped, synchronized batch snapshot. A depth histogram
    /// works even when the Y tile is swizzled on the physical machine.
    pub fn batch_differences(&self, batch: super::Batch) -> (usize, [usize; 3], [usize; 4]) {
        let mut bad = 0;
        let mut expected = [0; 3];
        let mut observed = [0; 4];
        for pixel in 0..N.min(batch.side().pow(2)) {
            let (rgb, layer) = batch.reference(pixel);
            bad += usize::from(rgb != self.color[pixel]);
            expected[layer] += 1;
            observed[match self.depth[pixel] {
                super::NEAR => 0,
                super::FAR => 1,
                ONE => 2,
                _ => 3,
            }] += 1;
        }
        (bad, expected, observed)
    }

    pub fn colors(&self) -> &[u32; N] {
        &self.color
    }

    pub(in crate::graphics) fn fence(&self) -> u64 {
        let i = super::FINAL_SLOT * 16;
        u64::from(self.sync[i]) | (u64::from(self.sync[i + 1]) << 32)
    }
}

const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    assert!(size_of::<Backing>() == BYTES && align_of::<Backing>() == 4096);
    assert!(offset_of!(Backing, ring) == 4096);
    assert!(offset_of!(Backing, batch) == 8192);
    assert!(offset_of!(Backing, state) == 12288);
    assert!(offset_of!(Backing, color) == 16384);
    assert!(offset_of!(Backing, depth) == 24576);
    assert!(offset_of!(Backing, sync) == 32768);
    assert!(TAIL % 8 == 0 && TAIL < PAGE);
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Placement,
    Translation,
    Ring,
    Packet,
    State,
    Shader,
    Guard,
    Readback,
    Overlap,
    Depth,
    Busy,
    Setup,
    Ownership,
    Timeout,
    Shutdown,
    Fault,
}

// These are staging descriptors. They never authorize touching a GGTT slot.
pub struct Plan<const P: usize = PAGES> {
    generation: u32,
    pub(in crate::graphics) bases: [u32; PAIRS],
    pub(in crate::graphics) entries: [u32; P],
    first: u64,
}

impl Plan {
    pub(in crate::graphics) fn new(first: u64, bases: [u32; PAIRS]) -> Result<Self, Error> {
        Self::layout(first, bases)
    }
}

impl<const P: usize> Plan<P> {
    pub(in crate::graphics) fn expected_fence(&self, case: Case) -> u64 {
        case.marker_at(super::FINAL_SLOT, self.generation)
    }

    // Status/ring, batch/state, two guarded targets and guarded sync.
    const TARGET: usize = (P - 6) / 2;
    pub(in crate::graphics) const OFFSETS: [usize; 6] = [0, 2, 4, 4 + Self::TARGET, P - 2, P];
    const PIXELS: usize = (Self::TARGET - 1) * WORDS;

    pub(in crate::graphics) fn layout(first: u64, bases: [u32; PAIRS]) -> Result<Self, Error> {
        const { assert!(P == PAGES || P == canvas::PAGES) };
        let mut ends = [0; PAIRS];
        for (i, &base) in bases.iter().enumerate() {
            let pages = Self::OFFSETS[i + 1] - Self::OFFSETS[i];
            let align = if pages == 2 { 2 * PAGE } else { PAGE };
            if base < 256 << 20 || base % align != 0 || base > (512 << 20) - pages as u32 * PAGE {
                return Err(Error::Placement);
            }
            ends[i] = base + pages as u32 * PAGE;
            if (0..i).any(|j| base < ends[j] && bases[j] < ends[i]) {
                return Err(Error::Placement);
            }
        }
        let mut entries = [0; P];
        for (i, pte) in entries.iter_mut().enumerate() {
            let addr = first
                .checked_add(i as u64 * u64::from(PAGE))
                .ok_or(Error::Translation)?;
            *pte = entry(addr).ok_or(Error::Translation)?;
        }
        Ok(Self {
            generation: 0,
            bases,
            entries,
            first,
        })
    }

    pub(in crate::graphics) fn advance(&mut self, physical: u64) -> Result<u32, Error> {
        if physical != self.first || self.generation >= u32::MAX >> 4 {
            return Err(Error::Ownership);
        }
        self.generation += 1;
        Ok(self.generation)
    }

    fn placement(&self) -> Placement {
        let [_, batch, color, depth, sync] = self.bases;
        Placement {
            batch,
            state: batch + PAGE,
            color,
            depth,
            sync,
        }
    }

    /// Initialize private CPU staging before publishing the image to the GPU.
    pub fn stage<const N: usize>(&self, b: &mut Backing<N>, case: Case) -> Result<usize, Error> {
        let used = self.prepare(b, &Probe::for_draw(case, self.generation))?;
        b.status.fill(0);
        Ok(used)
    }

    /// The caller retains the staging state across draws. Reuse requires
    /// the same owner, unchanged mappings and verified prior completion.
    pub fn stage_upload<const N: usize>(
        &self,
        b: &mut Backing<N>,
        case: Case,
        first: bool,
        reuse: bool,
    ) -> Result<(usize, Upload), Error> {
        let old = b.state;
        let used = self.stage(b, case)?;
        let mut changed = u64::MAX;
        if reuse && !first {
            for (i, (a, b)) in old
                .chunks_exact(16)
                .zip(b.state.chunks_exact(16))
                .enumerate()
            {
                if a == b {
                    changed &= !(1 << i);
                }
            }
        }
        Ok((
            used,
            Upload {
                changed,
                first,
                end: P * PAGE as usize,
            },
        ))
    }

    fn prepare<const N: usize>(&self, b: &mut Backing<N>, probe: &Probe) -> Result<usize, Error> {
        let pixels = (probe.side * probe.side) as usize;
        if N != Self::PIXELS || N < pixels {
            return Err(Error::Placement);
        }
        b.ring.fill(0);
        b.batch.fill(0);
        // A 32x32 draw on the larger lease must leave all three unused
        // pages of each target untouched, including the first overrun word.
        b.color[..pixels].fill(CLEAR);
        b.depth[..pixels].fill(ONE);
        b.color[pixels..].fill(CANARY);
        b.depth[pixels..].fill(CANARY);
        b.sync.fill(0);
        b.color_guard.fill(CANARY);
        b.depth_guard.fill(CANARY);
        b.sync_guard.fill(CANARY);
        let placement = self.placement();
        let used = probe
            .stage(placement, &mut b.batch, &mut b.state)
            .ok_or(Error::Placement)?;
        b.ring[START..START + 2].copy_from_slice(&[BATCH_START, placement.batch]);
        Ok(used)
    }

    // Decode the staged GGTT entry back to a backing page. Keep all accesses
    // relative to the owned run, even for malformed command addresses.
    fn resolve(&self, address: u32, page: usize) -> Result<usize, Error> {
        let group = self
            .bases
            .iter()
            .enumerate()
            .position(|(i, &base)| {
                let pages = Self::OFFSETS[i + 1] - Self::OFFSETS[i];
                address >= base && address - base < pages as u32 * PAGE
            })
            .ok_or(Error::Translation)?;
        let index = Self::OFFSETS[group] + ((address - self.bases[group]) / PAGE) as usize;
        let pte = self.entries[index];
        let physical = u64::from(pte & !4095) | (u64::from((pte >> 4) & 255) << 32);
        if pte & 15 != 3 || page >= P || physical != self.first + page as u64 * 4096 {
            return Err(Error::Translation);
        }
        Ok((address & (PAGE - 1)) as usize)
    }

    /// Check a coherent snapshot taken only after completion and shutdown.
    /// The physical Y tile may have CPU address swizzling.
    pub fn check_guards<const N: usize>(&self, b: &Backing<N>) -> Result<(), Error> {
        if N != Self::PIXELS {
            return Err(Error::Placement);
        }
        for guard in [&b.color_guard, &b.depth_guard, &b.sync_guard] {
            if !all_equal(guard, CANARY) {
                return Err(Error::Guard);
            }
        }
        Ok(())
    }

    pub fn readback<const N: usize>(
        &self,
        b: &Backing<N>,
        case: Case,
    ) -> Result<[usize; 3], super::Mismatch> {
        let pixels = case.side().pow(2);
        if N != Self::PIXELS || pixels > N {
            return Err(super::Mismatch::Size);
        }
        super::verify_draw(
            case,
            self.generation,
            &b.color[..pixels],
            &b.depth[..pixels],
            &b.sync,
        )
    }

    pub fn check_device<const N: usize>(&self, b: &Backing<N>, case: Case) -> Result<(), Error> {
        self.inspect_device(b, case, |_| {}).map(|_| ())
    }

    pub fn inspect_device<const N: usize>(
        &self,
        b: &Backing<N>,
        case: Case,
        report: impl FnOnce(&super::Mismatch),
    ) -> Result<[usize; 3], Error> {
        self.inspect_impl::<N, false>(b, case, report)
            .map(|(counts, _)| counts)
    }

    fn inspect_impl<const N: usize, const CHECK_Y_DEPTH: bool>(
        &self,
        b: &Backing<N>,
        case: Case,
        report: impl FnOnce(&super::Mismatch),
    ) -> Result<([usize; 3], bool), Error> {
        self.check_guards(b)?;
        let pixels = case.side().pow(2);
        if pixels > N {
            return Err(Error::Placement);
        }
        if !all_equal(&b.color[pixels..], CANARY) || !all_equal(&b.depth[pixels..], CANARY) {
            return Err(Error::Guard);
        }
        super::verify_draw_impl::<CHECK_Y_DEPTH>(
            case,
            self.generation,
            &b.color[..pixels],
            &b.depth[..pixels],
            &b.sync,
        )
        .map_err(|mismatch| {
            report(&mismatch);
            // verify_draw checks every completion marker and padding word
            // before color. A first bad color can still hide later damage.
            if self.generation != 0
                && let (Case::Batch(batch), super::Mismatch::Color { .. }) = (case, mismatch)
                && b.only_lost_overlaps(batch)
            {
                return Error::Overlap;
            }
            Error::Readback
        })
    }

    fn check<const N: usize>(&self, b: &Backing<N>, case: Case) -> Result<(), Error> {
        let (_, y_depth_ok) = self.inspect_impl::<N, true>(b, case, |_| {})?;
        if !y_depth_ok {
            return Err(Error::Depth);
        }
        Ok(())
    }
}

#[inline]
fn all_equal(words: &[u32], expected: u32) -> bool {
    let chunks = words.chunks_exact(4);
    let rem = chunks.remainder();
    for c in chunks {
        if ((c[0] ^ expected) | (c[1] ^ expected) | (c[2] ^ expected) | (c[3] ^ expected)) != 0 {
            return false;
        }
    }
    rem.iter().all(|&v| v == expected)
}

// Vol 1 Part 2 fig. 4-6. A Y tile contains eight columns of 32 OWords.
// Each OWord contains four adjacent D32_FLOAT pixels.
#[inline]
pub(super) fn y_word_at(pixel: usize, side: usize) -> usize {
    y_word(pixel, side)
}

#[inline]
fn y_word(pixel: usize, side: usize) -> usize {
    let shift = if side == 32 { 5 } else { 6 };
    let mask = side - 1;
    let x = pixel & mask;
    let y = pixel >> shift;
    let tile = (y >> 5) * (side >> 5) + (x >> 5);
    (tile << 10) + (((x & 31) >> 2) << 7) + ((y & 31) << 2) + (x & 3)
}

/// Rehearse boot and runtime submissions in RAM before AP startup. The addresses
/// below exist only in the shadow table. Never inspect or modify live PTEs.
pub fn rehearse(backing: &mut Backing, first: u64) -> Result<(), Error> {
    let plan = Plan::new(
        first,
        [
            0x1000_0000,
            0x1840_0000,
            0x1080_0000,
            0x1fff_e000,
            0x1400_0000,
        ],
    )?;
    engine::rehearse(plan, backing)
}

#[cfg(test)]
pub(in crate::graphics) mod tests;
