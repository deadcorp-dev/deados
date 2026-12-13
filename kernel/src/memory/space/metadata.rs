//! Sparse mapping metadata: each 256 KiB virtual group owns one physical
//! record page. The bounded sorted directory owns only descriptors, not
//! preallocated user mapping records.
use super::{Frame, Mapping, PhysicalMemory, SpaceError};
use core::ops::{Index, IndexMut};
#[cfg(test)]
extern crate std;

const GROUP_SLOTS: usize = 64;
const _: () = assert!(GROUP_SLOTS <= u8::MAX as usize);
pub(super) const GROUP_BYTES: u64 = GROUP_SLOTS as u64 * 4096;
// A descriptor covers 256 KiB. The 6144-group ceiling admits up to
// 1536 MiB of logical leaves without preallocating their contents.
const GROUPS: usize = 6144;
/// Even a fully populated directory cannot commit more process pages.
pub const MAX_DYNAMIC_BYTES:u64=GROUPS as u64*GROUP_BYTES;
type Records = [Option<Mapping>; GROUP_SLOTS];
const _: () = assert!(core::mem::size_of::<Records>() <= 4096);
const _: () = assert!(core::mem::align_of::<Records>() <= 4096);

/// One initialized page of opaque logical mapping records. Architecture
/// code establishes the association between the Frame and this storage.
#[repr(C, align(4096))]
#[derive(Debug)]
pub struct MetadataPage(Records);
impl MetadataPage {
    pub const fn new() -> Self {
        Self([const { None }; GROUP_SLOTS])
    }
}
impl Default for MetadataPage {
    fn default() -> Self {
        Self::new()
    }
}
const _: () = assert!(core::mem::size_of::<MetadataPage>() == 4096);

#[derive(Debug)]
enum Storage {
    Physical(&'static mut MetadataPage),
    #[cfg(test)]
    Host(std::boxed::Box<MetadataPage>),
}
#[derive(Debug)]
pub struct MetadataAllocation {
    frame: Frame,
    storage: Storage,
}
impl MetadataAllocation {
    /// Bind a freshly allocated, exclusively owned frame to its initialized
    /// metadata page. The architecture grants the unique reference, and
    /// the mapping owner never permits it to escape.
    pub fn new(frame: Frame, storage: &'static mut MetadataPage) -> Self {
        Self {
            frame,
            storage: Storage::Physical(storage),
        }
    }
    #[cfg(test)]
    pub(super) fn host(frame: Frame) -> Self {
        Self {
            frame,
            storage: Storage::Host(std::boxed::Box::new(MetadataPage::new())),
        }
    }
    fn records(&self) -> &Records {
        match &self.storage {
            Storage::Physical(page) => &page.0,
            #[cfg(test)]
            Storage::Host(page) => &page.0,
        }
    }
    fn records_mut(&mut self) -> &mut Records {
        match &mut self.storage {
            Storage::Physical(page) => &mut page.0,
            #[cfg(test)]
            Storage::Host(page) => &mut page.0,
        }
    }
    fn release(self, memory: &mut PhysicalMemory<'_>) {
        assert!(self.records().iter().all(Option::is_none));
        let Self { frame, storage } = self;
        // End the unique storage loan before the PFN can be reused.
        match storage {
            Storage::Physical(_) => {}
            #[cfg(test)]
            Storage::Host(page) => drop(page),
        }
        memory.release(frame).expect("owned metadata frame");
    }
}
// The provider consumes, rather than borrows, the noncopyable Frame.
// Refusal returns the original capability for rollback by the allocator.
pub type MetadataSource = fn(Frame) -> Result<MetadataAllocation, (SpaceError, Frame)>;

#[derive(Debug)]
struct Group {
    // A native user address needs at most 29 bits above the 256 KiB
    // boundary. Keep counts in the same eight bytes as the group number.
    number: u32,
    allocation: MetadataAllocation,
    // Invalidated by the sole mutable path to this group's records.
    counts: Option<(u8, u8)>,
}
impl Group {
    fn new(
        base: u64,
        memory: &mut PhysicalMemory<'_>,
        source: MetadataSource,
    ) -> Result<Self, SpaceError> {
        debug_assert_eq!(base % GROUP_BYTES, 0);
        let number = u32::try_from(base / GROUP_BYTES).map_err(|_| SpaceError::Capacity)?;
        let frame = memory.allocate().map_err(SpaceError::Physical)?;
        let allocation = match source(frame) {
            Ok(allocation) => allocation,
            Err((error, frame)) => {
                memory.release(frame).expect("unpublished metadata frame");
                return Err(error);
            }
        };
        Ok(Self { number, allocation, counts: None })
    }
    fn base(&self) -> u64 {
        u64::from(self.number) * GROUP_BYTES
    }
    fn records(&self) -> &Records {
        self.allocation.records()
    }
    fn records_mut(&mut self) -> &mut Records {
        self.counts = None;
        self.allocation.records_mut()
    }
    fn accounting(&mut self) -> (usize, usize) {
        let (resident, private) = *self.counts.get_or_insert_with(|| {
            let mut resident = 0;
            let mut private = 0;
            for mapping in self.allocation.records().iter().flatten() {
                resident += u8::from(mapping.frame.address().is_some());
                private += u8::from(mapping.frame.private_commit());
            }
            (resident, private)
        });
        (usize::from(resident), usize::from(private))
    }
    fn release(self, memory: &mut PhysicalMemory<'_>) {
        self.allocation.release(memory)
    }
}
#[derive(Debug)]
struct Dynamic {
    source: MetadataSource,
    #[cfg(not(test))]
    groups: [Option<Group>; GROUPS],
    // Host tests run on small worker stacks. Keep the same bounded
    // directory and indexing while moving its storage off those stacks.
    #[cfg(test)]
    groups: std::boxed::Box<[Option<Group>]>,
    count: usize,
    limit: usize,
    prune: bool,
}
impl Dynamic {
    fn search(&self, base: u64) -> Result<usize, usize> {
        self.groups[..self.count].binary_search_by_key(&base, |g| g.as_ref().unwrap().base())
    }
    fn locate(&self, address: u64) -> Option<usize> {
        let base = address & !(GROUP_BYTES - 1);
        let index = self.search(base).ok()?;
        Some(index * GROUP_SLOTS + ((address - base) / 4096) as usize)
    }
    fn ensure(&mut self, base: u64, memory: &mut PhysicalMemory<'_>) -> Result<(), SpaceError> {
        let Err(index) = self.search(base) else {
            return Ok(());
        };
        if self.count >= self.limit {
            return Err(SpaceError::Capacity);
        }
        let group = Group::new(base, memory, self.source)?;
        for i in (index..self.count).rev() {
            self.groups[i + 1] = self.groups[i].take();
        }
        self.groups[index] = Some(group);
        self.count += 1;
        self.prune = true;
        Ok(())
    }
    fn prune_empty(&mut self, memory: &mut PhysicalMemory<'_>) {
        if !self.prune {
            return;
        }
        let mut kept = 0;
        for i in 0..self.count {
            let group = self.groups[i].take().expect("live metadata group");
            if group.records().iter().all(Option::is_none) {
                group.release(memory);
            } else {
                self.groups[kept] = Some(group);
                kept += 1;
            }
        }
        self.count = kept;
        self.prune = false;
    }
}
/// Fixed inline mode retains the small boot verification and bounded unit
/// test profile. The desktop uses N=0 and physically allocated groups.
#[derive(Debug)]
pub(super) struct MappingStore<const N: usize> {
    inline: [Option<Mapping>; N],
    dynamic: Option<Dynamic>,
    owner: u64,
}
impl<const N: usize> MappingStore<N> {
    pub(super) fn fixed(owner: u64) -> Self {
        Self {
            inline: [const { None }; N],
            dynamic: None,
            owner,
        }
    }
    pub(super) fn growing(
        owner: u64,
        table_pages: usize,
        source: MetadataSource,
    ) -> Result<Self, SpaceError> {
        // The hardware pool already bounds the possible live leaf tables.
        let limit = table_pages
            .checked_mul(8)
            .ok_or(SpaceError::Capacity)?
            .min(GROUPS);
        if N != 0 || limit == 0 {
            return Err(SpaceError::Initialization);
        }
        Ok(Self {
            inline: [const { None }; N],
            owner,
            dynamic: Some(Dynamic {
                source,
                #[cfg(not(test))]
                groups: [const { None }; GROUPS],
                #[cfg(test)]
                groups: core::iter::repeat_with(|| None).take(GROUPS).collect(),
                count: 0,
                limit,
                prune: false,
            }),
        })
    }
    pub(super) fn owner(&self) -> u64 {
        self.owner
    }
    pub(super) fn limit(&self) -> usize {
        self.dynamic.as_ref().map_or(N, |d| d.limit * GROUP_SLOTS)
    }
    pub(super) fn len(&self) -> usize {
        self.dynamic.as_ref().map_or(N, |d| d.count * GROUP_SLOTS)
    }
    pub(super) fn iter(&self) -> impl Iterator<Item = &Option<Mapping>> {
        self.inline.iter().chain(
            self.dynamic
                .iter()
                .flat_map(|d| d.groups[..d.count].iter())
                .flat_map(|g| g.as_ref().unwrap().records().iter()),
        )
    }
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Option<Mapping>> {
        self.inline.iter_mut().chain(
            self.dynamic
                .iter_mut()
                .flat_map(|d| d.groups[..d.count].iter_mut())
                .flat_map(|g| g.as_mut().unwrap().records_mut().iter_mut()),
        )
    }
    // Only the dynamic store is sorted. Keep both boundary groups, since
    // either may also contain mappings just outside the requested interval.
    pub(super) fn candidate_slots(&self, start: u64, end: u64) -> core::ops::Range<usize> {
        let Some(d) = &self.dynamic else {
            return 0..N;
        };
        let groups = &d.groups[..d.count];
        let first = start & !(GROUP_BYTES - 1);
        let lower = groups.partition_point(|g| g.as_ref().unwrap().base() < first);
        let upper = groups.partition_point(|g| g.as_ref().unwrap().base() < end);
        lower * GROUP_SLOTS..upper * GROUP_SLOTS
    }

    pub(super) fn range(&self, start: u64, end: u64) -> impl Iterator<Item = &Mapping> {
        self.candidate_slots(start, end)
            .filter_map(|index| self[index].as_ref())
            .filter(move |m| (start..end).contains(&m.virtual_address))
    }

    pub(super) fn find_index(&self, address: u64) -> Option<usize> {
        if let Some(d) = &self.dynamic {
            let index = d.locate(address)?;
            self[index]
                .as_ref()
                .filter(|m| m.virtual_address == address)?;
            Some(index)
        } else {
            self.inline
                .iter()
                .position(|m| m.as_ref().is_some_and(|m| m.virtual_address == address))
        }
    }
    pub(super) fn find(&self, address: u64) -> Option<&Mapping> {
        self[self.find_index(address)?].as_ref()
    }
    pub(super) fn vacant_slot(&self, address: u64) -> Result<usize, SpaceError> {
        if let Some(d) = &self.dynamic {
            let index = d.locate(address).ok_or(SpaceError::Capacity)?;
            if self[index].is_some() {
                return Err(SpaceError::Paging(deados_paging::Error::AlreadyMapped));
            }
            Ok(index)
        } else {
            self.inline
                .iter()
                .position(Option::is_none)
                .ok_or(SpaceError::Capacity)
        }
    }
    pub(super) fn prepare_slot(
        &mut self,
        address: u64,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<usize, SpaceError> {
        if let Some(d) = &mut self.dynamic {
            d.ensure(address & !(GROUP_BYTES - 1), memory)?;
        }
        self.vacant_slot(address)
    }
    /// Allocate only the metadata groups that intersect this admitted range.
    /// Editor completion prunes every unused group on either outcome.
    pub(super) fn prepare_range(
        &mut self,
        start: u64,
        end: u64,
        missing: usize,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<(), SpaceError> {
        if let Some(d) = &mut self.dynamic {
            let start = start & !(GROUP_BYTES - 1);
            for base in (start..end).step_by(GROUP_BYTES as usize) {
                d.ensure(base, memory)?;
            }
        } else if missing > self.inline.iter().filter(|m| m.is_none()).count() {
            return Err(SpaceError::Capacity);
        }
        Ok(())
    }
    pub(super) fn mark_prune(&mut self) {
        if let Some(d) = &mut self.dynamic {
            d.prune = true;
        }
    }
    pub(super) fn prune_empty(&mut self, memory: &mut PhysicalMemory<'_>) {
        if let Some(d) = &mut self.dynamic {
            d.prune_empty(memory);
        }
    }
    pub(super) fn accounting(&mut self) -> (usize, usize) {
        let mut resident = 0;
        let mut private = 0;
        for mapping in self.inline.iter().flatten() {
            resident += usize::from(mapping.frame.address().is_some());
            private += usize::from(mapping.frame.private_commit());
        }
        if let Some(d) = &mut self.dynamic {
            for group in d.groups[..d.count].iter_mut().flatten() {
                let (r, p) = group.accounting();
                resident += r;
                private += p;
            }
        }
        (resident, private)
    }
    pub(super) fn metadata_pages(&self) -> usize {
        self.dynamic.as_ref().map_or(0, |d| d.count)
    }
    pub(super) fn release_all(&mut self, memory: &mut PhysicalMemory<'_>) {
        for mapping in self.iter_mut().filter_map(Option::take) {
            mapping.frame.release(memory);
        }
        self.mark_prune();
        self.prune_empty(memory);
    }
}
impl<const N: usize> Index<usize> for MappingStore<N> {
    type Output = Option<Mapping>;
    fn index(&self, index: usize) -> &Self::Output {
        if let Some(d) = &self.dynamic {
            &d.groups[index / GROUP_SLOTS].as_ref().unwrap().records()[index % GROUP_SLOTS]
        } else {
            &self.inline[index]
        }
    }
}
impl<const N: usize> IndexMut<usize> for MappingStore<N> {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        if let Some(d) = &mut self.dynamic {
            &mut d.groups[index / GROUP_SLOTS]
                .as_mut()
                .unwrap()
                .records_mut()[index % GROUP_SLOTS]
        } else {
            &mut self.inline[index]
        }
    }
}
