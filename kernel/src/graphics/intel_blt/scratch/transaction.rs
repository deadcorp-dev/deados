//! One isolated copy under exclusive ownership of the engine and GGTT
//! range. Only the RAM-backed checkpoint and fault tests implement this
//! interface so far. The live display register owner remains read-only
//! with respect to the GGTT.
use super::{Candidate, PAGE, PAGES, Plan};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Occupied,
    Mapping,
    Invalidate,
    Start,
    Timeout,
    Fault,
    Readback,
}

/// A failed or timed out request may still be reachable by DMA. Keep
/// ownership even on errors until both the engine and translations retire.
#[must_use]
pub enum Retirement<T> {
    Released(T, Result<(), Failure>),
    Pinned(core::mem::ManuallyDrop<T>),
}

/// One synchronized observation. Head offsets are bytes within the
/// one-page ring, excluding the hardware wrap counter. Time is elapsed
/// since launch in the device owner's monotonic clock domain.
pub enum Progress {
    CpuComplete,
    Engine {
        head: u32,
        cookie: u64,
        elapsed: u64,
    },
}

/// A single owner of the pinned backing, translation window and copy
/// engine. The device must be quiescent on entry. Only the owner may
/// change entries in the reserved window. All operations must be bounded.
pub trait Target {
    fn read(&self, page: u32) -> u32;
    fn write(&mut self, page: u32, value: u32);
    /// Order posted PTE writes and wait for translation invalidation.
    fn invalidate(&mut self) -> bool;
    /// Starting may have side effects even if it reports an error.
    fn start(&mut self, plan: &Plan) -> Result<(), Failure>;
    fn progress(&mut self) -> Result<Progress, Failure>;
    /// Stop or recover the engine, retiring all references to the run.
    fn quiesce(&mut self) -> bool;
    /// Only after quiescence and synchronization of the CPU view.
    fn verify(&self, plan: &Plan) -> bool;
}

impl Plan {
    fn intact(&self, target: &impl Target) -> bool {
        let first = self.candidate.offset / PAGE;
        target.read(first - 1) == self.candidate.original[0]
            && target.read(first + PAGES as u32) == self.candidate.original[PAGES + 1]
            && self
                .entries
                .iter()
                .enumerate()
                .all(|(i, &pte)| target.read(first + i as u32) == pte)
    }

    fn install(&self, target: &mut impl Target, attempted: &mut usize) -> Result<(), Failure> {
        let first = self.candidate.offset / PAGE;
        for (i, &pte) in self.entries.iter().enumerate() {
            let page = first + i as u32;
            if target.read(page) != self.candidate.original[i + 1] {
                return Err(Failure::Occupied);
            }
            // Include the last attempted write in rollback even if posted
            // readback fails. A zero or foreign value is never overwritten.
            *attempted = i + 1;
            target.write(page, pte);
            if target.read(page) != pte {
                return Err(Failure::Mapping);
            }
        }
        if !target.invalidate() {
            return Err(Failure::Invalidate);
        }
        if !self.intact(target) {
            return Err(Failure::Mapping);
        }
        Ok(())
    }

    fn remove(&self, target: &mut impl Target, attempted: usize) -> bool {
        let first = self.candidate.offset / PAGE;
        for i in (0..attempted).rev() {
            let page = first + i as u32;
            if target.read(page) == self.entries[i] {
                target.write(page, self.candidate.original[i + 1])
            }
        }
        target.invalidate() && self.candidate.unchanged(|p| target.read(p))
    }

    /// A stalled clock must not cause an infinite wait. The head can
    /// advance before the write is visible and the write precedes the
    /// end-of-ring workaround, so require both observations.
    fn wait(&self, target: &mut impl Target, timeout: u64) -> Result<(), Failure> {
        let tail = (super::END * 4) as u32;
        for _ in 0..1_000_000 {
            match target.progress()? {
                Progress::CpuComplete => return Ok(()),
                Progress::Engine {
                    head,
                    cookie,
                    elapsed,
                } => {
                    if head > tail || head % 4 != 0 {
                        return Err(Failure::Fault);
                    }
                    if elapsed >= timeout {
                        return Err(Failure::Timeout);
                    }
                    if head == tail && cookie == self.probe.cookie {
                        return Ok(());
                    }
                }
            }
            core::hint::spin_loop();
        }
        Err(Failure::Timeout)
    }

    /// The target is consumed so callers cannot accidentally reclaim its
    /// memory from a timeout branch. Pinned owners survive a terminal
    /// failure without running a destructor that could recycle the pages.
    pub fn execute<T: Target>(&self, mut target: T, timeout: u64) -> Retirement<T> {
        use Retirement::*;
        use core::mem::ManuallyDrop;
        if !self.candidate.unchanged(|p| target.read(p)) {
            return Released(target, Err(Failure::Occupied));
        }
        let mut attempted = 0;
        let result = match self.install(&mut target, &mut attempted) {
            Err(e) => Err(e),
            Ok(()) => {
                let result = target
                    .start(self)
                    .and_then(|_| self.wait(&mut target, timeout));
                if !target.quiesce() {
                    return Pinned(ManuallyDrop::new(target));
                }
                result.and_then(|_| {
                    if !self.intact(&target) {
                        Err(Failure::Mapping)
                    } else if !target.verify(self) {
                        Err(Failure::Readback)
                    } else {
                        Ok(())
                    }
                })
            }
        };
        if attempted != 0 && !self.remove(&mut target, attempted) {
            return Pinned(ManuallyDrop::new(target));
        }
        Released(target, result)
    }
}

/// A private table with an explicit translation cache. Changing a PTE
/// doesn't affect translations until the corresponding invalidate.
pub(super) struct Shadow {
    start: u32,
    pub(super) table: [u32; PAGES + 2],
    pub(super) cached: [u32; PAGES + 2],
}
impl Shadow {
    pub(super) fn new(slot: Candidate) -> Self {
        Self {
            start: slot.offset / PAGE - 1,
            table: slot.original,
            cached: slot.original,
        }
    }
    pub(super) fn read(&self, page: u32) -> u32 {
        self.table[(page - self.start) as usize]
    }
    pub(super) fn write(&mut self, page: u32, value: u32) {
        let index = (page - self.start) as usize;
        assert!((1..=PAGES).contains(&index));
        self.table[index] = value;
    }
    pub(super) fn invalidate(&mut self) {
        self.cached = self.table
    }
    pub(super) fn translate(&self, offset: u32) -> Option<u64> {
        let index = (offset / PAGE).checked_sub(self.start)?;
        let pte = *self.cached.get(index as usize)?;
        if pte & 15 != 3 {
            return None;
        }
        Some(
            u64::from(pte & 0xffff_f000)
                | (u64::from(pte & 0xff0) << 28)
                | u64::from(offset & 4095),
        )
    }
}
