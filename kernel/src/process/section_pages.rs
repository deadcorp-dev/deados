//! Page-sized groups of section backing records. A small view no longer
//! needs storage for the largest supported file in every section slot.
use super::{BackingPage, NO_MEMORY, PAGES, PhysicalMemory, physical, release_pages};
use deados_kernel::memory::Frame;

const GROUP: usize = 128;
type Entries = [Option<BackingPage>; GROUP];
const _: () = {
    assert!(size_of::<Entries>() <= 4096);
    assert!(align_of::<Entries>() <= 4096);
};

#[derive(Debug)]
pub(super) struct Pages {
    frames: [Option<Frame>; PAGES.div_ceil(GROUP)],
    len: usize,
}

impl Pages {
    pub(super) fn empty() -> Self {
        Self {
            frames: [const { None }; PAGES.div_ceil(GROUP)],
            len: 0,
        }
    }

    fn group(&self, index: usize) -> &Entries {
        let frame = self.frames[index].as_ref().expect("section records");
        // SAFETY: grow initialized these records in exclusive supervisor RAM.
        // The frame cannot be released for the duration of this borrow.
        unsafe { &*physical::window(frame.address()) }
    }

    fn group_mut(&mut self, index: usize) -> &mut Entries {
        let frame = self.frames[index].as_ref().expect("section records");
        // SAFETY: the unique metadata owner is exclusively borrowed. No
        // physical page containing these records ever has a user alias.
        unsafe { &mut *physical::window(frame.address()) }
    }

    pub(super) fn get(&self, index: usize) -> Option<&BackingPage> {
        if index >= self.len {
            return None;
        }
        self.group(index / GROUP)[index % GROUP].as_ref()
    }

    pub(super) fn resident_count(&self) -> usize {
        (0..self.len.div_ceil(GROUP))
            .map(|i| {
                self.group(i)
                    .iter()
                    .flatten()
                    .filter(|p| p.resident().is_some())
                    .count()
            })
            .sum()
    }

    pub(super) fn grow(&mut self, memory: &mut PhysicalMemory<'_>, end: usize) -> Result<(), u32> {
        let old = self.len;
        let extra = end.checked_sub(old).ok_or(NO_MEMORY)?;
        let metadata = end.div_ceil(GROUP) - old.div_ceil(GROUP);
        if end > PAGES
            || extra + metadata > memory.commit_available()
            || extra > memory.shared_available()
        {
            return Err(NO_MEMORY);
        }
        while self.len < end {
            let group = self.len / GROUP;
            if self.frames[group].is_none() {
                let Ok(frame) = memory.allocate() else {
                    self.truncate(memory, old);
                    return Err(NO_MEMORY);
                };
                // SAFETY: this newly allocated frame has no other borrowers.
                unsafe {
                    physical::window::<Entries>(frame.address()).write([const { None }; GROUP])
                };
                self.frames[group] = Some(frame);
            }
            let Ok(charge) = memory.reserve_shared_commit() else {
                // A just-created empty group lies beyond the current length.
                if self.len % GROUP == 0 {
                    memory
                        .release(self.frames[group].take().unwrap())
                        .expect("empty section group");
                }
                self.truncate(memory, old);
                return Err(NO_MEMORY);
            };
            let index = self.len % GROUP;
            self.group_mut(group)[index] = Some(BackingPage::Pending(charge));
            self.len += 1;
        }
        Ok(())
    }

    pub(super) fn truncate(&mut self, memory: &mut PhysicalMemory<'_>, end: usize) {
        assert!(end <= self.len);
        while self.len > end {
            let group = (self.len - 1) / GROUP;
            let first = end.saturating_sub(group * GROUP);
            let last = self.len - group * GROUP;
            release_pages(memory, &mut self.group_mut(group)[first..last]);
            if first == 0 {
                memory
                    .release(self.frames[group].take().unwrap())
                    .expect("owned section group");
            }
            self.len = group * GROUP + first;
        }
    }
}

impl core::ops::Index<usize> for Pages {
    type Output = Option<BackingPage>;
    fn index(&self, index: usize) -> &Self::Output {
        assert!(index < self.len);
        &self.group(index / GROUP)[index % GROUP]
    }
}

impl core::ops::IndexMut<usize> for Pages {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        assert!(index < self.len);
        &mut self.group_mut(index / GROUP)[index % GROUP]
    }
}
