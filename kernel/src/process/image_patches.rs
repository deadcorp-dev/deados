//! Sparse temporary relocation/IAT pages. Each data or bookkeeping page
//! owns a distinct physical capability; no contiguous run is required.
use crate::arch::physical::{Physical, window};
use deados_kernel::memory::{
    Frame, ImagePatchStorage, PageInitializer, PhysicalMemory, SpaceError,
};

const GROUP_PAGES: usize = 128;
const GROUPS: usize = (512 * 1024 * 1024 / 4096) / GROUP_PAGES;
type Records = [Option<Frame>; GROUP_PAGES];
const _: () = assert!(core::mem::size_of::<Records>() <= 4096);
const _: () = assert!(core::mem::align_of::<Records>() <= 4096);

struct Group {
    owner: Frame,
    used: usize,
}
impl Group {
    fn new(memory: &mut PhysicalMemory<'_>) -> Result<Self, SpaceError> {
        let owner = memory.allocate().map_err(SpaceError::Physical)?;
        // SAFETY: the fresh exclusive frame belongs only to this metadata
        // owner. Install initialized Option records in its supervisor alias.
        unsafe {
            window::<Records>(owner.address()).write([const { None }; GROUP_PAGES]);
        }
        Ok(Self { owner, used: 0 })
    }
    fn records(&self) -> &Records {
        // SAFETY: the group owns initialized records for this entire loan.
        unsafe { &*window::<Records>(self.owner.address()) }
    }
    fn records_mut(&mut self) -> &mut Records {
        // SAFETY: exclusive group borrow; neither metadata nor patch data
        // has a user alias.
        unsafe { &mut *window::<Records>(self.owner.address()) }
    }
    fn release(mut self, memory: &mut PhysicalMemory<'_>) {
        for page in self.records_mut().iter_mut().filter_map(Option::take) {
            memory.release(page).expect("owned image patch");
        }
        memory.release(self.owner).expect("owned patch metadata");
    }
}
pub(super) struct PatchPages {
    groups: [Option<Group>; GROUPS],
}
impl PatchPages {
    pub(super) fn new() -> Self {
        Self {
            groups: [const { None }; GROUPS],
        }
    }
    fn index(rva: u32) -> Option<(usize, usize)> {
        let page = rva as usize / 4096;
        (rva & 4095 == 0 && page < GROUPS * GROUP_PAGES)
            .then_some((page / GROUP_PAGES, page % GROUP_PAGES))
    }
}
impl ImagePatchStorage for PatchPages {
    fn page(&self, rva: u32) -> Option<&[u8; 4096]> {
        let (group, slot) = Self::index(rva)?;
        let frame = self.groups[group].as_ref()?.records()[slot].as_ref()?;
        // SAFETY: the retained frame contains one initialized patch page,
        // and this shared borrow prevents any mutation or retirement.
        Some(unsafe { &*window::<[u8; 4096]>(frame.address()) })
    }
    fn page_mut(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        rva: u32,
        prefix: &[u8],
    ) -> Result<&mut [u8; 4096], SpaceError> {
        let (group, slot) = Self::index(rva).ok_or(SpaceError::Initialization)?;
        if self.groups[group].is_none() {
            self.groups[group] = Some(Group::new(memory)?);
        }
        let group = self.groups[group].as_mut().unwrap();
        if group.records()[slot].is_none() {
            let frame = memory.allocate().map_err(SpaceError::Physical)?;
            if let Err(error) = Physical.initialize(frame.address(), prefix) {
                memory.release(frame).expect("unpublished patch frame");
                return Err(error);
            }
            group.records_mut()[slot] = Some(frame);
            group.used += 1;
        }
        let frame = group.records_mut()[slot].as_mut().unwrap();
        // SAFETY: the patch owner is unique and every byte was initialized.
        Ok(unsafe { &mut *window::<[u8; 4096]>(frame.address()) })
    }
    fn release_page(&mut self, memory: &mut PhysicalMemory<'_>, rva: u32) {
        let (index, slot) = Self::index(rva).expect("mapped patch RVA");
        let group = self.groups[index].as_mut().expect("live patch group");
        let page = group.records_mut()[slot].take().expect("live patch page");
        memory.release(page).expect("retired image patch");
        group.used -= 1;
        if group.used == 0 {
            self.groups[index].take().unwrap().release(memory);
        }
    }
    fn release_all(&mut self, memory: &mut PhysicalMemory<'_>) {
        for group in self.groups.iter_mut().filter_map(Option::take) {
            group.release(memory);
        }
    }
}
impl Drop for PatchPages {
    fn drop(&mut self) {
        assert!(
            self.groups.iter().all(Option::is_none),
            "image patch owner not retired"
        );
    }
}
