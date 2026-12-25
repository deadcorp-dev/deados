//! Bitmap allocator for firmware RAM, excluding every retained boot resident.
//! An allocated Frame is a non-copyable capability tied to one allocator.
use core::{
    num::NonZeroU32,
    sync::atomic::{AtomicU64, Ordering},
};
use deados_bootinfo::{BootInfo, Region};

pub const PAGE_BYTES: u64 = 4096;
pub const MANAGED_BYTES: u64 = 64 << 30;
const LOW_WORDS: usize = (1 << 32) / (64 * PAGE_BYTES as usize);
const _: () = assert!(MANAGED_BYTES / PAGE_BYTES <= u32::MAX as u64);
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);
// Sixteen slot bits cover the expanded 256 MiB DOSPAGE1 geometry.
// Keeping the owner and index in one word preserves Mapping's layout.
const SLOT_BITS: u32 = 16;
const SLOT_MASK: u64 = (1 << SLOT_BITS) - 1;
const OWNER_LIMIT: u64 = u64::MAX >> SLOT_BITS;
const PAGING_WORDS: usize = super::pagefile::MAX_SLOTS.div_ceil(64);
const _: () = assert!(super::pagefile::MAX_SLOTS <= SLOT_MASK as usize);
// Shared commitments are independent of resident PFNs. A 96 MiB boot
// mapping can coexist with network buffers and compositor surfaces. A
// browser can share more than 200 MiB of tiles and decoded images.
// This bounds metadata at 1 MiB. Actual charges still require RAM.
#[cfg(not(test))]
const SHARED_CAPACITY: usize = 131072;
// Host tests build several allocators by value on 2 MiB thread stacks.
#[cfg(test)]
const SHARED_CAPACITY: usize = 49152;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Range {
    pub start: u64,
    pub end: u64,
}
impl Range {
    /// Whole pages of this range that no hole touches, as ascending runs.
    /// Holes may overlap each other and come in any order.
    pub fn pages_outside(
        self,
        holes: impl Iterator<Item = Range> + Clone,
    ) -> impl Iterator<Item = Range> {
        let end = self.end / PAGE_BYTES;
        let mut cursor = self.start.div_ceil(PAGE_BYTES);
        core::iter::from_fn(move || {
            while cursor < end {
                // The nearest hole that is not entirely behind the cursor.
                let hole = holes
                    .clone()
                    .filter(|hole| hole.start < hole.end)
                    .map(|hole| (hole.start / PAGE_BYTES, hole.end.div_ceil(PAGE_BYTES)))
                    .filter(|hole| hole.1 > cursor)
                    .min();
                let (start, resume) = hole.map_or((end, end), |h| (h.0.min(end), h.1));
                let run = (cursor, start);
                cursor = resume;
                if run.0 < run.1 {
                    return Some(Range {
                        start: run.0 * PAGE_BYTES,
                        end: run.1 * PAGE_BYTES,
                    });
                }
            }
            None
        })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Geometry,
    OwnerExhausted,
    Exhausted,
    ForeignFrame,
    AllocationState,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Statistics {
    pub free_pages: usize,
    pub allocated_pages: usize,
    pub peak_allocated_pages: usize,
    pub address_limit: u64,
}

#[derive(Debug)]
#[must_use = "retain the page owner until its mappings and users have retired"]
pub struct Frame {
    address: u64,
    owner: u64,
}
impl Frame {
    pub fn address(&self) -> u64 {
        self.address
    }
}
/// Exclusively owned contiguous physical RAM for a temporary byte arena
/// or retained immutable snapshot. No constituent Frame loan is issued.
#[derive(Debug)]
#[must_use = "release the run through its memory owner"]
pub struct FrameRun {
    address: u64,
    pages: usize,
    owner: u64,
}
impl FrameRun {
    pub fn address(&self) -> u64 { self.address }
    pub fn pages(&self) -> usize { self.pages }
}
/// One non-copyable charge against free RAM, without selecting a PFN.
/// A charge can be converted to a resident frame only by this allocator.
#[derive(Debug)]
#[must_use = "materialize or release the commitment through its owner"]
pub struct Commitment {
    owner: u64,
}
/// One live, exclusive disk paging slot. Only the memory owner may issue
/// or retire it; a released slot cannot be read by a new mapping until the
/// entire new page has been written.
#[derive(Debug)]
#[must_use = "release the paging slot through its memory owner"]
pub struct PagingSlot {
    token: u64,
}
/// A disk-committed frame, from the guaranteed pool or an ordinary RAM
/// loan. Its slot remains owned while resident, so replacement never
/// needs a spare slot.
#[derive(Debug)]
pub(super) struct DiskFrame(Frame);
impl DiskFrame {
    pub(super) fn frame(&self) -> &Frame {
        &self.0
    }
}
impl PagingSlot {
    pub fn index(&self) -> usize {
        (self.token & SLOT_MASK) as usize
    }
    fn owner(&self) -> u64 {
        self.token >> SLOT_BITS
    }
}
const _: () = assert!(core::mem::size_of::<PagingSlot>() == 8);
/// Reservation of both a RAM commitment and a shared-frame record.
#[derive(Debug)]
#[must_use = "materialize or release through the shared memory owner"]
pub struct SharedCommitment {
    charge: Commitment,
}
/// One counted capability for a shared physical page. Retaining and releasing
/// references is serialized by the same physical-memory owner as allocation.
#[derive(Debug)]
#[must_use = "release this shared-frame reference through its memory owner"]
pub struct SharedFrame {
    // The slot stays fixed until the last reference is released. Keep
    // the PFN too, both to check the slot and to retain the mapping layout.
    pfn: u32,
    slot: u32,
    owner: u64,
}
const _: () = assert!(SHARED_CAPACITY <= u32::MAX as usize);
const _: () = assert!(core::mem::size_of::<SharedFrame>() == 16);
impl SharedFrame {
    pub fn address(&self) -> u64 {
        u64::from(self.pfn) * PAGE_BYTES
    }
}
#[derive(Clone, Copy, Debug)]
struct SharedRecord {
    // Store the page number so high frames keep their full identity
    // without enlarging the fixed shared-page directory.
    pfn: u32,
    references: NonZeroU32,
}
const _: () = assert!(core::mem::size_of::<Option<SharedRecord>>() == 8);

#[derive(Debug)]
pub struct PhysicalMemory<'a> {
    bits: &'a mut [u64],
    owner: u64,
    hint: usize,
    free: usize,
    allocated: usize,
    peak_allocated: usize,
    pending_commit: usize,
    pending_shared: usize,
    paging_slots: usize,
    paging_used: [u64; PAGING_WORDS],
    paging_hint: usize,
    paging_count: usize,
    disk_pool: usize,
    disk_resident: usize,
    peak_commit: usize,
    ram_pages: usize,
    shared: [Option<SharedRecord>; SHARED_CAPACITY],
    shared_resident: usize,
    shared_hint: usize,
}
impl<'a> PhysicalMemory<'a> {
    /// PC handoff adapter. Boot modules, display memory and low firmware
    /// RAM stay reserved in addition to the caller's retained ranges.
    pub fn from_boot(
        boot: &BootInfo<'_>,
        bits: &'a mut [u64],
        retained: &[Range],
    ) -> Result<Self, Error> {
        Self::from_regions(
            || boot.regions(),
            bits,
            || {
                core::iter::once(Range {
                    start: 0,
                    end: 0x100000,
                })
                .chain(retained.iter().copied())
                .chain(boot.modules().map(|module| Range {
                    start: module.start,
                    end: module.end,
                }))
                .chain(boot.framebuffer().map(|display| Range {
                    start: display.address,
                    end: display.end(),
                }))
            },
        )
    }

    /// Extend the PC's pre-mapped low window only with complete 2 MiB
    /// spans of free firmware RAM. A hole, reservation or failed mapping
    /// excludes the span from both allocation and reported usable memory.
    pub fn from_boot_mapped(
        boot: &BootInfo<'_>,
        bits: &'a mut [u64],
        retained: &[Range],
        install: impl FnMut(u64) -> bool,
    ) -> Result<Self, Error> {
        let mut memory = Self::from_boot(boot, bits, retained)?;
        memory.map_high(install);
        Ok(memory)
    }

    fn map_high(&mut self, mut install: impl FnMut(u64) -> bool) {
        const WORDS: usize = 512 / 64;
        let mut first = None;
        for (index, group) in self.bits.chunks_mut(WORDS).enumerate().skip(LOW_WORDS / WORDS) {
            let word = index * WORDS;
            if group.len() == WORDS && group.iter().all(|&bits| bits == 0)
                && install(word as u64 * 64 * PAGE_BYTES)
            {
                first.get_or_insert(word);
            } else {
                let unused = group.iter().map(|w| w.count_zeros() as usize).sum::<usize>();
                self.ram_pages -= unused;
                self.free -= unused;
                group.fill(u64::MAX);
            }
        }
        // Keep low memory available for boot devices. Ordinary page loans
        // wrap back to low memory if all mapped high pages are in use.
        self.hint = first.unwrap_or(0);
    }

    /// Firmware-neutral physical memory admission. The two factories must
    /// return the same immutable classification and reservations on each pass.
    /// The caller supplies the managed bitmap span and reserves all retained
    /// boot objects. No PC-specific address is assumed.
    pub fn from_regions<I, R>(
        regions: impl Fn() -> I,
        bits: &'a mut [u64],
        retained: impl Fn() -> R,
    ) -> Result<Self, Error>
    where
        I: Iterator<Item = Region>,
        R: Iterator<Item = Range>,
    {
        if bits.is_empty()
            || bits.len() > MANAGED_BYTES as usize / (64 * PAGE_BYTES as usize)
            || regions().any(|r| r.base.checked_add(r.length).is_none())
            || retained().any(|r| r.start > r.end)
        {
            return Err(Error::Geometry);
        }
        let mut current = NEXT_OWNER.load(Ordering::Relaxed);
        let owner = loop {
            if current > OWNER_LIMIT {
                return Err(Error::OwnerExhausted);
            }
            let next = current.checked_add(1).ok_or(Error::OwnerExhausted)?;
            match NEXT_OWNER.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break current,
                Err(actual) => current = actual,
            }
        };
        bits.fill(u64::MAX);
        let mut result = Self {
            bits,
            owner,
            hint: 0,
            free: 0,
            allocated: 0,
            peak_allocated: 0,
            pending_commit: 0,
            pending_shared: 0,
            paging_slots: 0,
            paging_used: [0; PAGING_WORDS],
            paging_hint: 0,
            paging_count: 0,
            disk_pool: 0,
            disk_resident: 0,
            peak_commit: 0,
            ram_pages: 0,
            shared: [None; SHARED_CAPACITY],
            shared_resident: 0,
            shared_hint: 0,
        };
        for region in regions().filter(|r| r.usable()) {
            let first = region.base.div_ceil(PAGE_BYTES);
            let end = region.end() / PAGE_BYTES;
            result.mark(first, end, false);
        }
        // Firmware reservations win over overlapping usable entries.
        for region in regions().filter(|r| !r.usable()) {
            result.reserve(Range {
                start: region.base,
                end: region.end(),
            });
        }
        // Snapshot classified RAM before reserving kernel/modules/firmware
        // loans. Counting the bitmap handles partial pages, duplicate usable
        // ranges, reserved overlap and the managed address limit consistently.
        result.ram_pages = result
            .bits
            .iter()
            .map(|word| word.count_zeros() as usize)
            .sum();
        for range in retained() {
            result.reserve(range);
        }
        result.free = result
            .bits
            .iter()
            .map(|word| word.count_zeros() as usize)
            .sum();
        Ok(result)
    }
    fn reserve(&mut self, range: Range) {
        if range.start == range.end {
            return;
        }
        self.mark(
            range.start / PAGE_BYTES,
            range.end.div_ceil(PAGE_BYTES),
            true,
        );
    }
    fn mark(&mut self, first: u64, end: u64, used: bool) {
        let limit = (self.bits.len() * 64) as u64;
        let mut first = first.min(limit) as usize;
        let end = end.min(limit) as usize;
        while first < end {
            let word = first / 64;
            let stop = end.min((word + 1) * 64);
            let low = first % 64;
            let count = stop - first;
            let mask = if count == 64 {
                u64::MAX
            } else {
                ((1u64 << count) - 1) << low
            };
            if used {
                self.bits[word] |= mask;
            } else {
                self.bits[word] &= !mask;
            }
            first = stop;
        }
    }
    pub fn allocate(&mut self) -> Result<Frame, Error> {
        if self.commit_available() == 0 {
            return Err(Error::Exhausted);
        }
        self.allocate_raw()
    }
    /// Find a contiguous run without consuming any bitmap bits on failure.
    /// Ordinary commitments and the reserved disk pool remain protected.
    pub fn allocate_run(&mut self, pages: usize) -> Result<FrameRun, Error> {
        self.allocate_run_in(pages, self.bits.len())
    }

    /// Low-only DMA cannot consume a run that crosses the 32-bit boundary.
    pub fn allocate_run32(&mut self, pages: usize) -> Result<FrameRun, Error> {
        self.allocate_run_in(pages, LOW_WORDS)
    }

    fn allocate_run_in(&mut self, pages: usize, words: usize) -> Result<FrameRun, Error> {
        if pages == 0 {
            return Err(Error::Geometry);
        }
        if pages > self.commit_available() {
            return Err(Error::Exhausted);
        }
        let mut start = 0;
        let mut length = 0;
        let limit = words.min(self.bits.len());
        for word_index in 0..limit {
            let word = self.bits[word_index];
            if word == u64::MAX {
                length = 0;
                continue;
            }
            if word == 0 {
                if length == 0 {
                    start = word_index * 64;
                }
                length += 64;
                if length >= pages {
                    self.mark(start as u64, (start + pages) as u64, true);
                    self.free -= pages;
                    self.allocated += pages;
                    self.peak_allocated = self.peak_allocated.max(self.allocated);
                    self.peak_commit = self.peak_commit.max(self.committed_pages());
                    return Ok(FrameRun {
                        address: start as u64 * PAGE_BYTES,
                        pages,
                        owner: self.owner,
                    });
                }
                continue;
            }
            let mut bit = 0;
            while bit < 64 {
                let shifted = word >> bit;
                if shifted & 1 != 0 {
                    bit += (shifted.trailing_ones() as usize).min(64 - bit);
                    length = 0;
                    continue;
                }
                let free = (shifted.trailing_zeros() as usize).min(64 - bit);
                if length == 0 {
                    start = word_index * 64 + bit;
                }
                length += free;
                if length >= pages {
                    self.mark(start as u64, (start + pages) as u64, true);
                    self.free -= pages;
                    self.allocated += pages;
                    self.peak_allocated = self.peak_allocated.max(self.allocated);
                    self.peak_commit = self.peak_commit.max(self.committed_pages());
                    return Ok(FrameRun {
                        address: start as u64 * PAGE_BYTES,
                        pages,
                        owner: self.owner,
                    });
                }
                bit += free;
            }
        }
        Err(Error::Exhausted)
    }

    fn all_marked(&self, mut first: usize, end: usize) -> bool {
        while first < end {
            let word = first / 64;
            let stop = end.min((word + 1) * 64);
            let low = first % 64;
            let count = stop - first;
            let mask = if count == 64 {
                u64::MAX
            } else {
                ((1u64 << count) - 1) << low
            };
            if self.bits[word] & mask != mask {
                return false;
            }
            first = stop;
        }
        true
    }

    /// Every PFN remains exclusively owned by the run until this operation.
    /// A refused release returns the original capability.
    pub fn release_run(&mut self, run: FrameRun) -> Result<(), (Error, FrameRun)> {
        if run.owner != self.owner {
            return Err((Error::ForeignFrame, run));
        }
        let start = (run.address / PAGE_BYTES) as usize;
        let Some(end) = start.checked_add(run.pages) else {
            return Err((Error::AllocationState, run));
        };
        if end > self.bits.len() * 64
            || run.pages == 0
            || run.pages > self.allocated
            || !self.all_marked(start, end)
        {
            return Err((Error::AllocationState, run));
        }
        self.mark(start as u64, end as u64, false);
        self.free += run.pages;
        self.allocated -= run.pages;
        self.hint = self.hint.min(start / 64);
        Ok(())
    }
    #[cold]
    #[inline(never)]
    fn find_free_word(bits: &[u64], hint: usize) -> Option<usize> {
        let split = hint.min(bits.len());
        if let Some(off) = bits[split..].iter().position(|&word| word != u64::MAX) {
            return Some(split + off);
        }
        bits[..split].iter().position(|&word| word != u64::MAX)
    }

    fn allocate_raw(&mut self) -> Result<Frame, Error> {
        let hint = self.hint;
        if let Some(word) = self.bits.get_mut(hint)
            && *word != u64::MAX
        {
            let bit = (!*word).trailing_zeros() as usize;
            *word |= 1u64 << bit;
            self.free -= 1;
            self.allocated += 1;
            self.peak_allocated = self.peak_allocated.max(self.allocated);
            self.peak_commit = self.peak_commit.max(self.committed_pages());
            return Ok(Frame {
                address: ((hint * 64 + bit) as u64) * PAGE_BYTES,
                owner: self.owner,
            });
        }
        let index = Self::find_free_word(self.bits, hint).ok_or(Error::AllocationState)?;
        let available = !self.bits[index];
        let bit = available.trailing_zeros() as usize;
        self.bits[index] |= 1u64 << bit;
        self.free -= 1;
        self.allocated += 1;
        self.peak_allocated = self.peak_allocated.max(self.allocated);
        self.peak_commit = self.peak_commit.max(self.committed_pages());
        self.hint = index;
        Ok(Frame {
            address: ((index * 64 + bit) as u64) * PAGE_BYTES,
            owner: self.owner,
        })
    }
    pub fn commit_available(&self) -> usize {
        self.free - self.pending_commit - self.disk_pool.saturating_sub(self.disk_resident)
    }
    pub fn private_commit_available(&self) -> usize {
        self.commit_available() + self.paging_available()
    }
    pub fn commit_limit(&self) -> usize {
        self.free + self.allocated - self.disk_pool + self.paging_slots
    }
    pub fn committed_pages(&self) -> usize {
        self.allocated - self.disk_resident + self.pending_commit + self.paging_count
    }
    pub fn pending_commit_pages(&self) -> usize {
        self.pending_commit
    }
    /// Reserve a bounded resident pool for disk-committed private pages.
    /// Ordinary RAM allocations cannot consume unused pool capacity.
    pub fn enable_paging(&mut self, slots: usize) -> Result<(), Error> {
        if self.paging_slots != 0 || !(1..=super::pagefile::MAX_SLOTS).contains(&slots) {
            return Err(Error::Geometry);
        }
        let pool = slots.min(256).min(self.commit_available() / 4);
        if pool < slots.min(16) {
            return Err(Error::Exhausted);
        }
        self.paging_slots = slots;
        self.disk_pool = pool;
        Ok(())
    }
    pub fn paging_used_pages(&self) -> usize {
        self.paging_count
    }
    pub fn paging_available(&self) -> usize {
        self.paging_slots - self.paging_count
    }
    /// The reserved pool guarantees progress when ordinary RAM is fully
    /// committed. Above that floor, disk residents may borrow uncommitted
    /// ordinary frames. Such loans consume RAM but not a second commit charge.
    pub fn disk_frame_available(&self) -> usize {
        (self.disk_pool.saturating_sub(self.disk_resident) + self.commit_available())
            .min(self.paging_slots.saturating_sub(self.disk_resident))
    }
    pub fn disk_resident_capacity(&self) -> usize {
        self.disk_resident + self.disk_frame_available()
    }
    pub fn borrowed_disk_pages(&self) -> usize {
        self.disk_resident.saturating_sub(self.disk_pool)
    }
    pub fn disk_resident_pages(&self) -> usize {
        self.disk_resident
    }
    pub fn disk_pool_pages(&self) -> usize {
        self.disk_pool
    }
    pub(super) fn reserve_paging_slot(&mut self) -> Result<PagingSlot, Error> {
        if self.paging_count == self.paging_slots {
            return Err(Error::Exhausted);
        }
        let words = self.paging_slots.div_ceil(64);
        let hint = self.paging_hint.min(words);
        for index in (hint..words).chain(0..hint) {
            let valid = (self.paging_slots - index * 64).min(64);
            // Mask the unused tail of the final word (including slot 65535
            // for the maximum image); it can never become a capability.
            let mask = u64::MAX >> (64 - valid);
            let free = !self.paging_used[index] & mask;
            if free == 0 {
                continue;
            }
            let bit = free.trailing_zeros() as usize;
            self.paging_used[index] |= 1u64 << bit;
            self.paging_count += 1;
            self.paging_hint = index;
            return Ok(PagingSlot {
                token: (self.owner << SLOT_BITS) | (index * 64 + bit) as u64,
            });
        }
        // The count and valid bits must agree.
        Err(Error::AllocationState)
    }
    /// Admission of a new private commitment (as opposed to moving an
    /// already charged RAM page to disk).
    pub(super) fn reserve_disk_commit(&mut self) -> Result<PagingSlot, Error> {
        let slot = self.reserve_paging_slot()?;
        self.peak_commit = self.peak_commit.max(self.committed_pages());
        Ok(slot)
    }
    pub(super) fn owns_paging_slot(&self, slot: &PagingSlot) -> bool {
        let index = slot.index();
        slot.owner() == self.owner
            && index < self.paging_slots
            && self.paging_used[index / 64] & (1u64 << (index % 64)) != 0
    }
    pub(super) fn release_paging_slot(
        &mut self,
        slot: PagingSlot,
    ) -> Result<(), (Error, PagingSlot)> {
        if !self.owns_paging_slot(&slot) {
            return Err((Error::ForeignFrame, slot));
        }
        let index = slot.index();
        self.paging_used[index / 64] &= !(1u64 << (index % 64));
        self.paging_count -= 1;
        // Prefer the freshly made hole, without touching a different word.
        self.paging_hint = index / 64;
        Ok(())
    }
    pub(super) fn allocate_disk_frame(&mut self) -> Result<DiskFrame, Error> {
        if self.disk_frame_available() == 0 {
            return Err(Error::Exhausted);
        }
        self.disk_resident += 1;
        match self.allocate_raw() {
            Ok(frame) => Ok(DiskFrame(frame)),
            Err(error) => {
                self.disk_resident -= 1;
                Err(error)
            }
        }
    }
    pub(super) fn owns_disk_frame(&self, frame: &DiskFrame) -> bool {
        self.disk_resident != 0 && self.owns(frame.frame())
    }
    pub(super) fn release_disk_frame(&mut self, frame: DiskFrame) {
        assert!(self.owns_disk_frame(&frame));
        self.release(frame.0).expect("retired disk-resident frame");
        self.disk_resident -= 1;
    }
    pub fn peak_committed_pages(&self) -> usize {
        self.peak_commit
    }

    pub fn reserve_commit(&mut self) -> Result<Commitment, Error> {
        if self.commit_available() == 0 {
            return Err(Error::Exhausted);
        }
        self.pending_commit += 1;
        self.peak_commit = self.peak_commit.max(self.committed_pages());
        Ok(Commitment { owner: self.owner })
    }
    pub(super) fn owns_commit(&self, commit: &Commitment) -> bool {
        commit.owner == self.owner && self.pending_commit != 0
    }
    pub(super) fn release_commit(&mut self, commit: Commitment) -> Result<(), (Error, Commitment)> {
        if !self.owns_commit(&commit) {
            return Err((Error::ForeignFrame, commit));
        }
        self.pending_commit -= 1;
        Ok(())
    }
    pub(super) fn materialize_commit(
        &mut self,
        commit: Commitment,
    ) -> Result<Frame, (Error, Commitment)> {
        if !self.owns_commit(&commit) {
            return Err((Error::ForeignFrame, commit));
        }
        self.pending_commit -= 1;
        match self.allocate() {
            Ok(frame) => Ok(frame),
            Err(error) => {
                self.pending_commit += 1;
                Err((error, commit))
            }
        }
    }
    /// Failed release returns the unchanged capability to its actual owner.
    pub fn release(&mut self, frame: Frame) -> Result<(), (Error, Frame)> {
        if frame.owner != self.owner {
            return Err((Error::ForeignFrame, frame));
        }
        // A private Frame cannot coexist with a shared loan. share consumes
        // it, and only release_shared can recreate it after clearing the slot.
        let index = (frame.address / PAGE_BYTES) as usize;
        let word = index / 64;
        let bit = index % 64;
        if word >= self.bits.len() || self.bits[word] & (1u64 << bit) == 0 || self.allocated == 0 {
            return Err((Error::AllocationState, frame));
        }
        self.bits[word] &= !(1u64 << bit);
        self.free += 1;
        self.allocated -= 1;
        self.hint = self.hint.min(word);
        Ok(())
    }
    pub(super) fn identity(&self) -> u64 {
        self.owner
    }
    pub fn statistics(&self) -> Statistics {
        Statistics {
            free_pages: self.free,
            allocated_pages: self.allocated,
            peak_allocated_pages: self.peak_allocated,
            address_limit: (self.bits.len() as u64) * 64 * PAGE_BYTES,
        }
    }
    /// Full usable RAM pages inside this owner's managed range. Boot residents
    /// consume RAM rather than changing its size; allocation/release is separate.
    pub fn ram_pages(&self) -> usize {
        self.ram_pages
    }
    pub fn shared_available(&self) -> usize {
        SHARED_CAPACITY - self.shared_resident - self.pending_shared
    }
    pub fn pending_shared_pages(&self) -> usize {
        self.pending_shared
    }
    pub fn reserve_shared_commit(&mut self) -> Result<SharedCommitment, Error> {
        if self.shared_available() == 0 {
            return Err(Error::Exhausted);
        }
        let charge = self.reserve_commit()?;
        self.pending_shared += 1;
        Ok(SharedCommitment { charge })
    }
    pub fn release_shared_commit(
        &mut self,
        commit: SharedCommitment,
    ) -> Result<(), (Error, SharedCommitment)> {
        if self.pending_shared == 0 || !self.owns_commit(&commit.charge) {
            return Err((Error::ForeignFrame, commit));
        }
        self.release_commit(commit.charge)
            .expect("validated shared charge");
        self.pending_shared -= 1;
        Ok(())
    }
    pub fn materialize_shared_commit(
        &mut self,
        commit: SharedCommitment,
    ) -> Result<SharedFrame, (Error, SharedCommitment)> {
        if self.pending_shared == 0 || !self.owns_commit(&commit.charge) {
            return Err((Error::ForeignFrame, commit));
        }
        let frame = match self.materialize_commit(commit.charge) {
            Ok(frame) => frame,
            Err((error, charge)) => return Err((error, SharedCommitment { charge })),
        };
        self.pending_shared -= 1;
        Ok(self.share(frame).expect("reserved shared record"))
    }
    /// Only the final shared owner may return a resident PFN to a reserved,
    /// nonresident shared page. A caller with aliases receives its unchanged
    /// capability; the physical frame cannot be reused prematurely.
    pub fn dematerialize_shared(
        &mut self,
        frame: SharedFrame,
    ) -> Result<SharedCommitment, (Error, SharedFrame)> {
        if frame.owner != self.owner {
            return Err((Error::ForeignFrame, frame));
        }
        if self.shared_reference_count(&frame) != Some(1) {
            return Err((Error::AllocationState, frame));
        }
        self.release_shared(frame).expect("exclusive shared owner");
        // Releasing the sole shared frame made both resources available.
        Ok(self
            .reserve_shared_commit()
            .expect("released shared page and record"))
    }
    pub fn share(&mut self, frame: Frame) -> Result<SharedFrame, (Error, Frame)> {
        if !self.owns(&frame) {
            return Err((Error::ForeignFrame, frame));
        }
        if self.shared_available() == 0 {
            return Err((Error::Exhausted, frame));
        }
        let hint = self.shared_hint.min(SHARED_CAPACITY);
        let Some(index) = self.shared[hint..]
            .iter()
            .position(Option::is_none)
            .map(|i| hint + i)
            .or_else(|| self.shared[..hint].iter().position(Option::is_none))
        else {
            return Err((Error::Exhausted, frame));
        };
        let pfn = u32::try_from(frame.address / PAGE_BYTES).expect("managed page number");
        self.shared[index] = Some(SharedRecord {
            pfn,
            references: NonZeroU32::MIN,
        });
        self.shared_resident += 1;
        self.shared_hint = if index + 1 == SHARED_CAPACITY {
            0
        } else {
            index + 1
        };
        Ok(SharedFrame {
            pfn,
            slot: index as u32,
            owner: frame.owner,
        })
    }
    fn shared_index(&self, frame: &SharedFrame) -> Result<usize, Error> {
        if frame.owner != self.owner {
            return Err(Error::ForeignFrame);
        }
        let index = frame.slot as usize;
        match self.shared.get(index) {
            Some(Some(record)) if record.pfn == frame.pfn => Ok(index),
            _ => Err(Error::AllocationState),
        }
    }
    pub fn retain_shared(&mut self, frame: &SharedFrame) -> Result<SharedFrame, Error> {
        let index = self.shared_index(frame)?;
        let record = self.shared[index].as_mut().unwrap();
        record.references = record.references.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(SharedFrame {
            pfn: frame.pfn,
            slot: frame.slot,
            owner: frame.owner,
        })
    }
    /// The shared owner may retire its indexing reference once no mapped
    /// alias retains this capability. This is not a physical-address lookup
    /// for callers without a counted frame.
    pub fn shared_reference_count(&self, frame: &SharedFrame) -> Option<u32> {
        let index = self.shared_index(frame).ok()?;
        Some(self.shared[index]?.references.get())
    }
    pub fn release_shared(&mut self, frame: SharedFrame) -> Result<(), (Error, SharedFrame)> {
        let index = match self.shared_index(&frame) {
            Ok(index) => index,
            Err(error) => return Err((error, frame)),
        };
        let record = self.shared[index].as_mut().unwrap();
        if record.references.get() > 1 {
            record.references = NonZeroU32::new(record.references.get() - 1).unwrap();
            return Ok(());
        }
        self.shared[index] = None;
        self.shared_resident -= 1;
        self.shared_hint = index;
        self.release(Frame {
            address: frame.address(),
            owner: frame.owner,
        })
        .expect("last shared reference owns allocated frame");
        Ok(())
    }
    pub(super) fn owns_shared(&self, frame: &SharedFrame) -> bool {
        self.shared_index(frame).is_ok()
    }
    pub(super) fn owns(&self, frame: &Frame) -> bool {
        let index = (frame.address / PAGE_BYTES) as usize;
        frame.owner == self.owner
            && self
                .bits
                .get(index / 64)
                .is_some_and(|word| word & (1u64 << (index % 64)) != 0)
    }
}

#[cfg(test)]
mod tests {

    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};
    #[test]
    fn pages_outside_holes_match_a_page_by_page_check() {
        const HALF: u64 = PAGE_BYTES / 2;
        let range = |start, end| Range { start, end };
        let runs = |whole: Range, holes: &[Range]| -> Vec<Range> {
            whole.pages_outside(holes.iter().copied()).collect()
        };
        // Every pair of holes on half-page boundaries, in both orders.
        let ends = || (0..=12u64).map(|n| n * HALF);
        for whole in [range(0, 12 * HALF), range(HALF, 11 * HALF)] {
            for (a, b) in ends().flat_map(|a| ends().map(move |b| (a, b))) {
                for (c, d) in ends().flat_map(|c| ends().map(move |d| (c, d))) {
                    let holes = [range(a, b), range(c, d)];
                    let found = runs(whole, &holes);
                    for page in 0..6 {
                        let (start, end) = (page * PAGE_BYTES, (page + 1) * PAGE_BYTES);
                        let free = start >= whole.start
                            && end <= whole.end
                            && !holes
                                .iter()
                                .any(|h| h.start < h.end && h.start < end && h.end > start);
                        let runs = found.iter().filter(|r| r.start <= start && r.end >= end);
                        assert_eq!(runs.count(), usize::from(free), "{whole:?} {holes:?}");
                    }
                    assert!(found.iter().all(|r| r.start < r.end));
                    assert!(found.is_sorted_by(|a, b| a.end <= b.start));
                }
            }
        }
        // Without holes the range stays whole, so it can use large pages.
        assert_eq!(runs(range(0, 4 << 30), &[]), [range(0, 4 << 30)]);
        assert_eq!(runs(range(HALF, PAGE_BYTES), &[]), []);
    }
    fn boot_map() -> Vec<u8> {
        let mut bytes = vec![0; 8];
        bytes.extend(6u32.to_le_bytes());
        bytes.extend(64u32.to_le_bytes());
        bytes.extend(24u32.to_le_bytes());
        bytes.extend(0u32.to_le_bytes());
        for (start, length, kind) in [(0x100000u64, 0x10000u64, 1u32), (0x102800, 0x100, 2)] {
            bytes.extend(start.to_le_bytes());
            bytes.extend(length.to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend([0; 4]);
        }
        bytes.extend([0, 0, 0, 0, 8, 0, 0, 0]);
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        bytes
    }
    #[test]
    fn high_frames_do_not_alias_low_shared_pages_or_escape_dma_limits() {
        const HIGH: u64 = (32 << 30) + (2 << 20);
        let regions = [
            Region { base: 2 << 20, length: PAGE_BYTES, kind: 1 },
            Region { base: HIGH, length: 2 << 20, kind: 1 },
        ];
        let mut bits = vec![0; ((HIGH + (2 << 20)) / (64 * PAGE_BYTES)) as usize];
        let mut memory = PhysicalMemory::from_regions(
            || regions.iter().copied(), &mut bits, core::iter::empty,
        ).unwrap();
        memory.map_high(|base| base == HIGH);
        assert_eq!(memory.statistics().free_pages, 513);
        let high = memory.allocate().unwrap();
        assert_eq!(high.address(), HIGH);
        let shared = memory.share(high).unwrap();
        let other = memory.retain_shared(&shared).unwrap();
        assert_eq!(memory.shared_reference_count(&shared), Some(2));
        let dma = memory.allocate_run32(1).unwrap();
        assert_eq!(dma.address(), 2 << 20);
        assert!(matches!(memory.allocate_run32(1), Err(Error::Exhausted)));
        let rest = memory.allocate_run(511).unwrap();
        assert_eq!(rest.address(), HIGH + PAGE_BYTES);
        memory.release_run(dma).unwrap();
        let low = memory.allocate().unwrap();
        assert_eq!(low.address(), 2 << 20);
        let low = memory.share(low).unwrap();
        memory.release_shared(other).unwrap();
        memory.release_shared(shared).unwrap();
        assert_eq!(memory.shared_reference_count(&low), Some(1));
        memory.release_shared(low).unwrap();
        memory.release_run(rest).unwrap();
        assert_eq!(memory.statistics().free_pages, 513);
        assert_eq!(memory.committed_pages(), 0);
    }

    #[test]
    fn high_window_rejects_mixed_pages_trailing_fragments_and_failed_mappings() {
        const BASE: u64 = 1 << 32;
        const LARGE: u64 = 2 << 20;
        let regions = [
            Region { base: BASE, length: 4 * LARGE + PAGE_BYTES, kind: 1 },
            Region { base: BASE + 1, length: 1, kind: 2 },
        ];
        let pinned = Range { start: BASE + LARGE, end: BASE + LARGE + 1 };
        let mut bits = vec![0; LOW_WORDS + 33];
        let mut memory = PhysicalMemory::from_regions(
            || regions.iter().copied(), &mut bits, || core::iter::once(pinned),
        ).unwrap();
        let mut offered = Vec::new();
        memory.map_high(|base| {
            offered.push(base);
            base == BASE + 3 * LARGE
        });
        assert_eq!(offered, [BASE + 2 * LARGE, BASE + 3 * LARGE]);
        assert_eq!(memory.statistics().free_pages, 512);
        assert_eq!(memory.ram_pages(), 513); // one retained RAM page
        let run = memory.allocate_run(512).unwrap();
        assert_eq!(run.address(), BASE + 3 * LARGE);
        assert!(matches!(memory.allocate(), Err(Error::Exhausted)));
        memory.release_run(run).unwrap();
    }

    #[test]
    fn firmware_neutral_admission_reserves_overlaps_and_restores_frame() {
        let regions = [
            Region {
                base: 0x1000,
                length: 0x6000,
                kind: 1,
            },
            Region {
                base: 0x2001,
                length: 1,
                kind: 2,
            },
            Region {
                base: 0x9000,
                length: 0x1000,
                kind: 1,
            },
        ];
        let retained = [Range {
            start: 0x4000,
            end: 0x6000,
        }];
        let mut bits = [0; 1];
        let mut memory = PhysicalMemory::from_regions(
            || regions.iter().copied(),
            &mut bits,
            || retained.iter().copied(),
        )
        .unwrap();
        let before = memory.statistics();
        assert_eq!(before.free_pages, 4);
        let frames = [
            memory.allocate().unwrap(),
            memory.allocate().unwrap(),
            memory.allocate().unwrap(),
            memory.allocate().unwrap(),
        ];
        assert_eq!(
            frames.each_ref().map(Frame::address),
            [0x1000, 0x3000, 0x6000, 0x9000]
        );
        assert!(matches!(memory.allocate(), Err(Error::Exhausted)));
        for frame in frames {
            memory.release(frame).unwrap();
        }
        assert_eq!(memory.statistics().free_pages, before.free_pages);
        assert_eq!(memory.statistics().allocated_pages, 0);
    }

    #[test]
    fn firmware_neutral_admission_rejects_overflow_before_touching_bitmap() {
        let mut bits = [0x5555; 1];
        let invalid = [Region {
            base: u64::MAX - 1,
            length: 4,
            kind: 1,
        }];
        assert!(matches!(
            PhysicalMemory::from_regions(|| invalid.iter().copied(), &mut bits, core::iter::empty,),
            Err(Error::Geometry)
        ));
        assert_eq!(bits, [0x5555]);
        let invalid = [Range { start: 2, end: 1 }];
        assert!(matches!(
            PhysicalMemory::from_regions(core::iter::empty, &mut bits, || invalid.iter().copied(),),
            Err(Error::Geometry)
        ));
        assert_eq!(bits, [0x5555]);
    }

    #[test]
    fn contiguous_runs_preserve_ordinary_commitment_and_refuse_fragmentation_atomically() {
        let mut bytes = boot_map();
        bytes[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut other_bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let mut other = PhysicalMemory::from_boot(&boot, &mut other_bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        // A run crossing a bitmap-word boundary is one exclusive owner.
        let run = memory.allocate_run(65).unwrap();
        assert_eq!(run.pages(), 65);
        assert_eq!(memory.statistics().free_pages, free - 65);
        assert_eq!(memory.committed_pages(), 65);
        let (error, run) = other.release_run(run).unwrap_err();
        assert_eq!(error, Error::ForeignFrame);
        memory.release_run(run).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
        assert!(matches!(memory.allocate_run(0), Err(Error::Geometry)));
        let mut held = Vec::new();
        while let Ok(frame) = memory.allocate() {
            held.push(frame);
        }
        let mut retained = Vec::new();
        for (index, frame) in held.into_iter().enumerate() {
            if index % 2 == 0 { memory.release(frame).unwrap(); } else { retained.push(frame); }
        }
        let before = memory.statistics();
        assert!(before.free_pages > 2);
        assert!(matches!(memory.allocate_run(2), Err(Error::Exhausted)));
        assert_eq!(memory.statistics(), before);
        for frame in retained { memory.release(frame).unwrap(); }
        let mut commitment = Vec::new();
        for _ in 0..free - 3 {
            commitment.push(memory.reserve_commit().unwrap());
        }
        assert!(matches!(memory.allocate_run(4), Err(Error::Exhausted)));
        let run = memory.allocate_run(3).unwrap();
        assert_eq!(memory.commit_available(), 0);
        memory.release_run(run).unwrap();
        for charge in commitment { memory.release_commit(charge).unwrap(); }
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.committed_pages(), 0);
    }
    #[test]
    fn individually_owned_cache_pages_fit_fragmented_ram() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let mut held = Vec::new();
        while let Ok(frame) = memory.allocate() {
            held.push(frame);
        }
        assert_eq!(held.len(), free);
        let mut available = Vec::new();
        for (index, frame) in held.into_iter().enumerate() {
            if index % 2 == 0 {
                memory.release(frame).unwrap();
            } else {
                available.push(frame);
            }
        }
        let mut cache = Vec::new();
        while let Ok(frame) = memory.allocate() {
            cache.push(frame);
        }
        assert_eq!(cache.len() + available.len(), free);
        assert!(
            cache
                .windows(2)
                .all(|w| w[1].address() - w[0].address() >= 8192)
        );
        for frame in cache.into_iter().chain(available) {
            memory.release(frame).unwrap();
        }
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.committed_pages(), 0);
    }

    #[test]
    fn reserved_commitments_protect_capacity_and_release_without_pfn() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let mut charges = vec![];
        for _ in 0..free {
            charges.push(memory.reserve_commit().unwrap());
        }
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.statistics().allocated_pages, 0);
        assert_eq!(memory.committed_pages(), free);
        assert_eq!(memory.peak_committed_pages(), free);
        assert_eq!(memory.commit_available(), 0);
        assert!(matches!(memory.allocate(), Err(Error::Exhausted)));
        assert!(matches!(memory.reserve_commit(), Err(Error::Exhausted)));
        let frame = memory.materialize_commit(charges.pop().unwrap()).unwrap();
        assert_eq!(memory.committed_pages(), free);
        assert_eq!(memory.statistics().allocated_pages, 1);
        assert!(matches!(memory.allocate(), Err(Error::Exhausted)));
        memory.release(frame).unwrap();
        for c in charges {
            memory.release_commit(c).unwrap();
        }
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.committed_pages(), 0);
        assert_eq!(memory.commit_available(), free);
    }

    #[test]
    fn ram_count_unifies_partial_overlapping_and_reserved_firmware_before_boot_loans() {
        let mut bytes = vec![0; 8];
        bytes.extend(6u32.to_le_bytes());
        bytes.extend(112u32.to_le_bytes());
        bytes.extend(24u32.to_le_bytes());
        bytes.extend(0u32.to_le_bytes());
        for (start, length, kind) in [
            (0x100100u64, 0x100u64, 1u32),
            (0x101000, 0x4000, 1),
            (0x102000, 0x2000, 1),
            (0x102800, 0x100, 2),
        ] {
            bytes.extend(start.to_le_bytes());
            bytes.extend(length.to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend([0; 4]);
        }
        bytes.extend([0, 0, 0, 0, 8, 0, 0, 0]);
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(
            &boot,
            &mut bits,
            &[Range {
                start: 0x101010,
                end: 0x101020,
            }],
        )
        .unwrap();
        // Only pages101,103,104 are firmware RAM;101 is retained by boot.
        assert_eq!(memory.ram_pages(), 3);
        assert_eq!(memory.statistics().free_pages, 2);
        let first = memory.allocate().unwrap();
        let second = memory.allocate().unwrap();
        assert!(memory.allocate().is_err());
        assert_eq!(memory.ram_pages(), 3);
        memory.release(first).unwrap();
        memory.release(second).unwrap();
        assert_eq!(memory.statistics().free_pages, 2);
        assert_eq!(memory.ram_pages(), 3);
    }
    #[test]
    fn shared_capabilities_reject_foreign_owners_and_return_the_page_on_last_release() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut a = [0; 8];
        let mut b = [0; 8];
        let mut owner = PhysicalMemory::from_boot(&boot, &mut a, &[]).unwrap();
        let mut foreign = PhysicalMemory::from_boot(&boot, &mut b, &[]).unwrap();
        let before = owner.statistics();
        let frame = owner.allocate().unwrap();
        let shared = owner.share(frame).unwrap();
        assert!(matches!(
            foreign.retain_shared(&shared),
            Err(Error::ForeignFrame)
        ));
        let (error, shared) = foreign.release_shared(shared).unwrap_err();
        assert_eq!(error, Error::ForeignFrame);
        let other = owner.retain_shared(&shared).unwrap();
        owner.release_shared(shared).unwrap();
        assert!(owner.owns_shared(&other));
        assert_eq!(owner.statistics().allocated_pages, 1);
        owner.release_shared(other).unwrap();
        assert_eq!(
            owner.statistics(),
            super::Statistics {
                peak_allocated_pages: 1,
                ..before
            }
        );
    }
    #[test]
    fn shared_slot_reuse_keeps_live_aliases_and_checks_the_pfn() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let first = memory.allocate().unwrap();
        let second = memory.allocate().unwrap();
        let third = memory.allocate().unwrap();
        let first = memory.share(first).unwrap();
        let second = memory.share(second).unwrap();
        let alias = memory.retain_shared(&second).unwrap();
        let slot = first.slot;
        memory.release_shared(first).unwrap();
        let third = memory.share(third).unwrap();
        assert_eq!(third.slot, slot);
        assert_ne!(third.pfn, alias.pfn);
        let wrong = SharedFrame { slot, ..alias };
        assert_eq!(memory.shared_reference_count(&wrong), None);
        assert!(matches!(
            memory.retain_shared(&wrong),
            Err(Error::AllocationState)
        ));
        assert!(matches!(
            memory.release_shared(wrong),
            Err((Error::AllocationState, _))
        ));
        assert_eq!(memory.shared_reference_count(&third), Some(1));
        assert_eq!(memory.shared_reference_count(&second), Some(2));
        let (error, second) = memory.dematerialize_shared(second).unwrap_err();
        assert_eq!(error, Error::AllocationState);
        memory.release_shared(alias).unwrap();
        let charge = memory.dematerialize_shared(second).unwrap();
        memory.release_shared_commit(charge).unwrap();
        memory.release_shared(third).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.committed_pages(), 0);
    }

    #[test]
    fn full_expanded_paging_bitmap_never_wraps_and_recycles_high_slots() {
        let mut bytes = boot_map();
        bytes[32..40].copy_from_slice(&(4u64 * 1024 * 1024).to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 64];
        let mut foreign_bits = [0; 64];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let mut foreign = PhysicalMemory::from_boot(&boot, &mut foreign_bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let max = super::super::pagefile::MAX_SLOTS;
        memory.enable_paging(max).unwrap();
        foreign.enable_paging(max).unwrap();
        let mut slots: Vec<Option<PagingSlot>> = Vec::new();
        for index in 0..max {
            let slot = memory.reserve_disk_commit().unwrap();
            assert_eq!(slot.index(), index);
            slots.push(Some(slot));
        }
        assert_eq!(memory.paging_used_pages(), max);
        assert_eq!(memory.committed_pages(), max);
        assert_eq!(memory.statistics().free_pages, free);
        assert!(matches!(
            memory.reserve_disk_commit(),
            Err(Error::Exhausted)
        ));
        let slot = slots[max - 1].take().unwrap();
        let (error, slot) = foreign.release_paging_slot(slot).unwrap_err();
        assert_eq!(error, Error::ForeignFrame);
        assert_eq!(slot.index(), max - 1);
        assert_eq!(foreign.paging_used_pages(), 0);
        slots[max - 1] = Some(slot);
        // Exercise the old ten-bit boundary and both ends of the new
        // bitmap, including its partial last word.
        let holes = [0, 1022, 1023, 32768, max - 1];
        for index in holes {
            memory
                .release_paging_slot(slots[index].take().unwrap())
                .unwrap();
        }
        let mut reused = Vec::new();
        for _ in holes {
            let slot = memory.reserve_disk_commit().unwrap();
            let index = slot.index();
            assert!(holes.contains(&index));
            assert!(slots[index].is_none());
            slots[index] = Some(slot);
            reused.push(index);
        }
        reused.sort_unstable();
        assert_eq!(&reused[..], &holes);
        assert!(matches!(
            memory.reserve_disk_commit(),
            Err(Error::Exhausted)
        ));
        for slot in slots.into_iter().flatten() {
            memory.release_paging_slot(slot).unwrap();
        }
        assert_eq!(memory.paging_available(), max);
        assert_eq!(memory.committed_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn disk_residency_borrows_only_uncommitted_ram_above_reserved_floor() {
        let mut bytes = boot_map();
        bytes[32..40].copy_from_slice(&(4u64 * 1024 * 1024).to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 64];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        memory.enable_paging(500).unwrap();
        let floor = memory.disk_pool_pages();
        assert!(floor < 500 && floor >= 16);
        let ordinary = memory.commit_available();
        let mut slots = Vec::new();
        let mut frames = Vec::new();
        for _ in 0..500 {
            slots.push(memory.reserve_disk_commit().unwrap());
            frames.push(memory.allocate_disk_frame().unwrap());
        }
        assert_eq!(memory.disk_resident_pages(), 500);
        assert_eq!(memory.borrowed_disk_pages(), 500 - floor);
        assert_eq!(memory.committed_pages(), 500);
        assert_eq!(memory.commit_available(), ordinary - (500 - floor));
        assert_eq!(memory.disk_frame_available(), 0);
        for frame in frames {
            memory.release_disk_frame(frame);
        }
        for slot in slots {
            memory.release_paging_slot(slot).unwrap();
        }
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.commit_available(), ordinary);
        assert_eq!(memory.committed_pages(), 0);
        assert_eq!(memory.borrowed_disk_pages(), 0);
    }
    #[test]
    fn large_shared_backing_charges_and_aliases_recycle_records() {
        let mut bytes = boot_map();
        // Exhaust the shared records before RAM, including boot reservations.
        const PAGES: usize = SHARED_CAPACITY + 1024;
        let extent = PAGES as u64 * PAGE_BYTES;
        bytes[32..40].copy_from_slice(&extent.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; PAGES.div_ceil(64) + 1];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let available = memory.shared_available();
        assert_eq!(available, SHARED_CAPACITY);
        // Keep room for a 96 MiB immutable mapping alongside six 8 MiB
        // anonymous sections and the session's shared data.
        assert!(available as u64 * PAGE_BYTES > (96 + 6 * 8) * 1024 * 1024);
        let mut pending = Vec::new();
        for _ in 0..available {
            pending.push(memory.reserve_shared_commit().unwrap());
        }
        assert_eq!(memory.shared_available(), 0);
        assert!(matches!(
            memory.reserve_shared_commit(),
            Err(Error::Exhausted)
        ));
        assert_eq!(memory.statistics().free_pages, free);
        // Materialization consumes the already-reserved record, not a
        // second record, even when no new commitment can be admitted.
        let first = memory
            .materialize_shared_commit(pending.pop().unwrap())
            .unwrap();
        let alias = memory.retain_shared(&first).unwrap();
        assert_eq!(memory.shared_available(), 0);
        let (_, first) = memory.dematerialize_shared(first).unwrap_err();
        memory.release_shared(alias).unwrap();
        let first = memory.dematerialize_shared(first).unwrap();
        assert_eq!(memory.shared_available(), 0);
        memory.release_shared_commit(first).unwrap();
        assert_eq!(memory.shared_available(), 1);
        for charge in pending {
            memory.release_shared_commit(charge).unwrap();
        }
        assert_eq!(memory.shared_available(), available);
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.committed_pages(), 0);
    }
    #[test]
    fn pages_never_include_partial_firmware_or_boot_reservations() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(
            &boot,
            &mut bits,
            &[Range {
                start: 0x100001,
                end: 0x101001,
            }],
        )
        .unwrap();
        assert_eq!(memory.ram_pages(), 15);
        let mut addresses = vec![];
        while let Ok(frame) = memory.allocate() {
            addresses.push(frame.address());
        }
        assert_eq!(addresses.len(), 13);
        assert!(!addresses.contains(&0x100000));
        assert!(!addresses.contains(&0x101000));
        assert!(!addresses.contains(&0x102000));
        assert_eq!(memory.statistics().free_pages, 0);
    }
    #[test]
    fn foreign_release_retains_the_capability_and_recycling_is_exact() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut a = [0; 8];
        let mut b = [0; 8];
        let mut first = PhysicalMemory::from_boot(&boot, &mut a, &[]).unwrap();
        let mut second = PhysicalMemory::from_boot(&boot, &mut b, &[]).unwrap();
        let before = first.statistics();
        let frame = first.allocate().unwrap();
        let address = frame.address();
        let (error, frame) = second.release(frame).unwrap_err();
        assert_eq!(error, Error::ForeignFrame);
        first.release(frame).unwrap();
        assert_eq!(
            first.statistics(),
            super::Statistics {
                peak_allocated_pages: 1,
                ..before
            }
        );
        assert_eq!(first.allocate().unwrap().address(), address);
    }
}
