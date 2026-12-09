//! Individually owned frames with lazily allocated bookkeeping pages.
//! A physical address can be used by its enclosing mapping owner, but the
//! actual noncopyable Frame capability stays in this list until retirement.
use super::{Frame, PhysicalMemory, SpaceError};
#[cfg(test)]
extern crate std;

pub const FRAMES_PER_LIST_PAGE: usize = 128;
#[repr(C, align(4096))]
pub struct FrameListPage {
    next: Option<ListAllocation>,
    used: usize,
    frames: [Option<Frame>; FRAMES_PER_LIST_PAGE],
}
impl FrameListPage {
    pub const fn new() -> Self {
        Self {
            next: None,
            used: 0,
            frames: [const { None }; FRAMES_PER_LIST_PAGE],
        }
    }
}
const _: () = assert!(core::mem::size_of::<FrameListPage>() == 4096);

enum Storage {
    Physical(&'static mut FrameListPage),
    #[cfg(test)]
    Host(std::boxed::Box<FrameListPage>),
}

pub struct ListAllocation {
    owner: Frame,
    storage: Storage,
}
impl ListAllocation {
    /// The architecture associates the fresh capability with its initialized
    /// supervisor metadata page. The unique typed loan never escapes.
    pub fn new(owner: Frame, page: &'static mut FrameListPage) -> Self {
        Self {
            owner,
            storage: Storage::Physical(page),
        }
    }
    fn page(&self) -> &FrameListPage {
        match &self.storage {
            Storage::Physical(page) => page,
            #[cfg(test)]
            Storage::Host(page) => page,
        }
    }
    fn page_mut(&mut self) -> &mut FrameListPage {
        match &mut self.storage {
            Storage::Physical(page) => page,
            #[cfg(test)]
            Storage::Host(page) => page,
        }
    }
    fn release(self, memory: &mut PhysicalMemory<'_>) {
        assert!(self.page().next.is_none() && self.page().frames.iter().all(Option::is_none));
        let Self { owner, storage } = self;
        match storage {
            Storage::Physical(_) => {}
            #[cfg(test)]
            Storage::Host(page) => drop(page),
        }
        memory.release(owner).expect("owned frame-list metadata");
    }
}
pub type ListSource = fn(Frame) -> Result<ListAllocation, (SpaceError, Frame)>;

#[must_use = "retire the mapping and return its frame-list capabilities"]
pub struct FrameList {
    head: Option<ListAllocation>,
    count: usize,
}
impl FrameList {
    pub const fn new() -> Self {
        Self {
            head: None,
            count: 0,
        }
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn metadata_pages(&self) -> usize {
        self.count.div_ceil(FRAMES_PER_LIST_PAGE)
    }

    /// Allocate a data/table PFN without requiring adjacency. Even failure
    /// to allocate bookkeeping returns the fresh data frame immediately.
    pub fn allocate(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        source: ListSource,
    ) -> Result<u64, SpaceError> {
        let frame = memory.allocate().map_err(SpaceError::Physical)?;
        if self
            .head
            .as_ref()
            .is_none_or(|head| head.page().used == FRAMES_PER_LIST_PAGE)
        {
            let result = memory
                .allocate()
                .map_err(SpaceError::Physical)
                .and_then(|owner| match source(owner) {
                    Ok(page) => Ok(page),
                    Err((error, owner)) => {
                        memory.release(owner).expect("unpublished list metadata");
                        Err(error)
                    }
                });
            let mut page = match result {
                Ok(page) => page,
                Err(error) => {
                    memory.release(frame).expect("unpublished list frame");
                    return Err(error);
                }
            };
            assert_eq!(page.page().used, 0);
            page.page_mut().next = self.head.take();
            self.head = Some(page);
        }
        let address = frame.address();
        let page = self.head.as_mut().unwrap().page_mut();
        page.frames[page.used] = Some(frame);
        page.used += 1;
        self.count += 1;
        Ok(address)
    }

    /// Caller has already retired every translation to every owned PFN.
    pub fn release_all(&mut self, memory: &mut PhysicalMemory<'_>) {
        while let Some(mut allocation) = self.head.take() {
            let page = allocation.page_mut();
            self.head = page.next.take();
            for frame in page.frames.iter_mut().filter_map(Option::take) {
                memory.release(frame).expect("owned list frame");
                self.count -= 1;
            }
            allocation.release(memory);
        }
        assert_eq!(self.count, 0);
    }
}
impl Drop for FrameList {
    fn drop(&mut self) {
        assert!(
            self.head.is_none() && self.count == 0,
            "unretired frame list"
        );
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use deados_bootinfo::BootInfo;
    use std::{vec, vec::Vec};
    fn boot_map() -> Vec<u8> {
        let mut b = vec![0; 8];
        b.extend(6u32.to_le_bytes());
        b.extend(40u32.to_le_bytes());
        b.extend(24u32.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(0x100000u64.to_le_bytes());
        b.extend(0x400000u64.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend([0; 4]);
        b.extend([0, 0, 0, 0, 8, 0, 0, 0]);
        let length = b.len() as u32;
        b[..4].copy_from_slice(&length.to_le_bytes());
        b
    }
    fn host(owner: Frame) -> Result<ListAllocation, (SpaceError, Frame)> {
        Ok(ListAllocation {
            owner,
            storage: Storage::Host(std::boxed::Box::new(FrameListPage::new())),
        })
    }
    #[test]
    fn list_admits_fragmented_pages_and_returns_data_and_metadata_on_failure() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 32];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let mut frames = Vec::new();
        while let Ok(frame) = memory.allocate() {
            frames.push(frame);
        }
        let mut held = Vec::new();
        for (index, frame) in frames.into_iter().enumerate() {
            if index % 2 == 0 {
                memory.release(frame).unwrap();
            } else {
                held.push(frame);
            }
        }
        assert!(matches!(
            memory.allocate_run(2),
            Err(super::super::Error::Exhausted)
        ));
        let fragmented = memory.statistics().free_pages;
        let mut list = FrameList::new();
        let mut previous = None;
        for _ in 0..(FRAMES_PER_LIST_PAGE + 1) {
            let address = list.allocate(&mut memory, host).unwrap();
            assert!(previous.is_none_or(|p| address >= p + 8192));
            previous = Some(address);
        }
        assert_eq!(list.metadata_pages(), 2);
        assert_eq!(
            memory.statistics().free_pages,
            fragmented - list.count() - 2
        );
        list.release_all(&mut memory);
        assert_eq!(memory.statistics().free_pages, fragmented);
        // A source refusal after both physical allocations releases both.
        assert_eq!(
            list.allocate(&mut memory, |owner| Err((
                SpaceError::Initialization,
                owner
            ))),
            Err(SpaceError::Initialization)
        );
        assert_eq!(memory.statistics().free_pages, fragmented);
        // No new metadata page fits after all but one free frame is used.
        let mut pressure = Vec::new();
        while memory.commit_available() > 1 {
            pressure.push(memory.allocate().unwrap());
        }
        assert!(matches!(
            list.allocate(&mut memory, host),
            Err(SpaceError::Physical(super::super::Error::Exhausted))
        ));
        assert_eq!(memory.commit_available(), 1);
        assert_eq!(list.count(), 0);
        for frame in pressure.into_iter().chain(held) {
            memory.release(frame).unwrap();
        }
        assert_eq!(memory.statistics().free_pages, free);
    }
}
