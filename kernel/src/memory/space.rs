//! Address spaces retain every mapped physical-page capability. Construction
//! is detached; retirement requires the architecture to end CPU translation use.
use super::{
    Direction, Frame, PAGE_IN_BATCH, PagingSlot, PhysicalMemory, Protection, SharedFrame,
    StoredRun, UserLayout,
    physical::{Commitment, DiskFrame},
};
use crate::process::{PagedImage, ReadyImage};
mod image_pages;
pub use image_pages::ImagePatchStorage;
use deados_paging::{Builder, KernelLinks, Root, TableIo, TablePage};
mod metadata;
use metadata::MappingStore;
pub use metadata::{MAX_DYNAMIC_BYTES, MetadataAllocation, MetadataPage, MetadataSource};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpaceError {
    Paging(deados_paging::Error),
    Physical(super::Error),
    Capacity,
    Initialization,
    ForeignMemory,
    Active,
    NotCommitted,
    PagingIo,
}
/// Admission bounds for eager data, reconstructible image leaves and
/// guaranteed private initialization. Only the latter may use paging slots in
/// place of an ordinary RAM commitment. Metadata can be counted twice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MappingDemand {
    layout: UserLayout,
    data: usize,
    deferred: usize,
    overhead: usize,
}
impl MappingDemand {
    pub fn new_process() -> Self {
        Self::new_process_for(UserLayout::Native64)
    }
    pub fn for_layout(layout: UserLayout) -> Self {
        Self { layout, ..Self::default() }
    }
    pub fn new_process_for(layout: UserLayout) -> Self {
        // Two initial root tables; shared system data needs at most two more
        // tables and a mapping record group, but no new data frame.
        Self { layout, overhead: 5, ..Self::default() }
    }
    pub fn include(&mut self, base: u64, bytes: u64) -> Result<(), SpaceError> {
        let end = checked_range(self.layout, base, bytes)?;
        let data = self.data.checked_add((bytes / 4096) as usize)
            .ok_or(SpaceError::Capacity)?;
        let mut overhead = self.overhead;
        for span in [metadata::GROUP_BYTES, 1 << 21, 1 << 30, 1 << 39] {
            let groups = ((end - 1) / span - base / span + 1) as usize;
            overhead = overhead.checked_add(groups).ok_or(SpaceError::Capacity)?;
        }
        data.checked_add(overhead).and_then(|n| n.checked_add(self.deferred)).ok_or(SpaceError::Capacity)?;
        self.data = data;
        self.overhead = overhead;
        Ok(())
    }
    /// Immutable image pages may already have a fully initialized shared
    /// frame. They belong in the worst-case bound, not the mandatory
    /// private-data lower bound that can refuse admission before mapping.
    pub fn include_reusable(&mut self, base: u64, bytes: u64) -> Result<(), SpaceError> {
        self.include(base, bytes)?;
        let pages = (bytes / 4096) as usize;
        self.data -= pages;
        self.overhead += pages;
        Ok(())
    }
    /// Unpatched writable image pages need private commitment but no
    /// resident PFN yet. Patch targets may still need ordinary eager data;
    /// the real mapper owns the final checked admission and rollback.
    pub fn include_deferred_private(&mut self, base: u64, bytes: u64) -> Result<(), SpaceError> {
        self.include(base, bytes)?;
        let pages = (bytes / 4096) as usize;
        self.data -= pages;
        self.deferred += pages;
        Ok(())
    }
    pub fn data(self) -> usize { self.data }
    pub fn deferred_pages(self) -> usize { self.deferred }
    pub fn upper_bound(self) -> usize { self.data + self.deferred + self.overhead }
    pub fn ordinary_minimum(self, paging_available: usize) -> usize {
        self.data + self.deferred.saturating_sub(paging_available)
    }
    pub fn ordinary_bound(self, paging_available: usize) -> usize {
        self.ordinary_minimum(paging_available) + self.overhead
    }
    pub fn prefer_disk(self, memory: &PhysicalMemory<'_>) -> bool {
        self.deferred != 0 && memory.paging_available() != 0 && memory.commit_available() < self.upper_bound()
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Write,
    Execute,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrivateVictim {
    Any,
    Ram,
    Disk,
}
pub trait PageInitializer {
    /// Initialize the entire owned page, zeroing bytes after the supplied prefix.
    /// The architecture implements the physical-memory association and writes.
    fn initialize(&mut self, physical: u64, prefix: &[u8]) -> Result<(), SpaceError>;
    /// Copy a retained shared page into a fresh private frame with the root
    /// retired. Implementations without physical backing cannot grant it.
    fn copy_shared(&mut self, _physical: u64, _source: &SharedFrame) -> Result<(), SpaceError> {
        Err(SpaceError::Initialization)
    }
}
pub trait RootRetirement {
    /// End every CPU's use of this root, including cached translations, before
    /// returning success. The current platform joins AP user slices and
    /// retires non-global translations with PCID disabled.
    fn retire(&mut self, physical_root: u64) -> Result<(), SpaceError>;
}
/// Entire owned private-page transfers. Writes may be staged in transport
/// buffers; none may be published before its flush succeeds.
/// The disk owner does not publish mappings or manage slot lifetimes.
pub trait PageIo {
    fn stage_page_out(&mut self, slot: &PagingSlot, frame: &Frame) -> Result<(), SpaceError>;
    fn flush_page_out(&mut self) -> Result<(), SpaceError>;
    /// Retire any unsubmitted candidates before their slot capabilities
    /// can be reused. Synchronous implementations have nothing to discard.
    fn abort_page_out(&mut self) {}
    fn page_in(&mut self, slot: &PagingSlot, frame: &Frame) -> Result<(), SpaceError>;
    /// Populate every fresh, unpublished frame in a contiguous slot run.
    /// On failure the memory owner discards all of these candidate frames.
    fn page_in_batch(&mut self, reads: &[PageRead<'_>]) -> Result<(), SpaceError> {
        for read in reads {
            self.page_in(read.slot, read.frame)?;
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
pub struct PageRead<'a> {
    pub slot: &'a PagingSlot,
    pub frame: &'a Frame,
}
// Bound the number of unpublished slot reservations and resident frames
// held through a single flush, independent of the requested trim size.
const PAGE_OUT_BATCH: usize = 16;
struct StagedPageOut {
    index: usize,
    fresh: Option<PagingSlot>,
}
#[derive(Debug)]
struct Mapping {
    virtual_address: u64,
    frame: Backing,
    protection: Protection,
    // A private page locked by its owner cannot be selected for paging.
    locked: bool,
    priority: u8,
    // Only set during eager zeroed admission for exact rollback.
    staged: bool,
}
#[derive(Debug)]
enum Backing {
    Private(Frame),
    /// Resident private VM or image-data commitment, eligible for pageout.
    Pageable(Frame),
    /// A paging slot is the commitment, not an additional RAM charge.
    DiskDemand(PagingSlot),
    PagedOut(PagingSlot),
    DiskResident {
        slot: PagingSlot,
        frame: DiskFrame,
    },
    Shared(SharedFrame),
    /// Immutable loader mappings are not section views and cannot become
    /// writable through the generic private protection path.
    // The boolean records exact reconstruction from the captured file.
    // Eager relocation/IAT variants are immutable but not discardable.
    ImageShared(SharedFrame, bool),
    ImagePrivate(Frame, bool),
    /// The loader retains a validated, reconstructible PE file page.
    /// The nonpresent PTE is the same marker used by section placeholders,
    /// but image lifetime/access policy belongs to the loader.
    ImagePending,
    /// An unpatched writable image initializer, guaranteed by a private
    /// charge. First access uses the image-file lease, never stale slots.
    ImageDataPending(Commitment),
    DiskImageDataPending(PagingSlot),
    // Unmodified initializers may share an immutable frame while retaining
    // their own private write commitment. Exclusive fallbacks consume the
    // charge early but keep the same read-only COW protection.
    ImageCopyShared { shared: SharedFrame, charge: Commitment },
    DiskImageCopyShared { shared: SharedFrame, slot: PagingSlot },
    ImageCopyExclusive(Frame),
    DiskImageCopyExclusive { slot: PagingSlot, frame: DiskFrame },
    CopyShared {
        shared: SharedFrame,
        charge: Commitment,
    },
    CopyPrivate(Frame),
    SectionPending(Option<Commitment>),
    DemandZero(Commitment),
}
// The boot dispatcher constructs bounded mapping owners on a fixed stack.
// Disk-backed residents must not increase the size of every mapping.
const _: () = assert!(core::mem::size_of::<Backing>() <= 32);
impl Backing {
    fn address(&self) -> Option<u64> {
        match self {
            Self::Private(f) | Self::Pageable(f) | Self::CopyPrivate(f) | Self::ImagePrivate(f, _) | Self::ImageCopyExclusive(f) => Some(f.address()),
            Self::Shared(f) | Self::ImageShared(f, _) | Self::CopyShared { shared: f, .. } | Self::ImageCopyShared { shared: f, .. } | Self::DiskImageCopyShared { shared: f, .. } => Some(f.address()),
            Self::DiskResident { frame, .. } | Self::DiskImageCopyExclusive { frame, .. } => Some(frame.frame().address()),
            Self::ImagePending
            | Self::DemandZero(_)
            | Self::ImageDataPending(_)
            | Self::DiskImageDataPending(_)
            | Self::SectionPending(_)
            | Self::PagedOut(_)
            | Self::DiskDemand(_) => None,
        }
    }
    fn owned_by(&self, memory: &PhysicalMemory<'_>) -> bool {
        match self {
            Self::Private(f) | Self::Pageable(f) | Self::CopyPrivate(f) | Self::ImagePrivate(f, _) | Self::ImageCopyExclusive(f) => memory.owns(f),
            Self::Shared(f) | Self::ImageShared(f, _) => memory.owns_shared(f),
            Self::CopyShared { shared, charge } | Self::ImageCopyShared { shared, charge } => {
                memory.owns_shared(shared) && memory.owns_commit(charge)
            }
            Self::DiskImageCopyShared { shared, slot } => {
                memory.owns_shared(shared) && memory.owns_paging_slot(slot)
            }
            Self::DemandZero(c) | Self::ImageDataPending(c) => memory.owns_commit(c),
            Self::PagedOut(slot) | Self::DiskDemand(slot) | Self::DiskImageDataPending(slot) => memory.owns_paging_slot(slot),
            Self::DiskResident { slot, frame } | Self::DiskImageCopyExclusive { slot, frame } => {
                memory.owns_paging_slot(slot) && memory.owns_disk_frame(frame)
            }
            Self::SectionPending(c) => c.as_ref().is_none_or(|charge| memory.owns_commit(charge)),
            Self::ImagePending => true,
        }
    }
    fn private_commit(&self) -> bool {
        !matches!(
            self,
            Self::Shared(_) | Self::ImageShared(..) | Self::ImagePrivate(_, true)
                | Self::ImagePending | Self::SectionPending(None)
        )
    }
    fn is_view(&self) -> bool {
        matches!(
            self,
            Self::Shared(_)
                | Self::CopyShared { .. }
                | Self::CopyPrivate(_)
                | Self::SectionPending(_)
        )
    }
    fn is_copy(&self) -> bool {
        matches!(self, Self::CopyShared { .. } | Self::CopyPrivate(_))
    }
    fn immutable_image(&self) -> bool {
        matches!(self, Self::ImageShared(..) | Self::ImagePrivate(..) | Self::ImagePending)
    }
    fn image_copy(&self) -> bool {
        matches!(self, Self::ImageCopyShared { .. } | Self::DiskImageCopyShared { .. }
            | Self::ImageCopyExclusive(_) | Self::DiskImageCopyExclusive { .. })
    }
    fn reconstructible_image(&self) -> bool {
        matches!(self, Self::ImageShared(_, true) | Self::ImagePrivate(_, true)) || self.image_copy()
    }
    fn needs_materialization(&self, access: Access) -> bool {
        matches!(
            self,
            Self::DemandZero(_) | Self::SectionPending(_) | Self::ImagePending | Self::PagedOut(_) | Self::DiskDemand(_) | Self::ImageDataPending(_) | Self::DiskImageDataPending(_)
        ) || (access == Access::Write && (matches!(self, Self::CopyShared { .. }) || self.image_copy()))
    }
    fn release(self, memory: &mut PhysicalMemory<'_>) {
        match self {
            Self::Private(f) | Self::Pageable(f) | Self::CopyPrivate(f) | Self::ImagePrivate(f, _) | Self::ImageCopyExclusive(f) => {
                memory.release(f).expect("owned private frame")
            }
            Self::CopyShared { shared, charge } | Self::ImageCopyShared { shared, charge } => {
                memory
                    .release_shared(shared)
                    .expect("owned COW shared reference");
                memory.release_commit(charge).expect("owned COW commitment");
            }
            Self::DiskImageCopyShared { shared, slot } => {
                memory.release_shared(shared).expect("owned COW image reference");
                memory.release_paging_slot(slot).expect("owned COW image slot");
            }
            Self::Shared(f) | Self::ImageShared(f, _) => memory
                .release_shared(f)
                .expect("owned shared frame reference"),
            Self::DemandZero(c) | Self::ImageDataPending(c) | Self::SectionPending(Some(c)) => {
                memory.release_commit(c).expect("owned commitment")
            }
            Self::SectionPending(None) | Self::ImagePending => {}
            Self::PagedOut(slot) | Self::DiskDemand(slot) | Self::DiskImageDataPending(slot) => {
                memory.release_paging_slot(slot).expect("owned paging slot");
            }
            Self::DiskResident { slot, frame } | Self::DiskImageCopyExclusive { slot, frame } => {
                memory.release_disk_frame(frame);
                memory
                    .release_paging_slot(slot)
                    .expect("owned resident paging slot");
            }
        }
    }
}
#[derive(Debug)]
pub struct SpaceBuilder<'t, 'p, 'b, const N: usize> {
    tables: Option<Builder<'t, Frame>>,
    memory: &'p mut PhysicalMemory<'b>,
    pages: MappingStore<N>,
}
#[derive(Debug)]
pub struct AddressSpace<const N: usize> {
    root: Root<Frame>,
    pages: MappingStore<N>,
    private_cursor: usize,
    image_cursor: usize,
}
/// A stopped address space's exclusive mapping and physical-page loan.
pub struct SpaceEditor<'a, 't, 'p, 'b, const N: usize> {
    tables: &'a mut Builder<'t, Frame>,
    pages: &'a mut MappingStore<N>,
    memory: &'p mut PhysicalMemory<'b>,
    private_cursor: &'a mut usize,
    image_cursor: &'a mut usize,
}
impl<const N: usize> SpaceEditor<'_, '_, '_, '_, N> {
    /// Map an independent file-data snapshot in a wholly unused reservation.
    /// Every byte is read-only and non-executable; failure rolls back only
    /// pages created here. This does not admit executable PE code.
    pub fn read_only_data(
        &mut self,
        base: u64,
        bytes: &[u8],
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        let length = bytes.len() as u64;
        let end = checked_range(self.tables.layout(), base, length)?;
        if self.pages.range(base, end).next().is_some() {
            return Err(SpaceError::Initialization);
        }
        for offset in (0..bytes.len()).step_by(4096) {
            if let Err(error) = self.map(
                base + offset as u64,
                Protection::Read,
                &bytes[offset..offset + 4096],
                writer,
            ) {
                self.unmap_range(base, length)
                    .expect("new data mapping rollback");
                return Err(error);
            }
        }
        Ok(())
    }
    pub fn map(
        &mut self,
        address: u64,
        protection: Protection,
        prefix: &[u8],
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        map_page(
            self.tables,
            self.pages,
            self.memory,
            address,
            protection,
            prefix,
            writer,
        )
    }
    /// Construct a bound DLL in a wholly unused reservation. Failure retires
    /// every page staged by this operation without touching other mappings.
    pub fn image(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        self.image_with(image, writer, |_, _, _, _| Ok(None))
    }
    /// Map a fully validated page plan into a new image reservation.
    /// Patch storage and all newly published leaves roll back on failure.
    pub fn demand_paged_image_with(
        &mut self,
        image: &PagedImage<'_, '_>,
        patches: &mut impl ImagePatchStorage,
        writer: &mut impl PageInitializer,
        shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        self.demand_paged_image_from_with(image, patches, writer, false,
            |rva, page| Ok(image.plan().copy_page(rva, page)?), shared)
    }
    pub fn demand_paged_image_from_with(
        &mut self,
        image: &PagedImage<'_, '_>,
        patches: &mut impl ImagePatchStorage,
        writer: &mut impl PageInitializer,
        prefer_disk: bool,
        mut read: impl FnMut(u32, &mut [u8; 4096]) -> Result<(), SpaceError>,
        mut shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        let base = image.base();
        let bytes = image.byte_len();
        let end = checked_range(self.tables.layout(), base, bytes)?;
        if self.pages.range(base, end).next().is_some() {
            return Err(SpaceError::Initialization);
        }
        let result = image_pages::map_paged_image(
            self.tables, self.pages, self.memory, image, patches, writer, prefer_disk, &mut read, &mut shared,
        );
        if result.is_err() {
            self.unmap_range(base, bytes).expect("new page-planned image rollback");
        }
        result
    }
    /// Map a validated SEC_IMAGE view without loader fixups, import binding,
    /// module registration or execution. Clean pages use the same source
    /// placeholders as loader-owned images, including writable COW bytes.
    pub fn map_image_view(
        &mut self, file: &deados_pe::File<'_>, base: u64, offset: u64, bytes: u64,
        prefer_disk: bool, writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        let end = checked_range(self.tables.layout(), base, bytes)?;
        if offset & 4095 != 0
            || offset.checked_add(bytes).is_none_or(|n| n > u64::from(file.image_bytes))
            || self.pages.range(base, end).next().is_some()
        {
            return Err(SpaceError::Initialization);
        }
        let result = (|| {
            for segment in crate::process::image_view_segments(file, base, offset, bytes) {
                for address in (segment.base..segment.base + segment.bytes).step_by(4096) {
                    let rva = u32::try_from(offset + address - base).map_err(|_| SpaceError::Initialization)?;
                    let (_, raw_bytes) = file.image_page_range(rva).ok_or(SpaceError::Initialization)?;
                    if segment.protection == Protection::ReadWrite {
                        // SEC_IMAGE zero tails initially report write-copy,
                        // but materialize directly as private zeroed pages.
                        map_private_image_pending(self.tables, self.pages, self.memory,
                            address, Protection::WriteCopy, prefer_disk, raw_bytes != 0)?;
                    } else {
                        map_image_page(self.tables, self.pages, self.memory, address,
                            segment.protection, &[], writer, &mut |_,_,_,_| unreachable!(), true)?;
                    }
                }
            }
            Ok(())
        })();
        if result.is_err() {
            self.unmap_range(base, bytes).expect("new image view rollback");
        }
        result
    }

    /// A provider may return an independently retained immutable frame
    /// matching this fully bound page. The mapping consumes that loan,
    /// including releasing it on any admission failure.
    pub fn image_with(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
        shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        self.image_impl(image, writer, false, shared)
    }
    /// Defer immutable pages whose initialized bytes match the retained
    /// file prefix and zero padding. Changed pages are still mapped eagerly.
    pub fn demand_image_with(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
        shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        self.image_impl(image, writer, true, shared)
    }
    fn image_impl(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
        demand: bool,
        mut shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        if image.address_layout() != self.tables.layout() {
            return Err(SpaceError::Initialization);
        }
        let base = image.base();
        let bytes = image.bytes().len() as u64;
        let end = checked_range(self.tables.layout(), base, bytes)?;
        if self.pages.range(base, end).next().is_some() {
            return Err(SpaceError::Initialization);
        }
        for segment in image.segments() {
            for offset in (0..segment.bytes).step_by(4096) {
                let address = segment.base + offset;
                let source = (address - base) as usize;
                let result = image
                    .bytes()
                    .get(source..source + 4096)
                    .ok_or(SpaceError::Initialization)
                    .and_then(|prefix| map_image_page(
                        self.tables, self.pages, self.memory, address,
                        segment.protection, prefix, writer, &mut shared,
                        demand && image.unchanged_page(address, prefix),
                    ));
                if let Err(error) = result {
                    self.unmap_range(base, bytes)
                        .expect("new DLL mapping rollback");
                    return Err(error);
                }
            }
        }
        Ok(())
    }
    /// Populate only a validated pending image leaf. The loader supplies
    /// its original bytes, with the same protection/file identity as at
    /// admission. No frame or loan survives an unsuccessful transition.
    pub fn attach_image(
        &mut self,
        address: u64,
        access: Access,
        bytes: &[u8; 4096],
        writer: &mut impl PageInitializer,
        shared: impl FnOnce(&mut PhysicalMemory<'_>, Protection, &[u8]) -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        let page = address & !4095;
        let index = self.pages.find_index(page).ok_or(SpaceError::NotCommitted)?;
        let mapping = self.pages[index].as_ref().unwrap();
        let protection = mapping.protection;
        if !allows(protection, access) || !matches!(mapping.frame, Backing::ImagePending) {
            return Err(SpaceError::Initialization);
        }
        self.validate_mapping(mapping)?;
        let backing = match shared(self.memory, protection, bytes)? {
            Some(frame) => {
                assert!(self.memory.owns_shared(&frame), "owned image fault loan");
                Backing::ImageShared(frame, true)
            }
            None => {
                let frame = self.memory.allocate().map_err(SpaceError::Physical)?;
                if let Err(error) = writer.initialize(frame.address(), bytes) {
                    self.memory.release(frame).expect("unpublished image frame");
                    return Err(error);
                }
                Backing::ImagePrivate(frame, true)
            }
        };
        if let Err(error) = self.tables.attach_section(page, backing.address().unwrap(), protection) {
            backing.release(self.memory);
            return Err(SpaceError::Paging(error));
        }
        self.pages[index] = Some(Mapping {
            virtual_address: page,
            frame: backing,
            protection,
            priority: 5,
            locked: false,
            staged: false,
        });
        Ok(())
    }

    /// Attach an immutable initializer frame without consuming the private
    /// write charge. A first write or an unavailable pool uses the exclusive
    /// initialization path instead. No writable shared PTE is published.
    pub fn attach_image_copy(
        &mut self,
        address: u64,
        access: Access,
        bytes: &[u8; 4096],
        shared: impl FnOnce(&mut PhysicalMemory<'_>, Protection, &[u8]) -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<bool, SpaceError> {
        let page = address & !4095;
        let index = self.pages.find_index(page).ok_or(SpaceError::NotCommitted)?;
        let mapping = self.pages[index].as_ref().unwrap();
        if !allows(mapping.protection, access)
            || !matches!(mapping.frame, Backing::ImageDataPending(_) | Backing::DiskImageDataPending(_))
        {
            return Err(SpaceError::Initialization);
        }
        self.validate_mapping(mapping)?;
        if access != Access::Read || mapping.protection != Protection::WriteCopy {
            return Ok(false);
        }
        let Some(shared) = shared(self.memory, Protection::WriteCopy, bytes)? else {
            return Ok(false);
        };
        assert!(self.memory.owns_shared(&shared), "owned image COW loan");
        if let Err(error) = self.tables.materialize(page, shared.address(), Protection::WriteCopy) {
            self.memory.release_shared(shared).expect("unpublished image COW loan");
            return Err(SpaceError::Paging(error));
        }
        let mapping = self.pages[index].as_mut().unwrap();
        let old = core::mem::replace(&mut mapping.frame, Backing::ImagePending);
        mapping.frame = match old {
            Backing::ImageDataPending(charge) => Backing::ImageCopyShared { shared, charge },
            Backing::DiskImageDataPending(slot) => Backing::DiskImageCopyShared { shared, slot },
            _ => unreachable!("checked image initializer"),
        };
        Ok(true)
    }

    /// Resolve an admitted writable raw initializer. Source I/O completed
    /// before entering the editor. The frame is exclusively private from
    /// first publication. Reads retain COW protection; writes become pageable.
    pub fn attach_image_data(
        &mut self, address: u64, access: Access, bytes: &[u8; 4096], writer: &mut impl PageInitializer,
    ) -> Result<bool, SpaceError> {
        let page = address & !4095;
        let index = self.pages.find_index(page).ok_or(SpaceError::NotCommitted)?;
        let mapping = self.pages[index].as_ref().unwrap();
        if !allows(mapping.protection, access) { return Err(SpaceError::Initialization); }
        self.validate_mapping(mapping)?;
        match mapping.frame {
            Backing::ImageDataPending(_) => self.materialize_ram_demand(index, bytes, access, writer),
            Backing::DiskImageDataPending(_) => {
                let clean = mapping.protection == Protection::WriteCopy && access == Access::Read;
                let protection = if clean { Protection::WriteCopy } else { Protection::ReadWrite };
                let frame = self.memory.allocate_disk_frame().map_err(SpaceError::Physical)?;
                let physical = frame.frame().address();
                // Never read the reserved slot: its initial contents are
                // supplied by the image source, not the paging device.
                if let Err(error) = writer.initialize(physical, bytes).and_then(|()|
                    self.tables.materialize(page, physical, protection).map_err(SpaceError::Paging)) {
                    self.memory.release_disk_frame(frame);
                    return Err(error);
                }
                let mapping = self.pages[index].as_mut().unwrap();
                let old = core::mem::replace(&mut mapping.frame, Backing::SectionPending(None));
                let Backing::DiskImageDataPending(slot) = old else { unreachable!() };
                mapping.protection = protection;
                mapping.frame = if clean { Backing::DiskImageCopyExclusive { slot, frame } }
                    else { Backing::DiskResident { slot, frame } };
                Ok(true)
            }
            _ => Err(SpaceError::Initialization),
        }
    }

    /// Map the identical physical frames into another stopped user root.
    /// Every view independently retains the section backing.
    pub fn map_shared_range(
        &mut self,
        base: u64,
        frames: &[Option<SharedFrame>],
        protection: Protection,
    ) -> Result<(), SpaceError> {
        let bytes = (frames.len() as u64)
            .checked_mul(4096)
            .ok_or(SpaceError::Initialization)?;
        let end = checked_range(self.tables.layout(), base, bytes)?;
        if frames.len() > self.pages.limit() {
            return Err(SpaceError::Capacity);
        }
        if self.pages.range(base, end).next().is_some()
            || frames
                .iter()
                .any(|f| f.as_ref().is_none_or(|f| !self.memory.owns_shared(f)))
        {
            return Err(SpaceError::Initialization);
        }
        prepare_tables(self.tables, self.memory, base, end)?;
        for address in (base..end).step_by(4096) {
            if !self.tables.vacant(address).map_err(SpaceError::Paging)? {
                return Err(SpaceError::ForeignMemory);
            }
        }
        self.pages
            .prepare_range(base, end, frames.len(), self.memory)?;
        // NT charges the entire view, not just the pages actually copied.
        if protection == Protection::WriteCopy && frames.len() > self.memory.commit_available() {
            return Err(SpaceError::Physical(super::Error::Exhausted));
        }
        for (index, frame) in frames.iter().enumerate() {
            let address = base + index as u64 * 4096;
            let retained = match self.memory.retain_shared(frame.as_ref().unwrap()) {
                Ok(retained) => retained,
                Err(error) => {
                    if index != 0 {
                        self.unmap_shared_range(base, index as u64 * 4096)
                            .expect("view rollback");
                    }
                    return Err(SpaceError::Physical(error));
                }
            };
            let frame = if protection == Protection::WriteCopy {
                let charge = self.memory.reserve_commit().expect("admitted COW charge");
                Backing::CopyShared {
                    shared: retained,
                    charge,
                }
            } else {
                Backing::Shared(retained)
            };
            if let Err(error) = self
                .tables
                .map(address, frame.address().unwrap(), protection)
            {
                frame.release(self.memory);
                if index != 0 {
                    self.unmap_shared_range(base, index as u64 * 4096)
                        .expect("view rollback");
                }
                return Err(SpaceError::Paging(error));
            }
            let slot = self.pages.vacant_slot(address).expect("admitted view slot");
            self.pages[slot] = Some(Mapping {
                virtual_address: address,
                frame,
                protection,
                priority: 5,
                locked: false,
                staged: false,
            });
        }
        Ok(())
    }

    /// Admit a section view without selecting any backing PFNs. The World
    /// view owner retains the section and resolves its shared page identity.
    /// A COW view independently reserves a private charge for each page.
    pub fn reserve_shared_range(
        &mut self,
        base: u64,
        bytes: u64,
        protection: Protection,
    ) -> Result<(), SpaceError> {
        let end = checked_range(self.tables.layout(), base, bytes)?;
        let count = (bytes / 4096) as usize;
        if count > self.pages.limit() {
            return Err(SpaceError::Capacity);
        }
        if self.pages.range(base, end).next().is_some() {
            return Err(SpaceError::Initialization);
        }
        prepare_tables(self.tables, self.memory, base, end)?;
        for page in (base..end).step_by(4096) {
            if !self.tables.vacant(page).map_err(SpaceError::Paging)? {
                return Err(SpaceError::ForeignMemory);
            }
        }
        self.pages.prepare_range(base, end, count, self.memory)?;
        if protection == Protection::WriteCopy && count > self.memory.commit_available() {
            return Err(SpaceError::Physical(super::Error::Exhausted));
        }
        for page in (base..end).step_by(4096) {
            let charge = if protection == Protection::WriteCopy {
                Some(self.memory.reserve_commit().expect("admitted COW charge"))
            } else {
                None
            };
            self.tables
                .reserve_section(page)
                .expect("admitted section leaf");
            let slot = self.pages.vacant_slot(page).expect("admitted section slot");
            self.pages[slot] = Some(Mapping {
                virtual_address: page,
                protection,
                frame: Backing::SectionPending(charge),
                priority: 5,
                locked: false,
                staged: false,
            });
        }
        Ok(())
    }

    /// Attach only the retained shared frame selected by the section owner.
    /// The logical access must already be permitted. On failure, the
    /// placeholder and its independent COW charge remain valid.
    pub fn attach_shared(
        &mut self,
        address: u64,
        source: &SharedFrame,
        access: Access,
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        let page = address & !4095;
        let index = self
            .pages
            .find_index(page)
            .ok_or(SpaceError::NotCommitted)?;
        let mapping = self.pages[index].as_ref().unwrap();
        if !allows(mapping.protection, access)
            || !matches!(mapping.frame, Backing::SectionPending(_))
            || !self.memory.owns_shared(source)
        {
            return Err(SpaceError::Initialization);
        }
        self.validate_mapping(mapping)?;
        let protection = mapping.protection;
        let retained = self
            .memory
            .retain_shared(source)
            .map_err(SpaceError::Physical)?;
        if let Err(error) = self
            .tables
            .attach_section(page, retained.address(), protection)
        {
            self.memory
                .release_shared(retained)
                .expect("unpublished section alias");
            return Err(SpaceError::Paging(error));
        }
        let Mapping {
            virtual_address,
            protection,
            frame,
            ..
        } = self.pages[index].take().unwrap();
        let Backing::SectionPending(charge) = frame else {
            unreachable!()
        };
        let frame = match charge {
            Some(charge) => Backing::CopyShared {
                shared: retained,
                charge,
            },
            None => Backing::Shared(retained),
        };
        self.pages[index] = Some(Mapping {
            virtual_address,
            protection,
            frame,
            priority: 5,
            locked: false,
            staged: false,
        });
        // A first write into a COW view resolves both transitions at once.
        self.materialize(page, access, writer)?;
        Ok(())
    }

    /// Trim shared resident leaves to the original section placeholders.
    /// Private COW copies are not reconstructible from the file and remain
    /// resident; an untouched COW leaf retains its independent charge.
    pub fn trim_shared_range(&mut self, base: u64, bytes: u64) -> Result<usize, SpaceError> {
        self.trim_shared_range_if(base, bytes, |_| true)
    }

    /// Restore a bounded set of reconstructible image leaves to their
    /// original pending state. Modified writable images, eager bound bytes
    /// and ordinary mapped files cannot enter this path. Stopped translations
    /// are sampled before the frame loan can be released.
    pub fn trim_image_limited(
        &mut self,
        budget: usize,
        second_chance: bool,
    ) -> Result<usize, SpaceError> {
        let slots = self.pages.len();
        if slots == 0 || budget == 0 {
            return Ok(0);
        }
        let start = *self.image_cursor % slots;
        let mut detached = 0;
        for i in 0..slots {
            let index = (start + i) % slots;
            *self.image_cursor = (index + 1) % slots;
            let Some(mapping) = self.pages[index].as_ref() else { continue };
            if !mapping.frame.reconstructible_image() {
                continue;
            }
            if mapping.frame.image_copy() {
                if self.detach_clean_image_copy(index, second_chance)? {
                    detached += 1;
                    if detached == budget { break; }
                }
                continue;
            }
            self.validate_mapping(mapping)?;
            let physical = mapping.frame.address().unwrap();
            if second_chance && self.tables.sample_image_accessed(
                mapping.virtual_address, physical, mapping.protection,
            ).map_err(SpaceError::Paging)? {
                continue;
            }
            self.tables.detach_image(mapping.virtual_address, physical, mapping.protection)
                .map_err(SpaceError::Paging)?;
            let mapping = self.pages[index].as_mut().unwrap();
            core::mem::replace(&mut mapping.frame, Backing::ImagePending).release(self.memory);
            detached += 1;
            if detached == budget {
                break;
            }
        }
        Ok(detached)
    }

    /// A clean initializer still belongs to the image lease. Return to the
    /// same pending kind without paging I/O or giving up write commitment.
    fn detach_clean_image_copy(&mut self, index: usize, second_chance: bool) -> Result<bool, SpaceError> {
        let mapping = self.pages[index].as_ref().unwrap();
        assert!(mapping.frame.image_copy());
        self.validate_mapping(mapping)?;
        let physical = mapping.frame.address().unwrap();
        let address = mapping.virtual_address;
        if second_chance && self.tables.sample_image_accessed(address, physical, Protection::WriteCopy)
            .map_err(SpaceError::Paging)? {
            return Ok(false);
        }
        self.tables.detach_image_copy(address, physical).map_err(SpaceError::Paging)?;
        let mapping = self.pages[index].as_mut().unwrap();
        let backing = core::mem::replace(&mut mapping.frame, Backing::ImagePending);
        mapping.frame = match backing {
            Backing::ImageCopyShared { shared, charge } => {
                self.memory.release_shared(shared).expect("retired COW image alias");
                Backing::ImageDataPending(charge)
            }
            Backing::DiskImageCopyShared { shared, slot } => {
                self.memory.release_shared(shared).expect("retired COW image alias");
                Backing::DiskImageDataPending(slot)
            }
            Backing::ImageCopyExclusive(frame) => {
                self.memory.release(frame).expect("retired clean image frame");
                Backing::ImageDataPending(self.memory.reserve_commit().expect("restore image commitment"))
            }
            Backing::DiskImageCopyExclusive { slot, frame } => {
                self.memory.release_disk_frame(frame);
                Backing::DiskImageDataPending(slot)
            }
            _ => unreachable!("checked clean image backing"),
        };
        Ok(true)
    }

    /// Discard private contents now, retaining each charge and protection.
    /// Reserved holes and untouched demand-zero pages need no new backing.
    pub fn reset_private(&mut self, base: u64, bytes: u64) -> Result<(), SpaceError> {
        let end = checked_range(self.tables.layout(), base, bytes)?;
        for mapping in self.pages.range(base, end) {
            if mapping.locked || !matches!(
                mapping.frame,
                Backing::Pageable(_) | Backing::DiskResident { .. } | Backing::PagedOut(_)
                    | Backing::DemandZero(_) | Backing::DiskDemand(_)
            ) {
                return Err(SpaceError::Initialization);
            }
            self.validate_mapping(mapping)?;
        }
        for index in self.pages.candidate_slots(base, end) {
            let Some(mapping) = self.pages[index].as_mut() else { continue };
            if !(base..end).contains(&mapping.virtual_address)
                || matches!(mapping.frame, Backing::DemandZero(_) | Backing::DiskDemand(_))
            {
                continue;
            }
            // The root is retired for this edit. No page-in, new page tables
            // or additional commitment are required to replace these leaves.
            self.tables
                .reset_private(mapping.virtual_address, mapping.frame.address(), mapping.protection)
                .expect("validated private reset");
            let old = core::mem::replace(&mut mapping.frame, Backing::SectionPending(None));
            mapping.frame = match old {
                Backing::Pageable(frame) => {
                    self.memory.release(frame).expect("retired private frame");
                    Backing::DemandZero(self.memory.reserve_commit().expect("restore charge"))
                }
                Backing::DiskResident { slot, frame } => {
                    self.memory.release_disk_frame(frame);
                    Backing::DiskDemand(slot)
                }
                Backing::PagedOut(slot) => Backing::DiskDemand(slot),
                _ => unreachable!("checked reset backing"),
            };
        }
        Ok(())
    }

    /// Change private residency atomically after the caller has faulted
    /// in the range. A page has a single lock bit, not a reference count.
    pub fn set_private_lock(
        &mut self,
        base: u64,
        bytes: u64,
        lock: bool,
    ) -> Result<(), SpaceError> {
        let end = checked_range(self.tables.layout(), base, bytes)?;
        let mut added = 0;
        for page in (base..end).step_by(4096) {
            let m = self.pages.find(page).ok_or(SpaceError::NotCommitted)?;
            if !matches!(m.frame, Backing::Pageable(_) | Backing::DiskResident { .. })
                || (!lock && !m.locked)
            {
                return Err(SpaceError::Initialization);
            }
            added += usize::from(!m.locked);
        }
        if lock && self.pages.iter().flatten().filter(|m| m.locked).count() + added > 256 {
            return Err(SpaceError::Capacity);
        }
        for page in (base..end).step_by(4096) {
            let i = self.pages.find_index(page).expect("validated private mapping");
            self.pages[i].as_mut().unwrap().locked = lock;
        }
        Ok(())
    }

    /// Page out resident private pages; clean exclusive image pages can be
    /// discarded to their original initializer without writing a slot. Eager
    /// image patches, stacks, TEBs and private file COW copies stay pinned. A failed disk write does not retire the RAM leaf.
    pub fn trim_private(&mut self, io: &mut impl PageIo) -> Result<usize, SpaceError> {
        self.trim_private_limited(io, usize::MAX, false, PrivateVictim::Any, |_| true)
    }

    /// A bounded, optional second-chance sweep. Pool-only replacement can
    /// always use a resident disk page's existing slot, even on a full disk.
    pub fn trim_private_limited(
        &mut self,
        io: &mut impl PageIo,
        budget: usize,
        second_chance: bool,
        kind: PrivateVictim,
        mut eligible: impl FnMut(u64) -> bool,
    ) -> Result<usize, SpaceError> {
        let mut trimmed = 0;
        let slots = self.pages.len();
        if slots == 0 {
            return Ok(0);
        }
        let start = *self.private_cursor % slots;
        let mut batch = [const { None }; PAGE_OUT_BATCH];
        let mut staged = 0;
        let result = (|| {
            for i in 0..slots {
                if trimmed + staged == budget {
                    break;
                }
                let index = (start + i) % slots;
                *self.private_cursor = (index + 1) % slots;
                let Some(mapping) = self.pages[index].as_ref() else {
                    continue;
                };
                if mapping.locked {
                    continue;
                }
                // Exclusive image fallbacks consume actual private/disk
                // frames. Include them in the corresponding replacement
                // pass; pooled aliases themselves do not hold disk frames.
                let clean = match mapping.frame {
                    Backing::ImageCopyExclusive(_) => kind != PrivateVictim::Disk,
                    Backing::DiskImageCopyExclusive { .. } => kind != PrivateVictim::Ram,
                    _ => false,
                };
                if clean {
                    if eligible(mapping.virtual_address) && self.detach_clean_image_copy(index, second_chance)? {
                        trimmed += 1;
                    }
                    continue;
                }
                let (frame, existing) = match &mapping.frame {
                    Backing::Pageable(frame) if kind != PrivateVictim::Disk => (frame, None),
                    Backing::DiskResident { slot, frame } if kind != PrivateVictim::Ram => {
                        (frame.frame(), Some(slot))
                    }
                    _ => continue,
                };
                if !eligible(mapping.virtual_address) {
                    continue;
                }
                self.validate_mapping(mapping)?;
                // Low-priority private commitments do not get an
                // additional pass merely because they were accessed.
                if second_chance
                    && mapping.priority > 3
                    && self
                        .tables
                        .sample_private_accessed(
                            mapping.virtual_address,
                            frame.address(),
                            mapping.protection,
                        )
                        .map_err(SpaceError::Paging)?
                {
                    continue;
                }
                let fresh = if existing.is_none() {
                    match self.memory.reserve_paging_slot() {
                        Ok(slot) => Some(slot),
                        // Existing disk commitments can still be written when
                        // every slot is charged.
                        Err(super::Error::Exhausted) => continue,
                        Err(error) => return Err(SpaceError::Physical(error)),
                    }
                } else {
                    None
                };
                // Record ownership before I/O, including the currently
                // failing candidate. The frame/leaf remain authoritative.
                batch[staged] = Some(StagedPageOut { index, fresh });
                let slot = existing
                    .or(batch[staged].as_ref().unwrap().fresh.as_ref())
                    .unwrap();
                io.stage_page_out(slot, frame)?;
                staged += 1;
                if staged == PAGE_OUT_BATCH {
                    self.publish_private_batch(io, &mut batch[..staged])?;
                    trimmed += staged;
                    staged = 0;
                }
            }
            if staged != 0 {
                self.publish_private_batch(io, &mut batch[..staged])?;
                trimmed += staged;
            }
            Ok(trimmed)
        })();

        if result.is_err() {
            io.abort_page_out();
            // The failed batch has no published unflushed mappings. A failed
            // write to an already owned disk slot leaves its RAM frame as the
            // only authoritative data until another successful pageout.
            if let Some(entry) = batch.iter().flatten().next() {
                *self.private_cursor = entry.index;
            }
            for entry in batch.iter_mut().filter_map(Option::take) {
                if let Some(slot) = entry.fresh {
                    self.memory
                        .release_paging_slot(slot)
                        .expect("unpublished slot");
                }
            }
        }
        result
    }

    fn publish_private_batch(
        &mut self,
        io: &mut impl PageIo,
        batch: &mut [Option<StagedPageOut>],
    ) -> Result<(), SpaceError> {
        io.flush_page_out()?;
        // The root is retired throughout this edit: no user access can
        // change the resident bytes after staging or before publishing.
        for entry in batch {
            let index = entry.as_ref().unwrap().index;
            let mapping = self.pages[index].as_mut().unwrap();
            self.tables
                .page_out_private(
                    mapping.virtual_address,
                    mapping.frame.address().unwrap(),
                    mapping.protection,
                )
                .map_err(SpaceError::Paging)?;
            let old = core::mem::replace(&mut mapping.frame, Backing::SectionPending(None));
            let fresh = entry.take().unwrap().fresh;
            let slot = match old {
                Backing::Pageable(frame) => {
                    self.memory
                        .release(frame)
                        .expect("retired RAM-backed private frame");
                    fresh.expect("new disk commitment")
                }
                Backing::DiskResident { slot, frame } => {
                    self.memory.release_disk_frame(frame);
                    slot
                }
                _ => unreachable!(),
            };
            mapping.frame = Backing::PagedOut(slot);
        }
        Ok(())
    }

    /// Materialize a disk commitment from its stored bytes, or from zeros
    /// for a never-accessed commitment. Retain its slot while resident.
    /// Callers must arrange pool replacement before entering the editor.
    pub fn page_in_private(
        &mut self,
        address: u64,
        access: Access,
        io: &mut impl PageIo,
        writer: &mut impl PageInitializer,
    ) -> Result<bool, SpaceError> {
        let page = address & !4095;
        let index = self
            .pages
            .find_index(page)
            .ok_or(SpaceError::NotCommitted)?;
        let mapping = self.pages[index].as_ref().unwrap();
        if !allows(mapping.protection, access) {
            return Err(SpaceError::Initialization);
        }
        self.validate_mapping(mapping)?;
        let (slot, stored) = match &mapping.frame {
            Backing::PagedOut(slot) => (slot, true),
            Backing::DiskDemand(slot) => (slot, false),
            _ => return Ok(false),
        };
        // A zero-tail image page has no source data to preserve in a
        // shared alias; its first read or write consumes its private charge.
        let protection = if !stored && mapping.protection == Protection::WriteCopy {
            Protection::ReadWrite
        } else { mapping.protection };
        let frame = self
            .memory
            .allocate_disk_frame()
            .map_err(SpaceError::Physical)?;
        let physical = frame.frame().address();
        let initialized = if stored {
            io.page_in(slot, frame.frame())
        } else {
            writer.initialize(physical, &[])
        };
        let result = initialized.and_then(|()| {
            if stored {
                self.tables
                    .page_in_private(page, physical, protection)
            } else {
                self.tables.materialize(page, physical, protection)
            }
            .map_err(SpaceError::Paging)
        });
        if let Err(error) = result {
            self.memory.release_disk_frame(frame);
            return Err(error);
        }
        let mapping = self.pages[index].as_mut().unwrap();
        let old = core::mem::replace(&mut mapping.frame, Backing::SectionPending(None));
        let slot = match old {
            Backing::DiskDemand(slot) | Backing::PagedOut(slot) => slot,
            _ => unreachable!(),
        };
        mapping.protection = protection;
        mapping.frame = Backing::DiskResident { slot, frame };
        Ok(true)
    }

    /// Resolve a preselected contiguous run of stored slots. No allocation
    /// or I/O failure can publish a partially populated group. The caller
    /// supplies a capacity-limited run; this method never evicts a frame.
    pub fn page_in_stored_run(
        &mut self,
        run: StoredRun,
        access: Access,
        io: &mut impl PageIo,
    ) -> Result<usize, SpaceError> {
        if !(1..=PAGE_IN_BATCH).contains(&run.pages) {
            return Err(SpaceError::Capacity);
        }
        checked_range(self.tables.layout(), run.base, run.pages as u64 * 4096)?;
        let mut indices = [0; PAGE_IN_BATCH];
        let mut first = None;
        for (i, index) in indices[..run.pages].iter_mut().enumerate() {
            *index = self
                .pages
                .find_index(run.base + i as u64 * 4096)
                .ok_or(SpaceError::NotCommitted)?;
            let mapping = self.pages[*index].as_ref().unwrap();
            let Backing::PagedOut(slot) = &mapping.frame else {
                return Err(SpaceError::NotCommitted);
            };
            if !allows(mapping.protection, access) || !self.memory.owns_paging_slot(slot) {
                return Err(SpaceError::Initialization);
            }
            self.validate_mapping(mapping)?;
            let (start, protect) = *first.get_or_insert((slot.index(), mapping.protection));
            if start.checked_add(i) != Some(slot.index()) || protect != mapping.protection {
                return Err(SpaceError::Initialization);
            }
        }
        if self.memory.disk_frame_available() < run.pages {
            return Err(SpaceError::Physical(super::Error::Exhausted));
        }
        let mut frames = [const { None }; PAGE_IN_BATCH];
        let result = (|| {
            for target in &mut frames[..run.pages] {
                *target = Some(
                    self.memory
                        .allocate_disk_frame()
                        .map_err(SpaceError::Physical)?,
                );
            }
            let reads = core::array::from_fn::<_, PAGE_IN_BATCH, _>(|i| {
                // Unused array elements are never passed to the transport.
                let i = i.min(run.pages - 1);
                let mapping = self.pages[indices[i]].as_ref().unwrap();
                let Backing::PagedOut(slot) = &mapping.frame else {
                    unreachable!()
                };
                PageRead {
                    slot,
                    frame: frames[i].as_ref().unwrap().frame(),
                }
            });
            io.page_in_batch(&reads[..run.pages])?;
            // The stopped-root leaves were validated before any transfer.
            // All frames are fully initialized before the first publication.
            for (i, &index) in indices[..run.pages].iter().enumerate() {
                let mapping = self.pages[index].as_mut().unwrap();
                let physical = frames[i].as_ref().unwrap().frame().address();
                self.tables
                    .page_in_private(mapping.virtual_address, physical, mapping.protection)
                    .map_err(SpaceError::Paging)?;
                let old = core::mem::replace(&mut mapping.frame, Backing::SectionPending(None));
                let Backing::PagedOut(slot) = old else {
                    unreachable!()
                };
                mapping.frame = Backing::DiskResident {
                    slot,
                    frame: frames[i].take().unwrap(),
                };
            }
            Ok(run.pages)
        })();
        // Only unpublished candidates remain after a failed transfer or leaf
        // publication. Their original slot capabilities were never removed.
        for frame in frames.iter_mut().filter_map(Option::take) {
            self.memory.release_disk_frame(frame);
        }
        result
    }

    /// Sample the retained shared aliases only. The callback receives the
    /// virtual page and is called for accessed leaves; private copies and
    /// pending leaves have no bearing on the temperature of shared backing.
    pub fn sample_shared_range(
        &mut self,
        base: u64,
        bytes: u64,
        mut accessed: impl FnMut(u64),
    ) -> Result<(), SpaceError> {
        let end = self.validate_view_range(base, bytes)?;
        for mapping in self.pages.iter().flatten().filter(|m| {
            (base..end).contains(&m.virtual_address)
                && matches!(m.frame, Backing::Shared(_) | Backing::CopyShared { .. })
        }) {
            if self
                .tables
                .sample_section_accessed(
                    mapping.virtual_address,
                    mapping.frame.address().unwrap(),
                    mapping.protection,
                )
                .expect("validated shared view leaf")
            {
                accessed(mapping.virtual_address);
            }
        }
        Ok(())
    }

    fn validate_view_range(&self, base: u64, bytes: u64) -> Result<u64, SpaceError> {
        let end = checked_range(self.tables.layout(), base, bytes)?;
        self.validate_range(base, bytes)?;
        let count = self.pages.range(base, end).filter(|m| m.frame.is_view())
            .count();
        if count as u64 != bytes / 4096 {
            return Err(SpaceError::Initialization);
        }
        Ok(end)
    }

    /// Retire only selected aliases within an otherwise intact section view.
    /// The backing owner must establish that the selected pages are clean.
    pub fn trim_shared_range_if(
        &mut self,
        base: u64,
        bytes: u64,
        mut selected: impl FnMut(u64) -> bool,
    ) -> Result<usize, SpaceError> {
        let end = self.validate_view_range(base, bytes)?;
        let mut detached = 0;
        for mapping in self
            .pages
            .iter_mut()
            .flatten()
            .filter(|m| (base..end).contains(&m.virtual_address))
        {
            if !selected(mapping.virtual_address)
                || !matches!(
                    mapping.frame,
                    Backing::Shared(_) | Backing::CopyShared { .. }
                )
            {
                continue;
            }
            self.tables
                .detach_section(
                    mapping.virtual_address,
                    mapping.frame.address().unwrap(),
                    mapping.protection,
                )
                .expect("validated shared view leaf");
            let old = core::mem::replace(&mut mapping.frame, Backing::SectionPending(None));
            let (shared, charge) = match old {
                Backing::Shared(shared) => (shared, None),
                Backing::CopyShared { shared, charge } => (shared, Some(charge)),
                _ => unreachable!(),
            };
            mapping.frame = Backing::SectionPending(charge);
            self.memory
                .release_shared(shared)
                .expect("retired shared leaf");
            detached += 1;
        }
        Ok(detached)
    }

    /// Unmap an entire checked section view. The fixed system-data page
    /// cannot enter checked_range and is never released by this operation.
    pub fn unmap_shared_range(&mut self, base: u64, bytes: u64) -> Result<(), SpaceError> {
        let end = checked_range(self.tables.layout(), base, bytes)?;
        self.validate_range(base, bytes)?;
        let count = self.pages.range(base, end).filter(|m| m.frame.is_view())
            .count();
        if count as u64 != bytes / 4096 {
            return Err(SpaceError::Initialization);
        }
        for index in self.pages.candidate_slots(base, end) {
            let mapping = &mut self.pages[index];
            if mapping
                .as_ref()
                .is_some_and(|m| (base..end).contains(&m.virtual_address))
            {
                let m = mapping.take().unwrap();
                if matches!(m.frame, Backing::SectionPending(_)) {
                    self.tables
                        .clear_section(m.virtual_address)
                        .expect("validated section placeholder");
                } else {
                    self.tables
                        .unmap(m.virtual_address)
                        .expect("validated shared leaf");
                }
                m.frame.release(self.memory);
            }
        }
        self.pages.mark_prune();
        Ok(())
    }
    pub fn unmap(&mut self, address: u64) -> Result<(), SpaceError> {
        let index = self
            .pages
            .find_index(address)
            .ok_or(SpaceError::Initialization)?;
        let mapping = self.pages[index].as_ref().unwrap();
        if mapping.frame.is_view() {
            return Err(SpaceError::Initialization);
        }
        self.validate_mapping(mapping)?;
        if matches!(
            mapping.frame,
            Backing::DemandZero(_) | Backing::DiskDemand(_) | Backing::ImageDataPending(_) | Backing::DiskImageDataPending(_)
        ) {
            self.tables
                .clear_demand(address)
                .map_err(SpaceError::Paging)?;
        } else if matches!(mapping.frame, Backing::ImagePending) {
            self.tables.clear_section(address).map_err(SpaceError::Paging)?;
        } else if matches!(mapping.frame, Backing::PagedOut(_)) {
            self.tables
                .clear_paged_out(address)
                .map_err(SpaceError::Paging)?;
        } else {
            self.tables.unmap(address).map_err(SpaceError::Paging)?;
        }
        self.pages[index].take().unwrap().frame.release(self.memory);
        self.pages.mark_prune();
        Ok(())
    }
    /// Commit only missing pages, retaining existing contents and rolling back
    /// all pages newly created by a failed operation.
    pub fn zeroed(
        &mut self,
        address: u64,
        bytes: u64,
        protection: Protection,
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        let end = checked_range(self.tables.layout(), address, bytes)?;
        if protection == Protection::WriteCopy {
            return Err(SpaceError::Initialization);
        }
        if bytes / 4096 > self.pages.limit() as u64 {
            return Err(SpaceError::Capacity);
        }
        self.validate_range(address, bytes)?;
        if self
            .pages
            .iter()
            .flatten()
            .any(|m| (address..end).contains(&m.virtual_address)
                && (m.frame.is_view() || m.frame.immutable_image() || m.protection == Protection::WriteCopy))
        {
            return Err(SpaceError::Initialization);
        }
        for page in (address..end).step_by(4096) {
            if self.pages.find(page).is_some() {
                continue;
            }
            if let Err(error) = self.map(page, protection, &[], writer) {
                for i in 0..self.pages.len() {
                    if let Some(page) = self.pages[i]
                        .as_ref()
                        .filter(|m| m.staged)
                        .map(|m| m.virtual_address)
                    {
                        self.unmap(page).expect("fresh mapping rollback");
                    }
                }
                return Err(error);
            }
            let index = self.pages.find_index(page).expect("staged eager mapping");
            self.pages[index].as_mut().unwrap().staged = true;
        }
        for mapping in self.pages.iter_mut().flatten() {
            mapping.staged = false;
        }
        // Every missing page has been committed successfully. Only now
        // change already-committed leaves, so allocation failure cannot
        // change existing protections or contents.
        self.protect_range(address, bytes, protection)
            .expect("validated complete private commit");
        Ok(())
    }

    /// Reserve both a commit charge and its leaf/table slot before exposing
    /// a new committed page. No PFN is selected until a permitted access.
    pub fn commit_zeroed(
        &mut self,
        address: u64,
        bytes: u64,
        protection: Protection,
    ) -> Result<(), SpaceError> {
        self.commit_private(address, bytes, protection, 5)
    }

    pub fn commit_private(
        &mut self,
        address: u64,
        bytes: u64,
        protection: Protection,
        priority: u8,
    ) -> Result<(), SpaceError> {
        let end = checked_range(self.tables.layout(), address, bytes)?;
        if protection == Protection::WriteCopy {
            return Err(SpaceError::Initialization);
        }
        if bytes / 4096 > self.pages.limit() as u64 {
            return Err(SpaceError::Capacity);
        }
        self.validate_range(address, bytes)?;
        let mut missing = 0usize;
        for page in (address..end).step_by(4096) {
            if let Some(mapping) = self.pages.find(page) {
                if mapping.frame.is_view() || mapping.frame.immutable_image() || mapping.protection == Protection::WriteCopy {
                    return Err(SpaceError::Initialization);
                }
            } else {
                if !self.tables.vacant(page).map_err(SpaceError::Paging)? {
                    return Err(SpaceError::ForeignMemory);
                }
                missing += 1;
            }
        }
        prepare_tables(self.tables, self.memory, address, end)?;
        self.pages
            .prepare_range(address, end, missing, self.memory)?;
        if missing > self.memory.private_commit_available() {
            return Err(SpaceError::Physical(super::Error::Exhausted));
        }
        // All fallible admission checks are complete, including page tables.
        for page in (address..end).step_by(4096) {
            if self.pages.find(page).is_some() {
                continue;
            }
            let slot = self.pages.vacant_slot(page).expect("admitted mapping slot");
            let backing = reserve_zero_charge(self.memory, false).expect("admitted private charge");
            self.tables
                .reserve_demand(page)
                .expect("admitted demand leaf");
            self.pages[slot] = Some(Mapping {
                virtual_address: page,
                frame: backing,
                protection,
                priority,
                locked: false,
                staged: false,
            });
        }
        self.protect_range(address, bytes, protection)
            .expect("validated complete commitment");
        Ok(())
    }

    /// Materialize one permitted demand-zero page. The private charge survives
    /// initializer failure; no uninitialized PFN is ever published.
    pub fn materialize(
        &mut self,
        address: u64,
        access: Access,
        writer: &mut impl PageInitializer,
    ) -> Result<bool, SpaceError> {
        let page = address & !4095;
        let index = self
            .pages
            .find_index(page)
            .ok_or(SpaceError::NotCommitted)?;
        let mapping = self.pages[index].as_ref().unwrap();
        if !allows(mapping.protection, access) {
            return Err(SpaceError::Initialization);
        }
        self.validate_mapping(mapping)?;
        if matches!(
            mapping.frame,
            Backing::SectionPending(_) | Backing::ImagePending | Backing::PagedOut(_) | Backing::DiskDemand(_) | Backing::ImageDataPending(_) | Backing::DiskImageDataPending(_)
        ) {
            return Err(SpaceError::Initialization);
        }
        if access == Access::Write {
            match mapping.frame {
                Backing::CopyShared { .. } | Backing::ImageCopyShared { .. } =>
                    return self.materialize_copy(index, writer),
                Backing::DiskImageCopyShared { .. } =>
                    return self.materialize_disk_image_copy(index, writer),
                Backing::ImageCopyExclusive(_) | Backing::DiskImageCopyExclusive { .. } => {
                    // This frame already belongs exclusively to the process.
                    self.tables.protect(page, Protection::ReadWrite).map_err(SpaceError::Paging)?;
                    let mapping = self.pages[index].as_mut().unwrap();
                    let old = core::mem::replace(&mut mapping.frame, Backing::ImagePending);
                    mapping.frame = match old {
                        Backing::ImageCopyExclusive(frame) => Backing::Pageable(frame),
                        Backing::DiskImageCopyExclusive { slot, frame } => Backing::DiskResident { slot, frame },
                        _ => unreachable!("checked exclusive COW image"),
                    };
                    mapping.protection = Protection::ReadWrite;
                    return Ok(true);
                }
                _ => {}
            }
        }
        if !matches!(mapping.frame, Backing::DemandZero(_)) {
            return Ok(false);
        }
        self.materialize_ram_demand(index, &[], access, writer)
    }
    /// The caller already checked access and the demand marker. Keep the
    /// exact initialization kind and commitment on any failed transition.
    fn materialize_ram_demand(
        &mut self, index: usize, prefix: &[u8], access: Access, writer: &mut impl PageInitializer,
    ) -> Result<bool, SpaceError> {
        let Mapping {
            virtual_address,
            protection,
            frame,
            ..
        } = self.pages[index].take().unwrap();
        let (charge, image_data) = match frame {
            Backing::DemandZero(charge) => (charge, false),
            Backing::ImageDataPending(charge) => (charge, true),
            _ => unreachable!("checked ordinary demand"),
        };
        let restore = |charge| if image_data { Backing::ImageDataPending(charge) } else { Backing::DemandZero(charge) };
        let page = virtual_address;
        let clean = image_data && protection == Protection::WriteCopy && access == Access::Read;
        let resident_protection = if protection == Protection::WriteCopy && !clean { Protection::ReadWrite } else { protection };
        let frame = match self.memory.materialize_commit(charge) {
            Ok(frame) => frame,
            Err((error, charge)) => {
                self.pages[index] = Some(Mapping {
                    virtual_address,
                    protection,
                    frame: restore(charge),
                    priority: 5,
                    locked: false,
                    staged: false,
                });
                return Err(SpaceError::Physical(error));
            }
        };
        if let Err(error) = writer.initialize(frame.address(), prefix).and_then(|()| {
            // Order the initialized contents before the present leaf. A
            // processor running this root may use the leaf at once.
            core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
            self.tables
                .materialize(page, frame.address(), resident_protection)
                .map_err(SpaceError::Paging)
        }) {
            self.memory.release(frame).expect("unpublished frame");
            let charge = self
                .memory
                .reserve_commit()
                .expect("restore consumed charge");
            self.pages[index] = Some(Mapping {
                virtual_address,
                protection,
                frame: restore(charge),
                priority: 5,
                locked: false,
                staged: false,
            });
            return Err(error);
        }
        self.pages[index] = Some(Mapping {
            virtual_address,
            frame: if clean { Backing::ImageCopyExclusive(frame) } else { Backing::Pageable(frame) },
            protection: resident_protection,
            priority: 5,
            locked: false,
            staged: false,
        });
        Ok(true)
    }

    /// Only a demand-zero leaf; see `AddressSpace::materialize_demand_live`.
    /// Any other backing returns `Ok(false)` unchanged.
    fn materialize_demand_zero(
        &mut self,
        address: u64,
        access: Access,
        writer: &mut impl PageInitializer,
    ) -> Result<bool, SpaceError> {
        let index = self
            .pages
            .find_index(address & !4095)
            .ok_or(SpaceError::NotCommitted)?;
        let mapping = self.pages[index].as_ref().unwrap();
        if !matches!(mapping.frame, Backing::DemandZero(_)) {
            return Ok(false);
        }
        if !allows(mapping.protection, access) {
            return Err(SpaceError::Initialization);
        }
        self.validate_mapping(mapping)?;
        self.materialize_ram_demand(index, &[], access, writer)
    }

    /// Convert an already charged read-only shared alias into a private
    /// writable frame. Failed I/O/initialization restores the exact shared
    /// reference and commit charge; no writable alias is published early.
    fn materialize_copy(
        &mut self,
        index: usize,
        writer: &mut impl PageInitializer,
    ) -> Result<bool, SpaceError> {
        let Mapping {
            virtual_address,
            protection,
            frame,
            ..
        } = self.pages[index].take().unwrap();
        assert_eq!(protection, Protection::WriteCopy);
        let (shared, charge, image) = match frame {
            Backing::CopyShared { shared, charge } => (shared, charge, false),
            Backing::ImageCopyShared { shared, charge } => (shared, charge, true),
            _ => unreachable!("checked COW alias"),
        };
        let restore = |shared, charge| if image { Backing::ImageCopyShared { shared, charge } }
            else { Backing::CopyShared { shared, charge } };
        let frame = match self.memory.materialize_commit(charge) {
            Ok(frame) => frame,
            Err((error, charge)) => {
                self.pages[index] = Some(Mapping {
                    virtual_address,
                    protection,
                    frame: restore(shared, charge),
                    priority: 5,
                    locked: false,
                    staged: false,
                });
                return Err(SpaceError::Physical(error));
            }
        };
        let result = writer.copy_shared(frame.address(), &shared).and_then(|()| {
            self.tables
                .privatize(virtual_address, shared.address(), frame.address())
                .map_err(SpaceError::Paging)
        });
        if let Err(error) = result {
            self.memory.release(frame).expect("unpublished COW page");
            let charge = self
                .memory
                .reserve_commit()
                .expect("restore consumed COW charge");
            self.pages[index] = Some(Mapping {
                virtual_address,
                protection,
                frame: restore(shared, charge),
                priority: 5,
                locked: false,
                staged: false,
            });
            return Err(error);
        }
        self.memory
            .release_shared(shared)
            .expect("retired COW alias");
        self.pages[index] = Some(Mapping {
            virtual_address,
            protection: Protection::ReadWrite,
            frame: if image { Backing::Pageable(frame) } else { Backing::CopyPrivate(frame) },
            priority: 5,
            locked: false,
            staged: false,
        });
        Ok(true)
    }

    /// The caller has made room for a disk-backed private frame, excluding
    /// the entire checked output range if this is a kernel copy.
    fn materialize_disk_image_copy(
        &mut self, index: usize, writer: &mut impl PageInitializer,
    ) -> Result<bool, SpaceError> {
        let mapping = self.pages[index].as_ref().unwrap();
        let Backing::DiskImageCopyShared { shared, .. } = &mapping.frame else { unreachable!() };
        let address = mapping.virtual_address;
        let frame = self.memory.allocate_disk_frame().map_err(SpaceError::Physical)?;
        let physical = frame.frame().address();
        if let Err(error) = writer.copy_shared(physical, shared).and_then(|()|
            self.tables.privatize(address, shared.address(), physical).map_err(SpaceError::Paging)) {
            self.memory.release_disk_frame(frame);
            return Err(error);
        }
        let mapping = self.pages[index].as_mut().unwrap();
        let old = core::mem::replace(&mut mapping.frame, Backing::ImagePending);
        let Backing::DiskImageCopyShared { shared, slot } = old else { unreachable!() };
        self.memory.release_shared(shared).expect("retired image COW alias");
        mapping.frame = Backing::DiskResident { slot, frame };
        mapping.protection = Protection::ReadWrite;
        Ok(true)
    }

    /// Give an immutable image page its own frame before a protection
    /// change. Keep its original access until the entire range can be
    /// protected.
    pub fn detach_image(
        &mut self,
        page: u64,
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        let index = self.pages.find_index(page).ok_or(SpaceError::NotCommitted)?;
        let mapping = self.pages[index].as_ref().unwrap();
        let protection = mapping.protection;
        if protection.writable() || protection == Protection::WriteCopy {
            return Err(SpaceError::Initialization);
        }
        self.validate_mapping(mapping)?;
        let replacement = match &mapping.frame {
            Backing::ImageShared(shared, _) => {
                let frame = self.memory.allocate().map_err(SpaceError::Physical)?;
                let result = writer.copy_shared(frame.address(), shared).and_then(|()| {
                    self.tables
                        .replace_image(page, shared.address(), frame.address(), protection)
                        .map_err(SpaceError::Paging)
                });
                if let Err(error) = result {
                    self.memory.release(frame).expect("unpublished image page");
                    return Err(error);
                }
                Backing::Pageable(frame)
            }
            Backing::ImagePrivate(..) => Backing::ImagePending,
            Backing::ImagePending => return Err(SpaceError::NotCommitted),
            _ => return Ok(()),
        };
        let mapping = self.pages[index].as_mut().unwrap();
        match core::mem::replace(&mut mapping.frame, replacement) {
            Backing::ImageShared(shared, _) => {
                self.memory
                    .release_shared(shared)
                    .expect("detached image page");
            }
            Backing::ImagePrivate(frame, _) => mapping.frame = Backing::Pageable(frame),
            _ => unreachable!("checked immutable image"),
        }
        Ok(())
    }

    /// The whole range must belong to retained committed pages. Validate
    /// all leaves before changing any one of them.
    pub fn protect_range(
        &mut self,
        address: u64,
        bytes: u64,
        protection: Protection,
    ) -> Result<Protection, SpaceError> {
        let end = checked_range(self.tables.layout(), address, bytes)?;
        if protection == Protection::WriteCopy {
            return Err(SpaceError::Initialization);
        }
        self.validate_range(address, bytes)?;
        let mut first = None;
        let mut count = 0u64;
        for mapping in self.pages.range(address, end) {
            if mapping.frame.is_view() || mapping.frame.immutable_image() || mapping.protection == Protection::WriteCopy {
                return Err(SpaceError::Initialization);
            }
            if mapping.virtual_address == address {
                first = Some(mapping.protection);
            }
            count += 1;
        }
        if count != bytes / 4096 {
            return Err(SpaceError::NotCommitted);
        }
        for index in self.pages.candidate_slots(address, end) {
            let Some(mapping) = self.pages[index]
                .as_mut()
                .filter(|m| (address..end).contains(&m.virtual_address))
            else {
                continue;
            };
            if !matches!(
                mapping.frame,
                Backing::DemandZero(_) | Backing::PagedOut(_) | Backing::DiskDemand(_) | Backing::ImageDataPending(_) | Backing::DiskImageDataPending(_)
            ) {
                let old = self
                    .tables
                    .protect(mapping.virtual_address, protection)
                    .expect("validated stopped leaf");
                assert_eq!(old, mapping.protection);
            }
            mapping.protection = protection;
        }
        Ok(first.expect("nonempty validated range"))
    }
    /// Decommit a range after verifying every leaf against its retained owner.
    /// Uncommitted pages are allowed; unrelated mappings are never touched.
    pub fn validate_range(&self, address: u64, bytes: u64) -> Result<(), SpaceError> {
        let end = checked_range(self.tables.layout(), address, bytes)?;
        for m in self.pages.range(address, end) {
            self.validate_mapping(m)?;
        }
        Ok(())
    }
    fn validate_mapping(&self, mapping: &Mapping) -> Result<(), SpaceError> {
        if let Some(physical) = mapping.frame.address() {
            let translated = self
                .tables
                .translate(mapping.virtual_address)
                .map_err(SpaceError::Paging)?;
            if translated.physical != physical || translated.protection != mapping.protection {
                return Err(SpaceError::ForeignMemory);
            }
        } else {
            let valid = match mapping.frame {
                Backing::SectionPending(_) | Backing::ImagePending => {
                    self.tables.is_section_pending(mapping.virtual_address)
                }
                Backing::DemandZero(_) | Backing::DiskDemand(_) | Backing::ImageDataPending(_) | Backing::DiskImageDataPending(_) => {
                    self.tables.is_demand(mapping.virtual_address)
                }
                Backing::PagedOut(_) => self.tables.is_paged_out(mapping.virtual_address),
                _ => false,
            };
            if !valid {
                return Err(SpaceError::ForeignMemory);
            }
        }
        Ok(())
    }
    pub fn unmap_range(&mut self, address: u64, bytes: u64) -> Result<(), SpaceError> {
        self.validate_range(address, bytes)?;
        let end = address + bytes;
        for index in self.pages.candidate_slots(address, end) {
            if let Some(page) = self.pages[index]
                .as_ref()
                .filter(|m| (address..end).contains(&m.virtual_address))
                .map(|m| m.virtual_address)
            {
                self.unmap(page)?;
            }
        }
        Ok(())
    }
}
fn allows(protection: Protection, access: Access) -> bool {
    match access {
        Access::Read => protection.readable(),
        Access::Write => protection.writable() || protection == Protection::WriteCopy,
        Access::Execute => protection.executable(),
    }
}
fn checked_range(layout: UserLayout, address: u64, bytes: u64) -> Result<u64, SpaceError> {
    let end = address
        .checked_add(bytes)
        .ok_or(SpaceError::Initialization)?;
    if bytes & 4095 != 0 || address & 4095 != 0 || !layout.contains(address, bytes)
    {
        return Err(SpaceError::Initialization);
    }
    Ok(end)
}
fn reserve_table_frames(
    tables: &mut Builder<'_, Frame>,
    memory: &mut PhysicalMemory<'_>,
    needed: usize,
) -> Result<(), SpaceError> {
    if needed > tables.table_capacity_remaining() {
        return Err(SpaceError::Paging(deados_paging::Error::Storage));
    }
    let available = tables.available_tables();
    if needed <= available {
        return Ok(());
    }
    if !tables.is_dynamic() {
        return Err(SpaceError::Paging(deados_paging::Error::Storage));
    }
    for _ in available..needed {
        let frame = memory.allocate().map_err(SpaceError::Physical)?;
        if let Err((error, page)) = tables.provide(TablePage::new(frame.address(), frame)) {
            memory
                .release(page.into_owner())
                .expect("unpublished table frame");
            return Err(SpaceError::Paging(error));
        }
    }
    Ok(())
}
fn prepare_tables(
    tables: &mut Builder<'_, Frame>,
    memory: &mut PhysicalMemory<'_>,
    start: u64,
    end: u64,
) -> Result<(), SpaceError> {
    let needed = tables
        .required_tables(start, end)
        .map_err(SpaceError::Paging)?;
    reserve_table_frames(tables, memory, needed)
}
fn release_table(frame: Frame, memory: &mut PhysicalMemory<'_>) {
    memory.release(frame).expect("retired hardware table frame");
}
/// Guarantee zero-filled private bytes without selecting a resident PFN.
/// The loader may prefer disk slots to leave ordinary RAM available for
/// image data, table frames and process startup. A full disk falls back to
/// ordinary RAM; neither kind of commitment can be overbooked.
fn reserve_zero_charge(memory: &mut PhysicalMemory<'_>, prefer_disk: bool) -> Result<Backing, SpaceError> {
    if memory.commit_available() == 0 || (prefer_disk && memory.paging_available() != 0) {
        memory.reserve_disk_commit().map(Backing::DiskDemand).map_err(SpaceError::Physical)
    } else {
        memory.reserve_commit().map(Backing::DemandZero).map_err(SpaceError::Physical)
    }
}
fn map_private_image_pending<const N: usize>(
    tables: &mut Builder<'_, Frame>, pages: &mut MappingStore<N>, memory: &mut PhysicalMemory<'_>,
    address: u64, protection: Protection, prefer_disk: bool, initialized: bool,
) -> Result<(), SpaceError> {
    if !matches!(protection, Protection::ReadWrite | Protection::WriteCopy) { return Err(SpaceError::Initialization); }
    if tables.is_dynamic() { prepare_tables(tables, memory, address, address + 4096)?; }
    let index = pages.prepare_slot(address, memory)?;
    let charge = reserve_zero_charge(memory, prefer_disk)?;
    let backing = if initialized {
        match charge {
            Backing::DemandZero(charge) => Backing::ImageDataPending(charge),
            Backing::DiskDemand(slot) => Backing::DiskImageDataPending(slot),
            _ => unreachable!("private commitment"),
        }
    } else { charge };
    if let Err(error) = tables.reserve_demand(address) {
        backing.release(memory);
        return Err(SpaceError::Paging(error));
    }
    pages[index] = Some(Mapping { virtual_address: address, frame: backing, protection: if initialized { Protection::WriteCopy } else { protection }, priority: 5, locked: false, staged: false });
    Ok(())
}
fn map_page<const N: usize>(
    tables: &mut Builder<'_, Frame>,
    pages: &mut MappingStore<N>,
    memory: &mut PhysicalMemory<'_>,
    virtual_address: u64,
    protection: Protection,
    prefix: &[u8],
    writer: &mut impl PageInitializer,
) -> Result<(), SpaceError> {
    if prefix.len() > 4096 || protection == Protection::WriteCopy {
        return Err(SpaceError::Initialization);
    }
    if tables.is_dynamic() {
        let end = virtual_address
            .checked_add(4096)
            .ok_or(SpaceError::Initialization)?;
        prepare_tables(tables, memory, virtual_address, end)?;
    }
    let index = pages.prepare_slot(virtual_address, memory)?;
    let frame = memory.allocate().map_err(SpaceError::Physical)?;
    let result = writer.initialize(frame.address(), prefix).and_then(|_| {
        tables
            .map(virtual_address, frame.address(), protection)
            .map_err(SpaceError::Paging)
    });
    if let Err(error) = result {
        memory
            .release(frame)
            .expect("fresh page from this exclusive memory owner");
        return Err(error);
    }
    pages[index] = Some(Mapping {
        virtual_address,
        frame: Backing::Private(frame),
        protection,
        priority: 5,
        locked: false,
        staged: false,
    });
    Ok(())
}
fn map_image_page<const N: usize>(
    tables: &mut Builder<'_, Frame>,
    pages: &mut MappingStore<N>,
    memory: &mut PhysicalMemory<'_>,
    address: u64,
    protection: Protection,
    bytes: &[u8],
    writer: &mut impl PageInitializer,
    shared: &mut impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
        -> Result<Option<SharedFrame>, SpaceError>,
    demand: bool,
) -> Result<(), SpaceError> {
    if matches!(protection, Protection::Read | Protection::ExecuteRead) {
        if demand {
            if tables.is_dynamic() {
                prepare_tables(tables, memory, address, address + 4096)?;
            }
            let index = pages.prepare_slot(address, memory)?;
            tables.reserve_section(address).map_err(SpaceError::Paging)?;
            pages[index] = Some(Mapping {
                virtual_address: address,
                frame: Backing::ImagePending,
                protection,
                priority: 5,
                locked: false,
                staged: false,
            });
            return Ok(());
        }
        if let Some(frame) = shared(memory, address, protection, bytes)? {
            // The provider transfers a counted capability from this memory
            // owner. Only immutable protections reach this path.
            assert!(memory.owns_shared(&frame), "owned immutable image loan");
            let result = (|| {
                if tables.is_dynamic() {
                    let end = address.checked_add(4096).ok_or(SpaceError::Initialization)?;
                    prepare_tables(tables, memory, address, end)?;
                }
                let index = pages.prepare_slot(address, memory)?;
                tables.map(address, frame.address(), protection).map_err(SpaceError::Paging)?;
                Ok(index)
            })();
            match result {
                Ok(index) => {
                    pages[index] = Some(Mapping {
                        virtual_address: address,
                        frame: Backing::ImageShared(frame, false),
                        protection,
                        priority: 5,
                        locked: false,
                        staged: false,
                    });
                    return Ok(());
                }
                Err(error) => {
                    memory.release_shared(frame).expect("unpublished immutable image loan");
                    return Err(error);
                }
            }
        }
    }
    map_page(tables, pages, memory, address, protection, bytes, writer)?;
    if matches!(protection, Protection::Read | Protection::ExecuteRead) {
        let index = pages.find_index(address).expect("new immutable mapping");
        let mapping = pages[index].take().unwrap();
        let Backing::Private(frame) = mapping.frame else { unreachable!() };
        pages[index] = Some(Mapping { frame: Backing::ImagePrivate(frame, false), ..mapping });
    }
    Ok(())
}
impl<'t, 'p, 'b, const N: usize> SpaceBuilder<'t, 'p, 'b, N> {
    pub fn system_data(&mut self, frame: &SharedFrame) -> Result<(), SpaceError> {
        let tables = self.tables.as_mut().expect("unsealed tables");
        reserve_table_frames(tables, self.memory, 2)?;
        let index = self
            .pages
            .prepare_slot(deados_paging::SYSTEM_DATA, self.memory)?;
        let reference = self
            .memory
            .retain_shared(frame)
            .map_err(SpaceError::Physical)?;
        if let Err(error) = self
            .tables
            .as_mut()
            .expect("unsealed tables")
            .map_system_data(frame.address())
        {
            self.memory
                .release_shared(reference)
                .expect("unpublished shared reference");
            return Err(SpaceError::Paging(error));
        }
        self.pages[index] = Some(Mapping {
            virtual_address: deados_paging::SYSTEM_DATA,
            frame: Backing::Shared(reference),
            protection: Protection::Read,
            priority: 5,
            locked: false,
            staged: false,
        });
        Ok(())
    }
    pub fn new(
        words: &'t mut [[u64; 512]],
        physical: u64,
        kernel: KernelLinks,
        memory: &'p mut PhysicalMemory<'b>,
    ) -> Result<Self, SpaceError> {
        let tables = Builder::new_fixed(words, physical, kernel).map_err(SpaceError::Paging)?;
        let pages = MappingStore::fixed(memory.identity());
        Ok(Self {
            tables: Some(tables),
            memory,
            pages,
        })
    }
    pub fn map(
        &mut self,
        virtual_address: u64,
        protection: Protection,
        prefix: &[u8],
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        map_page(
            self.tables.as_mut().expect("unsealed tables"),
            &mut self.pages,
            self.memory,
            virtual_address,
            protection,
            prefix,
            writer,
        )
    }
    /// Detached page-planned image construction. Patch storage is returned
    /// immediately; the builder independently owns every staged user leaf.
    pub fn demand_paged_image_with(
        &mut self,
        image: &PagedImage<'_, '_>,
        patches: &mut impl ImagePatchStorage,
        writer: &mut impl PageInitializer,
        shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        self.demand_paged_image_from_with(image, patches, writer, false,
            |rva, page| Ok(image.plan().copy_page(rva, page)?), shared)
    }
    pub fn demand_paged_image_from_with(
        &mut self,
        image: &PagedImage<'_, '_>,
        patches: &mut impl ImagePatchStorage,
        writer: &mut impl PageInitializer,
        prefer_disk: bool,
        mut read: impl FnMut(u32, &mut [u8; 4096]) -> Result<(), SpaceError>,
        mut shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        image_pages::map_paged_image(
            self.tables.as_mut().expect("unsealed tables"), &mut self.pages,
            self.memory, image, patches, writer, prefer_disk, &mut read, &mut shared,
        )
    }
    /// A failed multi-page image leaves its staged pages with this builder.
    /// Dropping the detached builder rolls all of them back through their owner.
    pub fn image(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        self.image_with(image, writer, |_, _, _, _| Ok(None))
    }
    pub fn image_with(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
        shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        self.image_impl(image, writer, false, shared)
    }
    /// Defer immutable pages whose initialized bytes match the retained
    /// file prefix and zero padding. Changed pages are still mapped eagerly.
    pub fn demand_image_with(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
        shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        self.image_impl(image, writer, true, shared)
    }
    fn image_impl(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
        demand: bool,
        mut shared: impl FnMut(&mut PhysicalMemory<'_>, u64, Protection, &[u8])
            -> Result<Option<SharedFrame>, SpaceError>,
    ) -> Result<(), SpaceError> {
        if image.address_layout() != self.tables.as_ref().expect("unsealed tables").layout() {
            return Err(SpaceError::Initialization);
        }
        for segment in image.segments() {
            for offset in (0..segment.bytes).step_by(4096) {
                let address = segment.base + offset;
                let source = (address - image.base()) as usize;
                let bytes = image
                    .bytes()
                    .get(source..source + 4096)
                    .ok_or(SpaceError::Initialization)?;
                map_image_page(
                    self.tables.as_mut().expect("unsealed tables"), &mut self.pages,
                    self.memory, address, segment.protection, bytes, writer, &mut shared,
                    demand && image.unchanged_page(address, bytes),
                )?;
            }
        }
        Ok(())
    }
    pub fn seal(mut self) -> AddressSpace<N> {
        let mut tables = self.tables.take().expect("unsealed tables");
        tables.release_unused(|frame| release_table(frame, self.memory));
        let root = tables.seal();
        self.pages.prune_empty(self.memory);
        let pages =
            core::mem::replace(&mut self.pages, MappingStore::fixed(self.memory.identity()));
        AddressSpace {
            root,
            pages,
            private_cursor: 0,
            image_cursor: 0,
        }
    }
}
impl<'t, 'p, 'b> SpaceBuilder<'t, 'p, 'b, 0> {
    /// Create an address space whose mapping records are allocated on demand
    /// from the same physical owner. The architecture supplies the stable
    /// metadata PFN association instead of a fixed array of Mapping values.
    pub fn new_growing(
        words: &'t mut [[u64; 512]],
        physical: u64,
        kernel: KernelLinks,
        memory: &'p mut PhysicalMemory<'b>,
        source: MetadataSource,
    ) -> Result<Self, SpaceError> {
        let pages = MappingStore::growing(memory.identity(), words.len(), source)?;
        let tables = Builder::new_fixed(words, physical, kernel).map_err(SpaceError::Paging)?;
        Ok(Self {
            tables: Some(tables),
            memory,
            pages,
        })
    }
}
impl<'p, 'b> SpaceBuilder<'static, 'p, 'b, 0> {
    /// Allocate CR3 and its initial PDPT from the ordinary physical owner.
    /// All subsequent table PFNs are donated only when a path needs them.
    pub fn new_dynamic(
        kernel: KernelLinks,
        memory: &'p mut PhysicalMemory<'b>,
        metadata: MetadataSource,
        io: TableIo<Frame>,
    ) -> Result<Self, SpaceError> {
        Self::new_dynamic_for(UserLayout::Native64, kernel, memory, metadata, io)
    }
    pub fn new_dynamic_for(
        layout: UserLayout,
        kernel: KernelLinks,
        memory: &'p mut PhysicalMemory<'b>,
        metadata: MetadataSource,
        io: TableIo<Frame>,
    ) -> Result<Self, SpaceError> {
        let pages = MappingStore::growing(
            memory.identity(),
            deados_paging::DYNAMIC_TABLE_LIMIT,
            metadata,
        )?;
        let first = memory.allocate().map_err(SpaceError::Physical)?;
        let second = match memory.allocate() {
            Ok(frame) => frame,
            Err(error) => {
                release_table(first, memory);
                return Err(SpaceError::Physical(error));
            }
        };
        let roots = [
            TablePage::new(first.address(), first),
            TablePage::new(second.address(), second),
        ];
        let tables = match Builder::new_dynamic_for(layout, kernel, io, roots) {
            Ok(tables) => tables,
            Err((error, roots)) => {
                for page in roots {
                    release_table(page.into_owner(), memory);
                }
                return Err(SpaceError::Paging(error));
            }
        };
        Ok(Self {
            tables: Some(tables),
            memory,
            pages,
        })
    }
}
impl<const N: usize> Drop for SpaceBuilder<'_, '_, '_, N> {
    fn drop(&mut self) {
        self.pages.release_all(self.memory);
        if let Some(tables) = self.tables.as_mut() {
            tables.discard_tables(|frame| release_table(frame, self.memory));
        }
    }
}
impl<const N: usize> AddressSpace<N> {
    pub fn root(&self) -> u64 {
        self.root.physical()
    }
    pub fn layout(&self) -> UserLayout {
        self.root.layout()
    }
    pub fn page_count(&self) -> usize {
        self.pages
            .iter()
            .flatten()
            .filter(|m| m.frame.address().is_some())
            .count()
    }
    pub fn committed_page_count(&self) -> usize {
        self.pages.iter().flatten().count()
    }
    /// Upper admission bound from retained table geometry; sparse ranges
    /// and available RAM can exhaust the actual backing earlier.
    pub fn mapping_limit(&self) -> usize {
        self.pages.limit()
    }
    pub fn metadata_pages(&self) -> usize {
        self.pages.metadata_pages()
    }
    pub fn table_pages(&self) -> usize {
        self.root.table_pages()
    }
    /// Private commitment, including an entire COW view before it copies.
    pub fn private_page_count(&self) -> usize {
        self.pages
            .iter()
            .flatten()
            .filter(|m| m.frame.private_commit())
            .count()
    }
    /// Resident and private pages after an edit, reusing unchanged group counts.
    pub fn accounting_pages(&mut self) -> (usize, usize) {
        let counts = self.pages.accounting();
        debug_assert_eq!(counts, (self.page_count(), self.private_page_count()));
        counts
    }
    /// Stop hardware translation before reborrowing the permanent table pool.
    /// The architecture supplies its exact retained physical association.
    pub fn edit<R>(
        &mut self,
        words: &mut [[u64; 512]],
        physical: u64,
        memory: &mut PhysicalMemory<'_>,
        cpu: &mut impl RootRetirement,
        action: impl FnOnce(&mut SpaceEditor<'_, '_, '_, '_, N>) -> Result<R, SpaceError>,
    ) -> Result<R, SpaceError> {
        if self.pages.owner() != memory.identity() {
            return Err(SpaceError::ForeignMemory);
        }
        debug_assert!(
            self.pages
                .iter()
                .flatten()
                .all(|m| m.frame.owned_by(memory))
        );
        cpu.retire(self.root())?;
        let pages = &mut self.pages;
        let private_cursor = &mut self.private_cursor;
        let image_cursor = &mut self.image_cursor;
        self.root
            .edit(words, physical, |tables| {
                let result = action(&mut SpaceEditor {
                    tables,
                    pages,
                    memory,
                    private_cursor,
                    image_cursor,
                });
                pages.prune_empty(memory);
                result
            })
            .map_err(SpaceError::Paging)?
    }
    /// Desktop roots own noncontiguous hardware table PFNs. Edit grants
    /// no content loan until CPU retirement, then returns unused/reclaimed
    /// hardware tables and logical metadata together at the service boundary.
    pub fn edit_dynamic<R>(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        cpu: &mut impl RootRetirement,
        action: impl FnOnce(&mut SpaceEditor<'_, '_, '_, '_, N>) -> Result<R, SpaceError>,
    ) -> Result<R, SpaceError> {
        if self.pages.owner() != memory.identity() {
            return Err(SpaceError::ForeignMemory);
        }
        debug_assert!(
            self.pages
                .iter()
                .flatten()
                .all(|m| m.frame.owned_by(memory))
        );
        cpu.retire(self.root())?;
        let pages = &mut self.pages;
        let private_cursor = &mut self.private_cursor;
        let image_cursor = &mut self.image_cursor;
        self.root
            .edit_dynamic(|tables| {
                let result = action(&mut SpaceEditor {
                    tables,
                    pages,
                    memory,
                    private_cursor,
                    image_cursor,
                });
                pages.prune_empty(memory);
                tables.release_unused(|frame| release_table(frame, memory));
                result
            })
            .map_err(SpaceError::Paging)?
    }
    /// Publish one demand-zero page while other processors may run with
    /// this root. Only its leaf changes, from the nonpresent marker to
    /// present: no processor caches a nonpresent translation, and no table
    /// is linked, unlinked or released. Any other backing returns `Ok(false)`
    /// unchanged; the caller then uses a stopped edit.
    pub fn materialize_demand_live(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        address: u64,
        access: Access,
        writer: &mut impl PageInitializer,
    ) -> Result<bool, SpaceError> {
        if self.pages.owner() != memory.identity() {
            return Err(SpaceError::ForeignMemory);
        }
        let pages = &mut self.pages;
        let private_cursor = &mut self.private_cursor;
        let image_cursor = &mut self.image_cursor;
        self.root
            .edit_dynamic(|tables| {
                let result = SpaceEditor {
                    tables,
                    pages,
                    memory,
                    private_cursor,
                    image_cursor,
                }
                .materialize_demand_zero(address, access, writer);
                pages.prune_empty(memory);
                result
            })
            .map_err(SpaceError::Paging)?
    }
    /// Set the accessed bit of a resident page while other processors may run
    /// with this root. `Ok(false)` means that it was set, or that the page is
    /// not resident, so something else caused the fault.
    pub fn restore_accessed_live(&mut self, address: u64) -> Result<bool, SpaceError> {
        self.root
            .edit_dynamic(|tables| match tables.restore_accessed(address & !4095) {
                Err(deados_paging::Error::Absent) => Ok(false),
                result => result,
            })
            .and_then(|result| result)
            .map_err(SpaceError::Paging)
    }
    /// Preflight a protection change inside a loaded image. Every page must
    /// be committed and belong to the loader, not to a section view.
    /// Caller checks the image reservation.
    pub fn validate_image_range(&self, base: u64, bytes: u64) -> Result<(), SpaceError> {
        let end = base.checked_add(bytes).ok_or(SpaceError::Initialization)?;
        for page in (base..end).step_by(4096) {
            let m = self.pages.find(page).ok_or(SpaceError::NotCommitted)?;
            if m.frame.is_view() {
                return Err(SpaceError::Initialization);
            }
        }
        Ok(())
    }

    /// Query the current mapping without faulting it into the working set.
    pub fn residency(&self, address: u64) -> Option<(Protection, bool, bool)> {
        let mapping = self.pages.find(address & !4095)?;
        mapping.frame.address()?;
        let shared = matches!(mapping.frame, Backing::Shared(_) | Backing::CopyShared { .. }
            | Backing::ImageShared(..) | Backing::ImageCopyShared { .. }
            | Backing::DiskImageCopyShared { .. });
        Some((mapping.protection, mapping.locked, shared))
    }

    /// Same-state/protection run beginning at a page in a reservation.
    /// The uncommitted case skips directly to the next committed leaf.
    pub fn protection_run(&self, start: u64, end: u64) -> (Option<Protection>, u64) {
        assert!(start < end && start & 4095 == 0 && end & 4095 == 0);
        let protection_at = |page| self.pages.find(page).map(|m| m.protection);
        let protection = protection_at(start);
        let next = if protection.is_some() {
            let mut next = start + 4096;
            while next < end && protection_at(next) == protection {
                next += 4096;
            }
            next
        } else {
            self.pages
                .iter()
                .flatten()
                .map(|m| m.virtual_address)
                .filter(|&page| page > start && page < end)
                .min()
                .unwrap_or(end)
        };
        (protection, next)
    }
    pub fn translate(&self, virtual_address: u64, access: Access) -> Option<u64> {
        let page = virtual_address & !4095;
        let mapping = self.pages.find(page)?;
        if !allows(mapping.protection, access) || mapping.frame.needs_materialization(access) {
            return None;
        }
        Some(mapping.frame.address()? + (virtual_address & 4095))
    }
    pub fn is_demand(&self, address: u64) -> bool {
        self.pages
            .find(address & !4095)
            .is_some_and(|m| matches!(m.frame, Backing::DemandZero(_) | Backing::DiskDemand(_)))
    }
    pub fn paging_slot(&self, address: u64) -> Option<&PagingSlot> {
        let page = address & !4095;
        let mapping = self.pages.find(page)?;
        match &mapping.frame {
            Backing::PagedOut(slot) => Some(slot),
            _ => None,
        }
    }
    /// Select only the consecutive stored virtual pages and matching disk
    /// slots within the supplied reservation/range. Stop at a hole, resident
    /// or demand-zero page, protection change, or noncontiguous slot.
    pub fn stored_run(
        &self,
        address: u64,
        access: Access,
        bounds: core::ops::Range<u64>,
        direction: Direction,
        limit: usize,
    ) -> Option<StoredRun> {
        let mut page = address & !4095;
        if limit == 0 || !bounds.contains(&page) {
            return None;
        }
        let mapping = self.pages.find(page)?;
        let mut slot = self.paging_slot(page)?.index();
        let protection = mapping.protection;
        if !allows(protection, access) {
            return None;
        }
        let mut run = StoredRun {
            base: page,
            pages: 1,
        };
        while run.pages < limit.min(PAGE_IN_BATCH) {
            let next = match direction {
                Direction::Forward => page.checked_add(4096).zip(slot.checked_add(1)),
                Direction::Backward => page.checked_sub(4096).zip(slot.checked_sub(1)),
            };
            let Some((at, index)) = next else { break };
            if !bounds.contains(&at)
                || !self
                    .pages
                    .find(at)
                    .is_some_and(|m| m.protection == protection)
                || self.paging_slot(at).is_none_or(|s| s.index() != index)
            {
                break;
            }
            page = at;
            slot = index;
            run.base = run.base.min(page);
            run.pages += 1;
        }
        Some(run)
    }
    pub fn disk_pending(&self, address: u64) -> bool {
        self.pages
            .find(address & !4095)
            .is_some_and(|m| matches!(m.frame, Backing::PagedOut(_) | Backing::DiskDemand(_)))
    }
    pub fn disk_pages_in_range(&self, base: u64, end: u64) -> usize {
        self.pages
            .iter()
            .flatten()
            .filter(|m| {
                (base..end).contains(&m.virtual_address)
                    && matches!(
                        m.frame,
                        Backing::PagedOut(_)
                            | Backing::DiskDemand(_)
                            | Backing::DiskImageDataPending(_)
                            | Backing::DiskImageCopyShared { .. }
                            | Backing::DiskImageCopyExclusive { .. }
                            | Backing::DiskResident { .. }
                    )
            })
            .count()
    }
    /// Some(false) is an ordinary initialized image commitment; Some(true)
    /// has a reserved paging slot, but still obtains initial bytes from PE.
    pub fn image_data_pending(&self, address: u64) -> Option<bool> {
        match &self.pages.find(address & !4095)?.frame {
            Backing::ImageDataPending(_) => Some(false),
            Backing::DiskImageDataPending(_) => Some(true),
            _ => None,
        }
    }
    /// A clean writable image page, with true only when a write requires
    /// acquiring a disk-backed frame (exclusive fallbacks already have one).
    pub fn image_copy(&self, address: u64) -> Option<bool> {
        let mapping = self.pages.find(address & !4095)?;
        mapping.frame.image_copy().then(|| matches!(mapping.frame, Backing::DiskImageCopyShared { .. }))
    }
    pub fn is_image_pending(&self, address: u64) -> bool {
        self.pages.find(address & !4095)
            .is_some_and(|m| matches!(m.frame, Backing::ImagePending))
    }
    pub fn is_section_pending(&self, address: u64) -> bool {
        self.pages
            .find(address & !4095)
            .is_some_and(|m| matches!(m.frame, Backing::SectionPending(_)))
    }
    pub fn is_copy_view(&self, address: u64) -> bool {
        self.pages
            .find(address & !4095)
            .is_some_and(|m| m.frame.is_copy())
    }
    /// Validate every page's logical access and report whether any is lazy.
    /// A resident-only caller can use this without touching physical memory.
    pub fn access_needs_materialization(
        &self,
        start: u64,
        bytes: u64,
        access: Access,
    ) -> Option<bool> {
        if bytes == 0 {
            return Some(false);
        }
        let end = start.checked_add(bytes)?;
        let mut current = start;
        let mut demand = false;
        while current < end {
            let page = current & !4095;
            let mapping = self.pages.find(page)?;
            if !allows(mapping.protection, access) {
                return None;
            }
            demand |= mapping.frame.needs_materialization(access);
            current = page.saturating_add(4096).min(end);
        }
        Some(demand)
    }
    pub fn permits(&self, start: u64, bytes: u64, access: Access) -> bool {
        self.access_needs_materialization(start, bytes, access)
            .is_some()
    }
    /// Failure returns the unchanged owner. No page is freed until both its
    /// physical allocator and the architecture retirement have been validated.
    pub fn retire(
        mut self,
        memory: &mut PhysicalMemory<'_>,
        cpu: &mut impl RootRetirement,
    ) -> Result<(), (SpaceError, Self)> {
        if self.pages.owner() != memory.identity()
            || self
                .pages
                .iter()
                .flatten()
                .any(|m| !m.frame.owned_by(memory))
        {
            return Err((SpaceError::ForeignMemory, self));
        }
        if let Err(error) = cpu.retire(self.root()) {
            return Err((error, self));
        }
        self.pages.release_all(memory);
        self.root
            .release_tables(|frame| release_table(frame, memory));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    pub(super) const TEST_KERNEL: KernelLinks = KernelLinks {
        upper: [0x204000, 0x205000, 0x206000],
    };
    use deados_bootinfo::BootInfo;
    use std::{vec, vec::Vec};
    #[test]
    fn eager_mapping_demand_counts_data_and_bounds_sparse_metadata() {
        let mut demand = MappingDemand::new_process();
        assert_eq!(demand.upper_bound(), 5);
        // Cross a 256 KiB metadata and a 2 MiB hardware leaf boundary.
        demand.include(0x1401ff000, 8192).unwrap();
        assert_eq!(demand.data(), 2);
        assert_eq!(demand.upper_bound(), 13);
        // A sparse separated range needs only its mapped page, not the hole.
        demand.include(0x240000000, 4096).unwrap();
        assert_eq!(demand.data(), 3);
        assert_eq!(demand.upper_bound(), 18);
        let before = demand;
        assert_eq!(demand.include(0x140000001, 4096), Err(SpaceError::Initialization));
        assert_eq!(demand, before);
        assert_eq!(demand.include(u64::MAX & !4095, 4096), Err(SpaceError::Initialization));
        assert_eq!(demand, before);
        demand.include_reusable(0x340000000, 8192).unwrap();
        assert_eq!(demand.data(), 3);
        assert_eq!(demand.upper_bound(), 24);
        demand.include_deferred_private(0x440000000, 4 * 4096).unwrap();
        assert_eq!(demand.data(), 3);
        assert_eq!(demand.deferred_pages(), 4);
        assert_eq!(demand.upper_bound(), 32);
        assert_eq!(demand.ordinary_minimum(0), 7);
        assert_eq!(demand.ordinary_minimum(2), 5);
        assert_eq!(demand.ordinary_minimum(8), 3);
        assert_eq!(demand.ordinary_bound(8), 28);
    }
    fn information() -> Vec<u8> {
        let mut b = vec![0; 8];
        b.extend(6u32.to_le_bytes());
        b.extend(40u32.to_le_bytes());
        b.extend(24u32.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(0x100000u64.to_le_bytes());
        b.extend(0x10000u64.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend([0; 4]);
        b.extend([0, 0, 0, 0, 8, 0, 0, 0]);
        let length = b.len() as u32;
        b[..4].copy_from_slice(&length.to_le_bytes());
        b
    }
    struct Writer {
        initialized: usize,
    }
    impl PageInitializer for Writer {
        fn initialize(&mut self, _: u64, prefix: &[u8]) -> Result<(), SpaceError> {
            assert!(prefix.len() <= 4096);
            self.initialized += 1;
            Ok(())
        }
    }
    struct Cpu {
        refuse: bool,
    }
    fn host_metadata(frame: Frame) -> Result<MetadataAllocation, (SpaceError, Frame)> {
        Ok(MetadataAllocation::host(frame))
    }

    struct DynamicCpu {
        root: u64,
        refuse: bool,
    }
    impl RootRetirement for DynamicCpu {
        fn retire(&mut self, root: u64) -> Result<(), SpaceError> {
            assert_eq!(root, self.root);
            if self.refuse {
                Err(SpaceError::Active)
            } else {
                Ok(())
            }
        }
    }
    fn host_table_io() -> TableIo<Frame> {
        use std::{cell::RefCell, collections::BTreeMap};
        std::thread_local! {static WORDS: RefCell<BTreeMap<u64,[u64;512]>>=RefCell::new(BTreeMap::new());}
        TableIo {
            read: |frame, index| WORDS.with(|words| words.borrow()[&frame.address()][index]),
            write: |frame, index, value| {
                WORDS.with(|words| {
                    words.borrow_mut().get_mut(&frame.address()).unwrap()[index] = value
                })
            },
            zero: |frame| {
                WORDS.with(|words| {
                    words.borrow_mut().insert(frame.address(), [0; 512]);
                })
            },
            empty: |frame| {
                WORDS.with(|words| words.borrow()[&frame.address()].iter().all(|&v| v == 0))
            },
        }
    }

    #[test]
    fn compat_dynamic_owner_commits_edits_and_retires_low_pages_and_shared_data() {
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&(32u64 * 1024 * 1024).to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 1024];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let layout = UserLayout::Compat32;
        let base = layout.start();
        let mut demand = MappingDemand::new_process_for(layout);
        demand.include(base, 8192).unwrap();
        let admitted = demand;
        assert_eq!(demand.include(layout.end() - 4096, 8192), Err(SpaceError::Initialization));
        assert_eq!(demand, admitted);
        assert_eq!(MappingDemand::default().include(base, 4096), Ok(()));
        assert_eq!(MappingDemand::default().include(base - 4096, 4096), Err(SpaceError::Initialization));
        let kernel = KernelLinks { upper: [0x80004000, 0x80005000, 0x80006000] };
        let frame = memory.allocate().unwrap();
        let address = frame.address();
        let shared = memory.share(frame).unwrap();
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<0>::new_dynamic_for(
            layout, kernel, &mut memory, host_metadata, host_table_io(),
        ).unwrap();
        builder.system_data(&shared).unwrap();
        assert!(builder.map(layout.end(), Protection::ReadWrite, &[], &mut writer).is_err());
        assert_eq!(writer.initialized, 0);
        let mut space = builder.seal();
        let root = space.root();
        let mut cpu = DynamicCpu { root, refuse: false };
        assert_eq!(space.layout(), layout);
        assert_eq!(space.translate(deados_paging::SYSTEM_DATA, Access::Read), Some(address));
        assert!(!space.permits(deados_paging::SYSTEM_DATA, 1, Access::Write));
        space.edit_dynamic(&mut memory, &mut cpu, |e| {
            assert_eq!(e.commit_zeroed(layout.end()-4096, 8192, Protection::ReadWrite),
                Err(SpaceError::Initialization));
            assert_eq!(e.unmap(deados_paging::SYSTEM_DATA), Err(SpaceError::Initialization));
            assert_eq!(e.protect_range(deados_paging::SYSTEM_DATA, 4096, Protection::ReadWrite),
                Err(SpaceError::Initialization));
            e.commit_zeroed(base, 8192, Protection::ReadWrite)
        }).unwrap();
        assert!(space.is_demand(base));
        assert_eq!(memory.pending_commit_pages(), 2);
        assert_eq!(space.translate(base, Access::Read), None);
        space.edit_dynamic(&mut memory, &mut cpu, |e| {
            assert!(e.materialize(base, Access::Write, &mut writer)?);
            assert_eq!(e.protect_range(base, 8192, Protection::Read)?, Protection::ReadWrite);
            Ok(())
        }).unwrap();
        assert_eq!(memory.pending_commit_pages(), 1);
        assert!(space.translate(base, Access::Read).is_some());
        assert!(!space.permits(base, 1, Access::Write));
        let space = space.retire(&mut memory, &mut DynamicCpu { root, refuse: true })
            .unwrap_err().1;
        let mut space = space;
        assert_eq!(space.page_count(), 2);
        let tables = space.table_pages();
        space.edit_dynamic(&mut memory, &mut cpu, |e| e.unmap_range(base, 8192)).unwrap();
        // The low mapping has its own directory and leaf table. The PDPT
        // remains live because it also leads to the shared-data page.
        assert_eq!(space.table_pages(), tables - 2);
        assert_eq!(memory.pending_commit_pages(), 0);
        assert_eq!(space.page_count(), 1);
        assert_eq!(space.translate(deados_paging::SYSTEM_DATA, Access::Read), Some(address));
        memory.release_shared(shared).unwrap();
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.statistics().free_pages, before.free_pages);
        assert_eq!(memory.statistics().allocated_pages, before.allocated_pages);
    }

    #[test]
    fn live_demand_materialization_publishes_only_demand_zero_leaves() {
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&(32u64 * 1024 * 1024).to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 1024];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let layout = UserLayout::Compat32;
        let base = layout.start();
        let kernel = KernelLinks {
            upper: [0x80004000, 0x80005000, 0x80006000],
        };
        let frame = memory.allocate().unwrap();
        let shared = memory.share(frame).unwrap();
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<0>::new_dynamic_for(
            layout,
            kernel,
            &mut memory,
            host_metadata,
            host_table_io(),
        )
        .unwrap();
        builder.system_data(&shared).unwrap();
        let mut space = builder.seal();
        let mut cpu = DynamicCpu {
            root: space.root(),
            refuse: false,
        };
        space
            .edit_dynamic(&mut memory, &mut cpu, |e| {
                e.commit_zeroed(base, 8192, Protection::ReadWrite)?;
                e.protect_range(base + 4096, 4096, Protection::Read)?;
                Ok(())
            })
            .unwrap();
        let tables = space.table_pages();
        assert_eq!(
            space.materialize_demand_live(&mut memory, base + 4096, Access::Write, &mut writer),
            Err(SpaceError::Initialization)
        );
        assert!(space.is_demand(base + 4096));
        assert_eq!(
            space.materialize_demand_live(&mut memory, base + 8192, Access::Read, &mut writer),
            Err(SpaceError::NotCommitted)
        );
        assert_eq!(writer.initialized, 0);
        assert_eq!(
            space.materialize_demand_live(&mut memory, base + 12, Access::Write, &mut writer),
            Ok(true)
        );
        assert_eq!(writer.initialized, 1);
        assert_eq!(memory.pending_commit_pages(), 1);
        assert!(space.translate(base, Access::Write).is_some());
        assert_eq!(space.table_pages(), tables);
        // A resident page is not a demand leaf; the caller edits it stopped.
        assert_eq!(
            space.materialize_demand_live(&mut memory, base, Access::Write, &mut writer),
            Ok(false)
        );
        assert_eq!(writer.initialized, 1);
        // Only a page that is present has an accessed bit to restore.
        for (page, restored) in [
            (base, true),
            (base, false),
            (base + 4096, false),
            (base + 8192, false),
        ] {
            assert_eq!(space.restore_accessed_live(page + 5), Ok(restored));
        }
        space
            .edit_dynamic(&mut memory, &mut cpu, |e| e.unmap_range(base, 8192))
            .unwrap();
        assert_eq!(memory.pending_commit_pages(), 0);
        memory.release_shared(shared).unwrap();
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.statistics().free_pages, before.free_pages);
        assert_eq!(memory.statistics().allocated_pages, before.allocated_pages);
    }

    #[test]
    fn dynamic_root_owns_noncontiguous_tables_and_releases_reclaimed_branches() {
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&(32u64 * 1024 * 1024).to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 1024];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let kernel = KernelLinks { upper: [0x80004000, 0x80005000, 0x80006000] };
        let mut space =
            SpaceBuilder::<0>::new_dynamic(kernel, &mut memory, host_metadata, host_table_io())
                .unwrap()
                .seal();
        let mut cpu = DynamicCpu {
            root: space.root(),
            refuse: false,
        };
        assert_eq!(space.table_pages(), 2);
        let base = 0x1000000000u64;
        let count = 80;
        space
            .edit_dynamic(&mut memory, &mut cpu, |edit| {
                for i in 0..count {
                    edit.commit_zeroed(base + i * 0x200000, 4096, Protection::ReadWrite)?;
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(space.table_pages(), count as usize + 3);
        assert_eq!(space.metadata_pages(), count as usize);
        assert_eq!(memory.pending_commit_pages(), count as usize);
        assert_eq!(
            memory.statistics().free_pages,
            free - space.table_pages() - space.metadata_pages()
        );
        let root = space.root();
        assert_eq!(
            space.edit_dynamic(
                &mut memory,
                &mut DynamicCpu { root, refuse: true },
                |edit| { edit.unmap_range(base, 4096) }
            ),
            Err(SpaceError::Active)
        );
        assert!(space.is_demand(base));
        space
            .edit_dynamic(&mut memory, &mut cpu, |edit| {
                for i in 0..count {
                    edit.unmap_range(base + i * 0x200000, 4096)?;
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(space.table_pages(), 2);
        assert_eq!(space.metadata_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free - 2);
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn dynamic_table_admission_and_detached_failure_return_every_frame() {
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let kernel = KernelLinks { upper: [0x80004000, 0x80005000, 0x80006000] };
        let mut writer = Writer { initialized: 0 };
        {
            let mut build =
                SpaceBuilder::<0>::new_dynamic(kernel, &mut memory, host_metadata, host_table_io())
                    .unwrap();
            build
                .map(0x10000000000, Protection::ReadWrite, &[], &mut writer)
                .unwrap();
        }
        assert_eq!(memory.statistics().free_pages, free);
        let mut space =
            SpaceBuilder::<0>::new_dynamic(kernel, &mut memory, host_metadata, host_table_io())
                .unwrap()
                .seal();
        let mut pinned = vec![];
        while memory.commit_available() > 1 {
            pinned.push(memory.allocate().unwrap());
        }
        let mut cpu = DynamicCpu {
            root: space.root(),
            refuse: false,
        };
        let base = 0x10000000000u64;
        assert_eq!(
            space.edit_dynamic(&mut memory, &mut cpu, |edit| {
                edit.commit_zeroed(base, 4096, Protection::ReadWrite)
            }),
            Err(SpaceError::Physical(super::super::Error::Exhausted))
        );
        assert_eq!(space.table_pages(), 2);
        assert_eq!(space.metadata_pages(), 0);
        assert_eq!(memory.statistics().free_pages, 1);
        assert_eq!(memory.pending_commit_pages(), 0);
        for frame in pinned {
            memory.release(frame).unwrap();
        }
        space
            .edit_dynamic(&mut memory, &mut cpu, |edit| {
                edit.commit_zeroed(base, 4096, Protection::ReadWrite)
            })
            .unwrap();
        assert_eq!(space.table_pages(), 5);
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn large_sparse_directory_rejects_excess_and_releases_metadata() {
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&(32u64 * 1024 * 1024).to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 1024];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let mut pages = MappingStore::<0>::growing(
            memory.identity(),
            deados_paging::DYNAMIC_TABLE_LIMIT,
            host_metadata,
        )
        .unwrap();
        let base = 0x1000000000;
        let end = base + 1536 * 1024 * 1024;
        pages.prepare_range(base, end, 0, &mut memory).unwrap();
        assert_eq!(pages.metadata_pages(), 6144);
        assert_eq!(memory.statistics().free_pages, free - 6144);
        assert_eq!(
            pages.prepare_slot(end, &mut memory),
            Err(SpaceError::Capacity)
        );
        assert_eq!(pages.prepare_slot(end - 4096, &mut memory), Ok(393215));
        pages.prune_empty(&mut memory);
        assert_eq!(pages.metadata_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn growing_mapping_metadata_is_sparse_and_retires_empty_groups() {
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&(32u64 * 1024 * 1024).to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 1024];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let mut words = [[0; 512]; 24];
        let base = 0x1000000000u64;
        let pages = 5000usize;
        let mut cpu = Cpu { refuse: false };
        let mut writer = Writer { initialized: 0 };
        let mut space = SpaceBuilder::<0>::new_growing(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
            host_metadata,
        )
        .unwrap()
        .seal();
        assert_eq!(space.metadata_pages(), 0);
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.commit_zeroed(base, pages as u64 * 4096, Protection::ReadWrite)
            })
            .unwrap();
        assert_eq!(space.committed_page_count(), pages);
        assert_eq!(space.page_count(), 0);
        assert_eq!(space.metadata_pages(), pages.div_ceil(64));
        assert_eq!(space.accounting_pages(), (0, pages));
        assert_eq!(space.accounting_pages(), (0, pages));
        // Change just the last leaf of one group and the first of the next.
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.protect_range(base + 63 * 4096, 8192, Protection::Read)
            })
            .unwrap();
        for index in [62, 63, 64, 65] {
            let at = base + index * 4096;
            assert_eq!(space.permits(at, 1, Access::Write), index == 62 || index == 65);
        }
        assert_eq!(
            memory.statistics().free_pages,
            free - space.metadata_pages()
        );
        assert_eq!(memory.pending_commit_pages(), pages);
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                assert_eq!(
                    e.protect_range(base + 63 * 4096, 8192, Protection::ReadWrite)?,
                    Protection::Read
                );
                for index in [0, 63, 64, 4095, 4096, pages - 1] {
                    e.materialize(base + index as u64 * 4096, Access::Write, &mut writer)?;
                }
                e.unmap_range(base + 1024 * 4096, 512 * 4096)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(space.metadata_pages(), pages.div_ceil(64) - 8);
        assert_eq!(space.page_count(), 6);
        assert_eq!(space.committed_page_count(), pages - 512);
        assert_eq!(space.accounting_pages(), (6, pages - 512));
        assert_eq!(
            space.protection_run(base + 1024 * 4096, base + 1600 * 4096),
            (None, base + 1536 * 4096)
        );
        assert!(space.translate(base + 4096 * 4096, Access::Write).is_some());
        assert!(!space.permits(base + 1024 * 4096, 4096, Access::Read));
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.committed_pages(), 0);
    }

    #[test]
    fn growing_metadata_rolls_back_partial_admission_and_detached_builds() {
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let mut words = [[0; 512]; 8];
        let base = 0x1000000000u64;
        let mut writer = Writer { initialized: 0 };
        {
            let mut builder = SpaceBuilder::<0>::new_growing(
                &mut words,
                0x800000,
                TEST_KERNEL,
                &mut memory,
                host_metadata,
            )
            .unwrap();
            builder
                .map(base, Protection::ReadWrite, &[], &mut writer)
                .unwrap();
            builder
                .map(base + 64 * 4096, Protection::Read, &[], &mut writer)
                .unwrap();
        }
        assert_eq!(memory.statistics().free_pages, free);
        let mut space = SpaceBuilder::<0>::new_growing(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
            host_metadata,
        )
        .unwrap()
        .seal();
        let mut pinned = vec![];
        while memory.commit_available() > 1 {
            pinned.push(memory.allocate().unwrap());
        }
        assert_eq!(memory.statistics().free_pages, 1);
        let mut cpu = Cpu { refuse: false };
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.commit_zeroed(base, 65 * 4096, Protection::ReadWrite)
            }),
            Err(SpaceError::Physical(super::super::Error::Exhausted))
        );
        assert_eq!(space.metadata_pages(), 0);
        assert_eq!(space.committed_page_count(), 0);
        assert_eq!(memory.statistics().free_pages, 1);
        assert_eq!(memory.pending_commit_pages(), 0);
        for frame in pinned {
            memory.release(frame).unwrap();
        }
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.commit_zeroed(base, 65 * 4096, Protection::ReadWrite)
            })
            .unwrap();
        assert_eq!(space.metadata_pages(), 2);
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn reset_keeps_private_charges_without_reading_discarded_slots() {
        struct Disk;
        impl PageIo for Disk {
            fn stage_page_out(&mut self, _: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                Ok(())
            }
            fn flush_page_out(&mut self) -> Result<(), SpaceError> {
                Ok(())
            }
            fn page_in(&mut self, _: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                panic!("reset must not read old slot data")
            }
        }
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        memory.enable_paging(1).unwrap();
        let mut words = [[0; 512]; 8];
        let mut space = SpaceBuilder::<8>::new(&mut words, 0x800000, TEST_KERNEL, &mut memory)
            .unwrap()
            .seal();
        let base = 0x1000000000;
        let mut cpu = Cpu { refuse: false };
        let mut writer = Writer { initialized: 0 };
        space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
            e.commit_zeroed(base, 3 * 4096, Protection::ReadWrite)?;
            e.materialize(base, Access::Write, &mut writer)?;
            e.materialize(base + 4096, Access::Write, &mut writer)?;
            e.set_private_lock(base + 4096, 4096, true)?;
            assert!(e.reset_private(base, 8192).is_err());
            assert_eq!(e.trim_private(&mut Disk)?, 1);
            e.set_private_lock(base + 4096, 4096, false)?;
            e.protect_range(base + 4096, 4096, Protection::Read)?;
            e.reset_private(base, 4 * 4096)
        }).unwrap();
        assert_eq!(memory.committed_pages(), 3);
        assert_eq!(memory.paging_used_pages(), 1);
        assert_eq!(memory.pending_commit_pages(), 2);
        assert_eq!(space.page_count(), 0);
        assert!(space.is_demand(base) && space.is_demand(base + 4096));
        assert!(space.is_demand(base + 8192) && !space.is_demand(base + 12288));
        space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
            assert!(e.page_in_private(base, Access::Read, &mut Disk, &mut writer)?);
            assert!(e.materialize(base + 4096, Access::Write, &mut writer).is_err());
            e.reset_private(base, 4096)
        }).unwrap();
        assert_eq!(writer.initialized, 3);
        assert_eq!(memory.committed_pages(), 3);
        assert!(space.is_demand(base));
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.paging_used_pages(), 0);
        assert_eq!(memory.pending_commit_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn private_paging_preserves_commitment_and_rolls_back_failed_transfers() {
        struct Disk {
            fail: bool,
            saved: Option<usize>,
        }
        impl PageIo for Disk {
            fn stage_page_out(&mut self, slot: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                if self.fail {
                    return Err(SpaceError::PagingIo);
                }
                self.saved = Some(slot.index());
                Ok(())
            }
            fn flush_page_out(&mut self) -> Result<(), SpaceError> {
                Ok(())
            }
            fn page_in(&mut self, slot: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                assert_eq!(self.saved, Some(slot.index()));
                if self.fail {
                    Err(SpaceError::PagingIo)
                } else {
                    Ok(())
                }
            }
        }
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        memory.enable_paging(1).unwrap();
        let mut words = [[0; 512]; 8];
        let mut space = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x1000000000;
        let mut cpu = Cpu { refuse: false };
        let mut writer = Writer { initialized: 0 };
        let mut disk = Disk {
            fail: true,
            saved: None,
        };
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.commit_zeroed(base, 8192, Protection::ReadWrite)?;
                edit.materialize(base, Access::Write, &mut writer)?;
                edit.materialize(base + 4096, Access::Write, &mut writer)?;
                Ok(())
            })
            .unwrap();
        let original = space.translate(base, Access::Read);
        space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
            e.set_private_lock(base, 8192, true)?;
            e.set_private_lock(base, 4096, true)?;
            assert_eq!(e.trim_private(&mut disk)?, 0);
            assert!(e.set_private_lock(base, 12288, false).is_err());
            Ok(())
        }).unwrap();
        assert_eq!(space.residency(base), Some((Protection::ReadWrite, true, false)));
        space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
            e.set_private_lock(base, 8192, false)
        }).unwrap();
        let commit = memory.committed_pages();
        let ordinary = memory.commit_available();
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .trim_private(&mut disk)),
            Err(SpaceError::PagingIo)
        );
        assert_eq!(space.translate(base, Access::Read), original);
        assert_eq!(memory.paging_used_pages(), 0);
        disk.fail = false;
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .trim_private(&mut disk)),
            Ok(1)
        );
        assert_eq!(memory.paging_used_pages(), 1);
        assert_eq!(memory.statistics().free_pages, free - 1);
        assert_eq!(memory.committed_pages(), commit);
        assert_eq!(memory.commit_available(), ordinary + 1);
        assert_eq!(space.page_count(), 1);
        assert_eq!(space.private_page_count(), 2);
        assert!(space.paging_slot(base).is_some());
        assert!(!space.is_demand(base));
        disk.fail = true;
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .page_in_private(base, Access::Write, &mut disk, &mut writer)),
            Err(SpaceError::PagingIo)
        );
        assert_eq!(memory.statistics().free_pages, free - 1);
        assert_eq!(memory.paging_used_pages(), 1);
        assert!(space.paging_slot(base).is_some());
        disk.fail = false;
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.protect_range(base, 4096, Protection::NoAccess)?;
                assert_eq!(
                    e.page_in_private(base, Access::Read, &mut disk, &mut writer),
                    Err(SpaceError::Initialization)
                );
                e.protect_range(base, 4096, Protection::ReadWrite)?;
                assert!(e.page_in_private(base, Access::Read, &mut disk, &mut writer)?);
                assert_eq!(e.trim_private(&mut disk)?, 1);
                e.unmap(base)?;
                e.commit_zeroed(base, 4096, Protection::ReadWrite)?;
                Ok(())
            })
            .unwrap();
        assert!(space.is_demand(base));
        assert_eq!(memory.paging_used_pages(), 0);
        // A retired process must release swap slots even without refault.
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.trim_private(&mut disk)
            })
            .unwrap();
        assert_eq!(memory.paging_used_pages(), 1);
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.paging_used_pages(), 0);
        assert_eq!(memory.pending_commit_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }
    #[test]
    fn private_page_batches_publish_only_after_flush_and_release_failed_reservations() {
        struct Disk {
            writes: usize,
            flushes: usize,
            pending: usize,
            aborts: usize,
            fail_write: Option<usize>,
            fail_flush: Option<usize>,
            saved: [bool; 32],
        }
        impl PageIo for Disk {
            fn stage_page_out(&mut self, slot: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                self.writes += 1;
                self.pending += 1;
                // Even a failed write may have changed the slot's contents.
                self.saved[slot.index()] = true;
                if self.fail_write == Some(self.writes) {
                    Err(SpaceError::PagingIo)
                } else {
                    Ok(())
                }
            }
            fn flush_page_out(&mut self) -> Result<(), SpaceError> {
                self.flushes += 1;
                if self.fail_flush == Some(self.flushes) {
                    Err(SpaceError::PagingIo)
                } else {
                    self.pending = 0;
                    Ok(())
                }
            }
            fn abort_page_out(&mut self) {
                self.aborts += 1;
                self.pending = 0;
            }
            fn page_in(&mut self, slot: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                assert_eq!(self.pending, 0);
                assert!(self.saved[slot.index()]);
                Ok(())
            }
        }
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        memory.enable_paging(32).unwrap();
        let mut words = [[0; 512]; 8];
        let mut space = SpaceBuilder::<32>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x1000000000;
        let mut cpu = Cpu { refuse: false };
        let mut writer = Writer { initialized: 0 };
        let mut disk = Disk {
            writes: 0,
            flushes: 0,
            pending: 0,
            aborts: 0,
            fail_write: Some(4),
            fail_flush: None,
            saved: [false; 32],
        };
        const COUNT: usize = PAGE_OUT_BATCH + 4;
        let address = |i| base + i as u64 * 4096;
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.commit_zeroed(base, COUNT as u64 * 4096, Protection::ReadWrite)?;
                for i in 0..COUNT {
                    e.materialize(address(i), Access::Write, &mut writer)?;
                }
                Ok(())
            })
            .unwrap();
        let resident =
            core::array::from_fn::<_, COUNT, _>(|i| space.translate(address(i), Access::Read));
        let committed = memory.committed_pages();
        let resident_free = memory.statistics().free_pages;
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .trim_private(&mut disk)),
            Err(SpaceError::PagingIo)
        );
        assert_eq!((disk.writes, disk.flushes), (4, 0));
        assert_eq!((disk.aborts, disk.pending), (1, 0));
        assert_eq!(memory.paging_used_pages(), 0);
        assert_eq!(memory.statistics().free_pages, resident_free);
        for i in 0..COUNT {
            assert_eq!(space.translate(address(i), Access::Read), resident[i]);
        }

        disk.fail_write = None;
        disk.fail_flush = Some(1);
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .trim_private(&mut disk)),
            Err(SpaceError::PagingIo)
        );
        assert_eq!((disk.writes, disk.flushes), (4 + PAGE_OUT_BATCH, 1));
        assert_eq!((disk.aborts, disk.pending), (2, 0));
        assert_eq!(memory.paging_used_pages(), 0);
        assert_eq!(memory.committed_pages(), committed);
        for i in 0..COUNT {
            assert_eq!(space.translate(address(i), Access::Read), resident[i]);
        }

        // The first complete batch survives a failure in the next batch;
        // only its published leaves have retired PFNs and live slots.
        disk.fail_flush = Some(3);
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .trim_private(&mut disk)),
            Err(SpaceError::PagingIo)
        );
        assert_eq!(disk.flushes, 3);
        assert_eq!((disk.aborts, disk.pending), (3, 0));
        assert_eq!(memory.paging_used_pages(), PAGE_OUT_BATCH);
        assert_eq!(space.page_count(), COUNT - PAGE_OUT_BATCH);
        assert_eq!(memory.committed_pages(), committed);
        for i in 0..COUNT {
            assert_eq!(
                space.translate(address(i), Access::Read),
                if i < PAGE_OUT_BATCH {
                    None
                } else {
                    resident[i]
                }
            );
        }

        // A mixed batch includes both reused disk slots and fresh slots.
        // A failed flush retains both kinds of resident owner.
        disk.fail_flush = None;
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                for i in 0..2 {
                    assert!(e.page_in_private(address(i), Access::Read, &mut disk, &mut writer)?);
                }
                Ok(())
            })
            .unwrap();
        let before =
            core::array::from_fn::<_, COUNT, _>(|i| space.translate(address(i), Access::Read));
        let resident_free = memory.statistics().free_pages;
        disk.fail_flush = Some(4);
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .trim_private(&mut disk)),
            Err(SpaceError::PagingIo)
        );
        assert_eq!(memory.paging_used_pages(), PAGE_OUT_BATCH);
        assert_eq!(memory.disk_resident_pages(), 2);
        assert_eq!((disk.aborts, disk.pending), (4, 0));
        assert_eq!(memory.statistics().free_pages, resident_free);
        assert_eq!(memory.committed_pages(), committed);
        for i in 0..COUNT {
            assert_eq!(space.translate(address(i), Access::Read), before[i]);
        }

        disk.fail_flush = None;
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .trim_private(&mut disk)),
            Ok(COUNT - PAGE_OUT_BATCH + 2)
        );
        assert_eq!(disk.flushes, 5);
        assert_eq!((disk.aborts, disk.pending), (4, 0));
        assert_eq!(memory.paging_used_pages(), COUNT);
        assert_eq!(space.page_count(), 0);
        assert_eq!(memory.committed_pages(), committed);
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.paging_used_pages(), 0);
        assert_eq!(memory.disk_resident_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }
    #[test]
    fn stored_read_runs_stop_at_boundaries_and_rollback_every_unpublished_frame() {
        struct Disk {
            saved: [bool; 32],
            reads: usize,
            fail_at: Option<usize>,
        }
        impl PageIo for Disk {
            fn stage_page_out(&mut self, slot: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                self.saved[slot.index()] = true;
                Ok(())
            }
            fn flush_page_out(&mut self) -> Result<(), SpaceError> {
                Ok(())
            }
            fn page_in(&mut self, slot: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                assert!(self.saved[slot.index()], "never read an untouched slot");
                self.reads += 1;
                if self.fail_at == Some(self.reads) {
                    Err(SpaceError::PagingIo)
                } else {
                    Ok(())
                }
            }
        }
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        memory.enable_paging(32).unwrap();
        let mut words = [[0; 512]; 8];
        let mut space = SpaceBuilder::<32>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x1000000000;
        let end = base + 12 * 4096;
        let mut cpu = Cpu { refuse: false };
        let mut writer = Writer { initialized: 0 };
        let mut disk = Disk {
            saved: [false; 32],
            reads: 0,
            fail_at: None,
        };
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.commit_zeroed(base, end - base, Protection::ReadWrite)?;
                for i in 0..12 {
                    if i != 8 {
                        e.materialize(base + i * 4096, Access::Write, &mut writer)?;
                    }
                }
                assert_eq!(e.trim_private(&mut disk)?, 11);
                Ok(())
            })
            .unwrap();
        let run = StoredRun {
            base,
            pages: PAGE_IN_BATCH,
        };
        assert_eq!(
            space.stored_run(base, Access::Read, base..end, Direction::Forward, 99),
            Some(run)
        );
        assert_eq!(
            space.stored_run(
                base + 7 * 4096,
                Access::Read,
                base..end,
                Direction::Backward,
                8
            ),
            Some(run)
        );
        assert_eq!(
            space.stored_run(
                base + 6 * 4096,
                Access::Read,
                base..end,
                Direction::Forward,
                8
            ),
            Some(StoredRun {
                base: base + 6 * 4096,
                pages: 2
            })
        );
        assert_eq!(
            space.stored_run(
                base + 8 * 4096,
                Access::Read,
                base..end,
                Direction::Forward,
                8
            ),
            None
        );
        assert_eq!(
            space.stored_run(
                base,
                Access::Read,
                base..base + 2 * 4096,
                Direction::Forward,
                8
            ),
            Some(StoredRun { base, pages: 2 })
        );
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.protect_range(base + 3 * 4096, 4096, Protection::NoAccess)?;
                assert_eq!(
                    e.page_in_stored_run(run, Access::Read, &mut disk),
                    Err(SpaceError::Initialization)
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(
            space.stored_run(base, Access::Read, base..end, Direction::Forward, 8),
            Some(StoredRun { base, pages: 3 })
        );
        assert_eq!(
            space.stored_run(
                base + 3 * 4096,
                Access::Read,
                base..end,
                Direction::Forward,
                8
            ),
            None
        );
        assert_eq!(disk.reads, 0);
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.protect_range(base + 3 * 4096, 4096, Protection::ReadWrite)?;
                Ok(())
            })
            .unwrap();
        let before = memory.statistics().free_pages;
        let commitment = memory.committed_pages();
        let slots = memory.paging_used_pages();
        disk.fail_at = Some(3);
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .page_in_stored_run(run, Access::Read, &mut disk)),
            Err(SpaceError::PagingIo)
        );
        assert_eq!(disk.reads, 3);
        assert_eq!(memory.statistics().free_pages, before);
        assert_eq!(memory.disk_resident_pages(), 0);
        assert_eq!(memory.paging_used_pages(), slots);
        assert_eq!(memory.committed_pages(), commitment);
        for i in 0..PAGE_IN_BATCH {
            assert!(space.paging_slot(base + i as u64 * 4096).is_some());
        }
        disk.fail_at = None;
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| e
                .page_in_stored_run(run, Access::Read, &mut disk)),
            Ok(PAGE_IN_BATCH)
        );
        assert_eq!(memory.disk_resident_pages(), PAGE_IN_BATCH);
        assert_eq!(memory.paging_used_pages(), slots);
        for i in 0..PAGE_IN_BATCH {
            assert!(
                space
                    .translate(base + i as u64 * 4096, Access::Read)
                    .is_some()
            );
        }
        assert!(space.is_demand(base + 8 * 4096));
        // Reuse a released slot for a different page; adjacent virtual
        // addresses must not imply adjacency in the paging file.
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.unmap(base + 4096)?;
                e.commit_zeroed(base + 4096, 4096, Protection::ReadWrite)?;
                e.materialize(base + 4096, Access::Write, &mut writer)?;
                e.unmap(base + 10 * 4096)?;
                e.commit_zeroed(base + 10 * 4096, 4096, Protection::ReadWrite)?;
                e.materialize(base + 10 * 4096, Access::Write, &mut writer)?;
                // Assign the freed low slot to a high VA first.
                e.trim_private_limited(&mut disk, 1, false, PrivateVictim::Ram, |at| {
                    at == base + 10 * 4096
                })?;
                e.trim_private(&mut disk)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            space.stored_run(base, Access::Read, base..end, Direction::Forward, 8),
            Some(StoredRun { base, pages: 1 })
        );
        assert!(space.paging_slot(base + 4096).is_some());
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.paging_used_pages(), 0);
        assert_eq!(memory.disk_resident_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }
    #[test]
    fn disk_commitments_extend_admission_and_replace_even_when_every_slot_is_owned() {
        struct Disk([bool; 80]);
        impl PageIo for Disk {
            fn stage_page_out(&mut self, slot: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                self.0[slot.index()] = true;
                Ok(())
            }
            fn flush_page_out(&mut self) -> Result<(), SpaceError> {
                Ok(())
            }
            fn page_in(&mut self, slot: &PagingSlot, _: &Frame) -> Result<(), SpaceError> {
                assert!(self.0[slot.index()], "never read an uninitialized slot");
                Ok(())
            }
        }
        let mut bytes = information();
        bytes[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        assert_eq!(free, 256);
        memory.enable_paging(80).unwrap();
        assert_eq!(memory.disk_pool_pages(), 64);
        assert_eq!(memory.commit_limit(), free + 16);
        let mut pinned = vec![];
        while let Ok(frame) = memory.allocate() {
            pinned.push(frame);
        }
        assert_eq!(memory.commit_available(), 0);
        assert_eq!(memory.private_commit_available(), 80);
        let mut words = [[0; 512]; 8];
        let mut space = SpaceBuilder::<128>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x1000000000;
        let mut cpu = Cpu { refuse: false };
        let mut writer = Writer { initialized: 0 };
        let mut disk = Disk([false; 80]);
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |e| {
                e.commit_zeroed(base, 80 * 4096, Protection::ReadWrite)?;
                assert_eq!(
                    e.commit_zeroed(base + 80 * 4096, 4096, Protection::ReadWrite),
                    Err(SpaceError::Physical(super::super::Error::Exhausted))
                );
                for i in 0..64 {
                    assert!(e.page_in_private(
                        base + i * 4096,
                        Access::Write,
                        &mut disk,
                        &mut writer
                    )?);
                }
                assert_eq!(
                    e.page_in_private(base + 64 * 4096, Access::Read, &mut disk, &mut writer),
                    Err(SpaceError::Physical(super::super::Error::Exhausted))
                );
                assert_eq!(
                    e.trim_private_limited(&mut disk, 1, false, PrivateVictim::Disk, |at| at
                        == base)?,
                    1
                );
                assert!(e.page_in_private(
                    base + 64 * 4096,
                    Access::Read,
                    &mut disk,
                    &mut writer
                )?);
                assert_eq!(
                    e.trim_private_limited(&mut disk, 1, false, PrivateVictim::Disk, |at| at
                        == base + 4096)?,
                    1
                );
                assert!(e.page_in_private(base, Access::Read, &mut disk, &mut writer)?);
                Ok(())
            })
            .unwrap();
        assert_eq!(writer.initialized, 65);
        assert_eq!(memory.statistics().free_pages, 0);
        assert_eq!(memory.paging_used_pages(), 80);
        assert_eq!(memory.committed_pages(), memory.commit_limit());
        assert_eq!(memory.peak_committed_pages(), memory.commit_limit());
        assert_eq!(space.page_count(), 64);
        assert_eq!(space.private_page_count(), 80);
        assert!(space.disk_pending(base + 4096));
        assert!(space.is_demand(base + 79 * 4096));
        space.retire(&mut memory, &mut cpu).unwrap();
        for frame in pinned {
            memory.release(frame).unwrap();
        }
        assert_eq!(memory.paging_used_pages(), 0);
        assert_eq!(memory.disk_resident_pages(), 0);
        assert_eq!(memory.committed_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }
    #[test]
    fn shared_system_views_keep_one_backing_alive_until_the_last_space_retires() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let frame = memory.allocate().unwrap();
        let address = frame.address();
        let shared = memory.share(frame).unwrap();
        let mut first_words = [[0; 512]; 8];
        let mut second_words = [[0; 512]; 8];
        let mut first = SpaceBuilder::<4>::new(
            &mut first_words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap();
        first.system_data(&shared).unwrap();
        let first = first.seal();
        let mut second = SpaceBuilder::<4>::new(
            &mut second_words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap();
        second.system_data(&shared).unwrap();
        let mut second = second.seal();
        assert_eq!(
            first.translate(deados_paging::SYSTEM_DATA, Access::Read),
            Some(address)
        );
        assert_eq!(
            second.translate(deados_paging::SYSTEM_DATA, Access::Read),
            Some(address)
        );
        assert!(!first.permits(deados_paging::SYSTEM_DATA, 1, Access::Write));
        assert!(!first.permits(deados_paging::SYSTEM_DATA, 1, Access::Execute));
        assert_eq!(
            second.edit(
                &mut second_words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.unmap(deados_paging::SYSTEM_DATA)
            ),
            Err(SpaceError::Initialization)
        );
        memory.release_shared(shared).unwrap();
        first
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(memory.statistics().allocated_pages, 1);
        assert_eq!(
            second.translate(deados_paging::SYSTEM_DATA, Access::Read),
            Some(address)
        );
        second
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(
            memory.statistics(),
            crate::memory::physical::Statistics {
                peak_allocated_pages: 1,
                ..before
            }
        );
    }
    #[test]
    fn page_plan_patch_storage_and_mappings_roll_back_without_an_image_run() {
        // A DIR64 fixup crosses into the virtual zero tail of the second
        // page. Both patch pages must stage before any user leaf publishes.
        let mut source = crate::process::fixtures::executable();
        let put = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut source, 0xd0, 0x3000);
        put(&mut source, 0x190, 0x2000);
        put(&mut source, 0x98 + 112 + 5 * 8, 0x1100);
        put(&mut source, 0x98 + 116 + 5 * 8, 12);
        put(&mut source, 0x300, 0x1000);
        put(&mut source, 0x304, 12);
        source[0x308..0x30a].copy_from_slice(&0xaffcu16.to_le_bytes());
        let file = deados_pe::File::parse(&source).unwrap();
        let image = crate::process::UnboundPages::prepare(file, file.preferred_base + 0x40000, false)
            .unwrap().bind(&mut [], |_, _| unreachable!()).unwrap();
        struct Patches {
            slots: [Option<(u32, Frame, [u8; 4096])>; 2],
            limit: usize,
        }
        impl ImagePatchStorage for Patches {
            fn page(&self, rva: u32) -> Option<&[u8; 4096]> {
                self.slots.iter().flatten().find(|(at, _, _)| *at == rva).map(|(_, _, bytes)| bytes)
            }
            fn page_mut(&mut self, memory: &mut PhysicalMemory<'_>, rva: u32, prefix: &[u8])
                -> Result<&mut [u8; 4096], SpaceError> {
                let index = match self.slots.iter().position(|p| p.as_ref().is_some_and(|(at, _, _)| *at == rva)) {
                    Some(i) => i,
                    None => {
                        let i = self.slots[..self.limit].iter().position(Option::is_none)
                            .ok_or(SpaceError::Physical(crate::memory::Error::Exhausted))?;
                        let frame = memory.allocate().map_err(SpaceError::Physical)?;
                        let mut bytes = [0; 4096];
                        bytes[..prefix.len()].copy_from_slice(prefix);
                        self.slots[i] = Some((rva, frame, bytes));
                        i
                    }
                };
                Ok(&mut self.slots[index].as_mut().unwrap().2)
            }
            fn release_page(&mut self, memory: &mut PhysicalMemory<'_>, rva: u32) {
                let index = self.slots.iter().position(|p| p.as_ref().is_some_and(|(at, _, _)| *at == rva)).unwrap();
                memory.release(self.slots[index].take().unwrap().1).unwrap();
            }
            fn release_all(&mut self, memory: &mut PhysicalMemory<'_>) {
                for (_, frame, _) in self.slots.iter_mut().filter_map(Option::take) {
                    memory.release(frame).unwrap();
                }
            }
        }
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let kernel = TEST_KERNEL;
        let mut tables = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut patches = Patches { slots: [const { None }; 2], limit: 1 };
        let mut space = SpaceBuilder::<4>::new(&mut tables, 0x800000, kernel, &mut memory).unwrap().seal();
        assert_eq!(space.edit(&mut tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |edit|
            edit.demand_paged_image_with(&image, &mut patches, &mut writer, |_, _, _, _| Ok(None))),
            Err(SpaceError::Physical(crate::memory::Error::Exhausted)));
        assert_eq!(space.committed_page_count(), 0);
        assert_eq!(memory.statistics().free_pages, free);
        assert!(patches.slots.iter().all(Option::is_none));
        patches.limit = 2;
        // A failed second raw-page read releases the first staged patch.
        assert_eq!(space.edit(&mut tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |edit|
            edit.demand_paged_image_from_with(&image, &mut patches, &mut writer, false, |rva, page| {
                if rva == 0x2000 { return Err(SpaceError::PagingIo); }
                assert_eq!(rva, 0x1000);
                Ok(image.plan().copy_page(rva, page)?)
            }, |_, _, _, _| unreachable!())), Err(SpaceError::PagingIo));
        assert_eq!(space.committed_page_count(), 0);
        assert_eq!(memory.statistics().free_pages, free);
        assert!(patches.slots.iter().all(Option::is_none));
        // Fail during publication after the reconstructible header reservation.
        assert_eq!(space.edit(&mut tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |edit|
            edit.demand_paged_image_with(&image, &mut patches, &mut writer, |_, _, _, _|
                Err(SpaceError::Physical(crate::memory::Error::Exhausted)))),
            Err(SpaceError::Physical(crate::memory::Error::Exhausted)));
        assert_eq!(space.committed_page_count(), 0);
        assert_eq!(memory.statistics().free_pages, free);
        assert!(patches.slots.iter().all(Option::is_none));
        space.edit(&mut tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |edit|
            edit.demand_paged_image_with(&image, &mut patches, &mut writer, |_, _, _, value| {
                assert_eq!(&value[4092..], &0x40000u32.to_le_bytes());
                Ok(None)
            })).unwrap();
        assert_eq!(space.committed_page_count(), 3);
        assert_eq!(space.page_count(), 1);
        assert!(space.is_image_pending(image.base()));
        assert!(space.is_image_pending(image.base() + 8192));
        assert!(space.translate(image.base() + 4096, Access::Execute).is_some());
        assert!(!space.permits(image.base() + 4096, 1, Access::Write));
        assert_eq!(memory.statistics().free_pages, free - 1);
        assert_eq!(writer.initialized, 1);
        assert!(patches.slots.iter().all(Option::is_none));
        space.retire(&mut memory, &mut Cpu { refuse: false }).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
    }
    #[test]
    fn writable_image_data_and_zero_tail_are_committed_without_frames_and_patches_stay_eager() {
        let mut raw = crate::process::fixtures::executable().to_vec();
        raw.resize(0x600, 0);
        raw[0x400..0x600].fill(0x9a);
        let put = |b: &mut [u8], at: usize, v: u32| b[at..at+4].copy_from_slice(&v.to_le_bytes());
        raw[0x86..0x88].copy_from_slice(&2u16.to_le_bytes());
        put(&mut raw, 0xd0, 0x6000);
        let data = 0x188 + 40;
        raw[data..data+5].copy_from_slice(b".data");
        put(&mut raw, data+8, 0x4000);
        put(&mut raw, data+12, 0x2000);
        put(&mut raw, data+16, 0x200);
        put(&mut raw, data+20, 0x400);
        put(&mut raw, data+36, 0xc0000040);
        // An otherwise zero page has a real relocation target. It must
        // retain its adjusted value rather than taking demand-zero.
        put(&mut raw, 0x98+112+5*8, 0x1100);
        put(&mut raw, 0x98+116+5*8, 12);
        put(&mut raw, 0x300, 0x3000);
        put(&mut raw, 0x304, 12);
        raw[0x308..0x30a].copy_from_slice(&0xa000u16.to_le_bytes());
        let file = deados_pe::File::parse(&raw).unwrap();
        let base = file.preferred_base + 0x40000;
        let mut demand = MappingDemand::default();
        crate::process::include_image_demand(&file, base, &mut demand).unwrap();
        assert_eq!(demand.data(), 0);
        assert_eq!(demand.deferred_pages(), 4);
        let image = crate::process::UnboundPages::prepare(file, base, false).unwrap()
            .bind(&mut [], |_, _| unreachable!()).unwrap();
        struct Patch(Option<(Frame, [u8; 4096])>);
        impl ImagePatchStorage for Patch {
            fn page(&self, rva: u32) -> Option<&[u8;4096]> {
                assert!(rva <= 0x5000);
                self.0.as_ref().filter(|_| rva == 0x3000).map(|(_, bytes)| bytes)
            }
            fn page_mut(&mut self, memory: &mut PhysicalMemory<'_>, rva: u32, prefix: &[u8]) -> Result<&mut [u8;4096], SpaceError> {
                assert_eq!(rva, 0x3000);
                if self.0.is_none() {
                    let frame = memory.allocate().map_err(SpaceError::Physical)?;
                    let mut bytes = [0;4096];
                    bytes[..prefix.len()].copy_from_slice(prefix);
                    self.0 = Some((frame, bytes));
                }
                Ok(&mut self.0.as_mut().unwrap().1)
            }
            fn release_page(&mut self, memory: &mut PhysicalMemory<'_>, rva: u32) {
                assert_eq!(rva, 0x3000);
                memory.release(self.0.take().unwrap().0).unwrap();
            }
            fn release_all(&mut self, memory: &mut PhysicalMemory<'_>) {
                if let Some((frame, _)) = self.0.take() { memory.release(frame).unwrap(); }
            }
        }
        struct Capture(Vec<Vec<u8>>);
        impl PageInitializer for Capture {
            fn initialize(&mut self, _: u64, prefix: &[u8]) -> Result<(), SpaceError> {
                let mut bytes = vec![0;4096];
                bytes[..prefix.len()].copy_from_slice(prefix);
                self.0.push(bytes);
                Ok(())
            }
        }
        struct Disk(bool);
        impl PageIo for Disk {
            fn stage_page_out(&mut self, _: &PagingSlot, _: &Frame) -> Result<(), SpaceError> { self.0 = true; Ok(()) }
            fn flush_page_out(&mut self) -> Result<(), SpaceError> { Ok(()) }
            fn page_in(&mut self, _: &PagingSlot, _: &Frame) -> Result<(), SpaceError> { assert!(self.0); Ok(()) }
        }
        let mut info = information();
        info[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&info).unwrap();
        for prefer_disk in [false,true] {
            let mut bits = [0;8];
            let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
            let free = memory.statistics().free_pages;
            if prefer_disk { memory.enable_paging(8).unwrap(); }
            let mut tables = [[0;512];8];
            let mut space = SpaceBuilder::<8>::new(&mut tables, 0x800000, TEST_KERNEL, &mut memory).unwrap().seal();
            let mut cpu = Cpu { refuse: false };
            let mut writer = Capture(Vec::new());
            let mut patches = Patch(None);
            let mut map = |edit: &mut SpaceEditor<'_, '_, '_, '_, 8>| edit.demand_paged_image_from_with(
                &image, &mut patches, &mut writer, prefer_disk,
                |rva, page| { assert!(rva == 0x3000, "unexpected zero/immutable read"); Ok(image.plan().copy_page(rva,page)?) },
                |_,_,_,_| unreachable!("writable frames are private"));
            if !prefer_disk {
                let mut held = Vec::new();
                while memory.commit_available() > 3 { held.push(memory.reserve_commit().unwrap()); }
                assert_eq!(space.edit(&mut tables,0x800000,&mut memory,&mut cpu, &mut map), Err(SpaceError::Physical(super::super::Error::Exhausted)));
                assert_eq!(space.committed_page_count(), 0);
                assert_eq!(memory.commit_available(), 3);
                assert_eq!(memory.statistics().free_pages, free);
                for charge in held { memory.release_commit(charge).unwrap(); }
            }
            // Rebuild the mapper borrow with cleared initialization records.
            drop(map);
            writer.0.clear();
            space.edit(&mut tables,0x800000,&mut memory,&mut cpu, |edit| edit.demand_paged_image_from_with(
                &image,&mut patches,&mut writer,prefer_disk,
                |rva,page| { assert!(rva == 0x3000); Ok(image.plan().copy_page(rva,page)?) },
                |_,_,_,_| unreachable!())).unwrap();
            assert!(patches.0.is_none());
            assert_eq!(writer.0.len(), 1);
            assert_eq!(&writer.0[0][..8], &0x40000u64.to_le_bytes());
            assert_eq!(space.committed_page_count(), 6);
            assert_eq!(space.private_page_count(),4);
            assert_eq!(space.page_count(),1);
            assert_eq!(memory.statistics().free_pages,free-1);
            assert_eq!(memory.pending_commit_pages(), if prefer_disk { 0 } else { 3 });
            assert_eq!(memory.paging_used_pages(), if prefer_disk { 3 } else { 0 });
            let init = base + 0x2000;
            assert_eq!(space.image_data_pending(init), Some(prefer_disk));
            assert!(!space.is_demand(init));
            assert!(space.permits(init, 4096, Access::Write));
            struct Reject;
            impl PageInitializer for Reject {
                fn initialize(&mut self, _: u64, _: &[u8]) -> Result<(), SpaceError> {
                    Err(SpaceError::Initialization)
                }
            }
            let mut initialized = [0; 4096];
            image.plan().copy_page(0x2000, &mut initialized).unwrap();
            assert_eq!(&initialized[..512], &[0x9a; 512]);
            assert!(initialized[512..].iter().all(|&b| b == 0));
            space.edit(&mut tables,0x800000,&mut memory,&mut cpu, |edit| {
                assert!(edit.attach_image_data(init,Access::Execute,&initialized,&mut writer).is_err());
                assert!(edit.materialize(init,Access::Read,&mut writer).is_err());
                Ok(())
            }).unwrap();
            assert!(space.edit(&mut tables,0x800000,&mut memory,&mut cpu, |edit|
                edit.attach_image_data(init,Access::Read,&initialized,&mut Reject)).is_err());
            assert_eq!(space.image_data_pending(init),Some(prefer_disk));
            assert_eq!(space.page_count(),1);
            assert_eq!(memory.statistics().free_pages,free-1);
            assert_eq!(memory.pending_commit_pages(),if prefer_disk { 0 } else { 3 });
            assert_eq!(memory.paging_used_pages(),if prefer_disk { 3 } else { 0 });
            space.edit(&mut tables,0x800000,&mut memory,&mut cpu, |edit|
                edit.attach_image_data(init,Access::Write,&initialized,&mut writer)).unwrap();
            assert_eq!(space.image_data_pending(init),None);
            assert_eq!(writer.0[1],initialized);
            let zero = base + 0x4000;
            assert!(space.is_demand(zero) && space.is_demand(zero+4096));
            assert!(space.permits(zero,8192,Access::Write) && !space.permits(zero,1,Access::Execute));
            assert_eq!(space.protection_run(zero,zero+8192),(Some(Protection::ReadWrite),zero+8192));
            let mut disk = Disk(false);
            space.edit(&mut tables,0x800000,&mut memory,&mut cpu,|edit| {
                if prefer_disk {
                    assert!(edit.page_in_private(zero, Access::Read, &mut disk, &mut writer)?);
                    assert!(!disk.0,"no read or write of untouched slot");
                    assert_eq!(edit.trim_private(&mut disk)?,2);
                    assert!(edit.page_in_private(init,Access::Read,&mut disk,&mut writer)?);
                    assert!(edit.page_in_private(zero,Access::Write,&mut disk,&mut writer)?);
                } else {
                    assert!(edit.materialize(zero,Access::Write,&mut writer)?);
                }
                Ok(())
            }).unwrap();
            assert_eq!(writer.0[2],vec![0;4096]);
            assert_eq!(space.page_count(),3);
            assert_eq!(space.private_page_count(),4);
            assert!(space.is_demand(zero+4096));
            space.retire(&mut memory,&mut cpu).unwrap();
            assert_eq!(memory.pending_commit_pages(),0);
            assert_eq!(memory.paging_used_pages(),0);
            assert_eq!(memory.disk_resident_pages(),0);
            assert_eq!(memory.statistics().free_pages,free);
        }
    }
    #[test]
    fn raw_image_views_clip_virtual_layout_and_roll_back_private_admission() {
        let mut raw = crate::process::fixtures::executable().to_vec();
        raw.resize(0x600, 0);
        raw[0x400..0x600].fill(0x9a);
        let put = |b: &mut [u8], at: usize, v: u32| b[at..at+4].copy_from_slice(&v.to_le_bytes());
        raw[0x86..0x88].copy_from_slice(&2u16.to_le_bytes());
        put(&mut raw, 0xd0, 0x4000);
        let data = 0x188 + 40;
        raw[data..data+5].copy_from_slice(b".data");
        put(&mut raw, data+8, 0x2000);
        put(&mut raw, data+12, 0x2000);
        put(&mut raw, data+16, 0x200);
        put(&mut raw, data+20, 0x400);
        put(&mut raw, data+36, 0xc0000040);
        let file = deados_pe::File::parse(&raw).unwrap();
        let mut info = information();
        info[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&info).unwrap();
        let mut bits = [0;8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let mut words = [[0;512];8];
        let mut space = SpaceBuilder::<8>::new(&mut words, 0x800000,
            TEST_KERNEL, &mut memory).unwrap().seal();
        let base = 0x140000000;
        let mut writer = Writer { initialized: 0 };
        let mut cpu = Cpu { refuse: false };
        let mut held = Vec::new();
        while memory.commit_available() > 1 { held.push(memory.reserve_commit().unwrap()); }
        let result = space.edit(&mut words,0x800000,&mut memory,&mut cpu, |e|
            e.map_image_view(&file,base,0x2000,8192,false,&mut writer));
        assert_eq!(result,Err(SpaceError::Physical(super::super::Error::Exhausted)));
        assert_eq!(space.committed_page_count(),0);
        assert_eq!(memory.commit_available(),1);
        assert_eq!(memory.statistics().free_pages,free);
        for charge in held { memory.release_commit(charge).unwrap(); }
        space.edit(&mut words,0x800000,&mut memory,&mut cpu, |e| {
            e.map_image_view(&file,base,0x2000,8192,false,&mut writer)?;
            // The second clipped view must not overlap the published one.
            assert!(e.map_image_view(&file,base,0,4096,false,&mut writer).is_err());
            assert!(e.map_image_view(&file,base+8192,0x3000,8192,false,&mut writer).is_err());
            Ok(())
        }).unwrap();
        assert_eq!(writer.initialized,0);
        assert_eq!(memory.statistics().free_pages,free);
        assert_eq!(space.committed_page_count(),2);
        assert_eq!(space.private_page_count(),2);
        assert_eq!(space.page_count(),0);
        assert_eq!(space.protection_run(base,base+8192),(Some(Protection::WriteCopy),base+8192));
        assert_eq!(space.image_data_pending(base),Some(false));
        assert_eq!(space.image_data_pending(base+4096),None);
        assert!(space.is_demand(base+4096));
        let mut initial = [0;4096];
        initial[..512].copy_from_slice(file.image_page_prefix(0x2000).unwrap());
        space.edit(&mut words,0x800000,&mut memory,&mut cpu, |e| {
            assert!(e.attach_image_data(base,Access::Write,&initial,&mut writer)?);
            assert!(e.materialize(base+4096,Access::Read,&mut writer)?);
            assert_eq!(e.trim_image_limited(8,false)?,0);
            Ok(())
        }).unwrap();
        assert_eq!(space.image_data_pending(base+4096),None);
        assert_eq!(space.protection_run(base,base+8192),(Some(Protection::ReadWrite),base+8192));
        space.edit(&mut words,0x800000,&mut memory,&mut cpu,|e| e.unmap_range(base,8192)).unwrap();
        struct NoIo;
        impl PageIo for NoIo {
            fn stage_page_out(&mut self, _: &PagingSlot, _: &Frame) -> Result<(), SpaceError> { panic!("unexpected output") }
            fn flush_page_out(&mut self) -> Result<(), SpaceError> { panic!("unexpected flush") }
            fn page_in(&mut self, _: &PagingSlot, _: &Frame) -> Result<(), SpaceError> { panic!("untouched disk slot") }
        }
        memory.enable_paging(8).unwrap();
        space.edit(&mut words,0x800000,&mut memory,&mut cpu,|e| {
            e.map_image_view(&file,base,0x3000,4096,true,&mut writer)?;
            assert!(e.page_in_private(base,Access::Read,&mut NoIo,&mut writer)?);
            Ok(())
        }).unwrap();
        assert_eq!(space.protection_run(base,base+4096),(Some(Protection::ReadWrite),base+4096));
        assert!(space.translate(base, Access::Write).is_some());
        space.retire(&mut memory,&mut cpu).unwrap();
        assert_eq!(memory.pending_commit_pages(),0);
        assert_eq!(memory.paging_used_pages(),0);
        assert_eq!(memory.disk_resident_pages(),0);
        assert_eq!(memory.statistics().free_pages,free);
    }
    #[test]
    fn writable_image_cow_aliases_and_exclusive_fallbacks_keep_their_charge() {
        struct Copier { copied: usize, fail: bool, source: u64 }
        impl PageInitializer for Copier {
            fn initialize(&mut self, _: u64, _: &[u8]) -> Result<(), SpaceError> { Ok(()) }
            fn copy_shared(&mut self, physical: u64, source: &SharedFrame) -> Result<(), SpaceError> {
                assert_eq!(source.address(), self.source);
                assert_ne!(physical, self.source);
                if self.fail { return Err(SpaceError::Initialization); }
                self.copied += 1;
                Ok(())
            }
        }
        struct NoIo;
        impl PageIo for NoIo {
            fn stage_page_out(&mut self, _: &PagingSlot, _: &Frame) -> Result<(), SpaceError> { panic!("clean initializer is not written") }
            fn flush_page_out(&mut self) -> Result<(), SpaceError> { panic!("no outstanding writes") }
            fn page_in(&mut self, _: &PagingSlot, _: &Frame) -> Result<(), SpaceError> { panic!("untouched slot is not read") }
        }
        let mut info = information();
        info[32..40].copy_from_slice(&0x100000u64.to_le_bytes());
        let boot = BootInfo::parse(&info).unwrap();
        let base = 0x140000000;
        let other = base + 4096;
        let page = [0x37;4096];
        for disk in [false, true] {
            let mut bits = [0;8];
            let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
            let free = memory.statistics().free_pages;
            if disk { memory.enable_paging(8).unwrap(); }
            let frame = memory.allocate().unwrap();
            let owner = memory.share(frame).unwrap();
            let mut a_words = [[0;512];8];
            let mut b_words = [[0;512];8];
            let kernel = TEST_KERNEL;
            let mut a = SpaceBuilder::<4>::new(&mut a_words, 0x800000, kernel, &mut memory).unwrap().seal();
            let mut b = SpaceBuilder::<4>::new(&mut b_words, 0x800000, kernel, &mut memory).unwrap().seal();
            let mut cpu = Cpu { refuse: false };
            let mut writer = Copier { copied: 0, fail: true, source: owner.address() };
            let reserve = |e: &mut SpaceEditor<'_, '_, '_, '_, 4>, at| {
                map_private_image_pending(e.tables, e.pages, e.memory, at, Protection::ReadWrite, disk, true)
            };
            let attach = |e: &mut SpaceEditor<'_, '_, '_, '_, 4>, at| {
                e.attach_image_copy(at, Access::Read, &page, |m,p,bytes| {
                    assert_eq!(p, Protection::WriteCopy);
                    assert_eq!(bytes, &page);
                    m.retain_shared(&owner).map(Some).map_err(SpaceError::Physical)
                })
            };
            a.edit(&mut a_words,0x800000,&mut memory,&mut cpu, |e| {
                reserve(e,base)?;
                reserve(e,other)?;
                assert!(!e.attach_image_copy(base,Access::Write,&page,|_,_,_| unreachable!())?);
                assert_eq!(e.attach_image_copy(base,Access::Read,&page,|_,_,_| Err(SpaceError::Initialization)),
                    Err(SpaceError::Initialization));
                assert!(attach(e,base)?);
                assert!(!e.attach_image_copy(other,Access::Read,&page,|_,_,_| Ok(None))?);
                assert!(e.attach_image_data(other,Access::Read,&page,&mut writer)?);
                Ok(())
            }).unwrap();
            b.edit(&mut b_words,0x800000,&mut memory,&mut cpu, |e| {
                reserve(e,base)?;
                assert!(attach(e,base)?);
                Ok(())
            }).unwrap();
            assert_eq!(a.protection_run(base, other+4096), (Some(Protection::WriteCopy),other+4096));
            assert_eq!(a.translate(base, Access::Read),Some(owner.address()));
            assert_eq!(b.translate(base, Access::Read),Some(owner.address()));
            assert_eq!(a.translate(base, Access::Write),None);
            assert_eq!(a.translate(other, Access::Write),None);
            assert_eq!(a.translate(base, Access::Execute),None);
            assert_eq!(memory.shared_reference_count(&owner),Some(3));
            assert_eq!(a.private_page_count(),2);
            assert_eq!(b.private_page_count(),1);
            let charged = memory.committed_pages();
            let physical = memory.statistics().free_pages;
            let pending = memory.pending_commit_pages();
            let used = memory.paging_used_pages();
            assert_eq!(a.edit(&mut a_words,0x800000,&mut memory,&mut cpu, |e|
                e.materialize(base,Access::Write,&mut writer)),Err(SpaceError::Initialization));
            assert_eq!(memory.committed_pages(),charged);
            assert_eq!(memory.statistics().free_pages,physical);
            assert_eq!(memory.pending_commit_pages(),pending);
            assert_eq!(memory.paging_used_pages(),used);
            assert_eq!(a.translate(base,Access::Read),Some(owner.address()));
            assert_eq!(memory.shared_reference_count(&owner),Some(3));
            writer.fail = false;
            a.edit(&mut a_words,0x800000,&mut memory,&mut cpu, |e| {
                assert!(e.protect_range(base,4096,Protection::ReadWrite).is_err());
                assert!(e.materialize(base,Access::Write,&mut writer)?);
                Ok(())
            }).unwrap();
            let private = a.translate(base,Access::Write).unwrap();
            assert_ne!(private,owner.address());
            assert_eq!(writer.copied,1);
            // Sealing a private image page must not change its backing or
            // the other process's copy-on-write alias, with or without paging.
            a.validate_image_range(base, 4096).unwrap();
            a.edit(&mut a_words, 0x800000, &mut memory, &mut cpu, |e| {
                assert_eq!(e.protect_range(base, 4096, Protection::Read)?, Protection::ReadWrite);
                Ok(())
            }).unwrap();
            assert_eq!(a.translate(base, Access::Read), Some(private));
            assert_eq!(a.translate(base, Access::Write), None);
            assert_eq!(b.protection_run(base, base + 4096).0, Some(Protection::WriteCopy));
            a.edit(&mut a_words, 0x800000, &mut memory, &mut cpu, |e| {
                assert_eq!(e.protect_range(base, 4096, Protection::ReadWrite)?, Protection::Read);
                Ok(())
            }).unwrap();
            assert_eq!(b.translate(base,Access::Read),Some(owner.address()));
            assert_eq!(memory.shared_reference_count(&owner),Some(2));
            // Clean exclusive fallback trim returns the exact prior charge.
            assert_eq!(a.edit(&mut a_words,0x800000,&mut memory,&mut cpu, |e| {
                if disk {
                    // Pool replacement must honor the protected output
                    // range and discard clean disk frames without I/O.
                    assert_eq!(e.trim_private_limited(&mut NoIo,1,false,PrivateVictim::Disk,|_| false)?,0);
                    e.trim_private_limited(&mut NoIo,1,false,PrivateVictim::Disk,|page| page == other)
                } else {
                    e.trim_image_limited(8,false)
                }
            }).unwrap(),1);
            assert_eq!(a.image_data_pending(other),Some(disk));
            assert_eq!(a.translate(base,Access::Write),Some(private));
            // A clean shared alias can be discarded without I/O or changing
            // the other process's private frame.
            assert_eq!(b.edit(&mut b_words,0x800000,&mut memory,&mut cpu, |e|
                e.trim_image_limited(8,false)).unwrap(),1);
            assert_eq!(memory.shared_reference_count(&owner),Some(1));
            assert_eq!(b.image_data_pending(base),Some(disk));
            b.edit(&mut b_words,0x800000,&mut memory,&mut cpu, |e| {
                assert!(attach(e,base)?);
                Ok(())
            }).unwrap();
            a.edit(&mut a_words,0x800000,&mut memory,&mut cpu, |e| {
                assert!(e.attach_image_data(other,Access::Read,&page,&mut writer)?);
                Ok(())
            }).unwrap();
            let exclusive = a.translate(other,Access::Read).unwrap();
            a.edit(&mut a_words,0x800000,&mut memory,&mut cpu, |e| {
                assert!(e.materialize(other,Access::Write,&mut writer)?);
                Ok(())
            }).unwrap();
            assert_eq!(a.translate(other,Access::Write),Some(exclusive));
            assert_eq!(writer.copied,1);
            assert_eq!(a.protection_run(base,other+4096),(Some(Protection::ReadWrite),other+4096));
            assert_eq!(a.private_page_count(),2);
            assert_eq!(b.private_page_count(),1);
            a.retire(&mut memory,&mut cpu).unwrap();
            b.retire(&mut memory,&mut cpu).unwrap();
            assert_eq!(memory.shared_reference_count(&owner),Some(1));
            memory.release_shared(owner).unwrap();
            assert_eq!(memory.pending_commit_pages(),0);
            assert_eq!(memory.paging_used_pages(),0);
            assert_eq!(memory.disk_resident_pages(),0);
            assert_eq!(memory.statistics().free_pages,free);
        }
    }
    #[test]
    fn deferred_image_pages_remain_committed_and_attach_only_on_permitted_access() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let source = crate::process::fixtures::executable();
        let mut storage = [0; 8192];
        let image = crate::process::UnboundImage::prepare(&source, &mut storage, 0x140000000)
            .unwrap().bind(&mut [], |_, _| unreachable!()).unwrap();
        let mut tables = [[0; 512]; 8];
        let kernel = TEST_KERNEL;
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<4>::new(&mut tables, 0x800000, kernel, &mut memory).unwrap();
        builder.demand_image_with(&image, &mut writer, |_, _, _, _| panic!("defer both pages")).unwrap();
        let mut space = builder.seal();
        assert_eq!(space.committed_page_count(), 2);
        assert_eq!(space.page_count(), 0);
        assert_eq!(space.private_page_count(), 0);
        assert_eq!(memory.statistics().free_pages, free);
        let entry = image.entry().unwrap();
        let data: &[u8; 4096] = image.bytes()[4096..8192].try_into().unwrap();
        assert!(space.is_image_pending(entry));
        assert!(space.permits(entry, 1, Access::Execute));
        assert!(!space.permits(entry, 1, Access::Write));
        assert_eq!(space.translate(entry, Access::Read), None);
        space.edit(&mut tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |e| {
            assert_eq!(e.attach_image(entry, Access::Write, data, &mut writer, |_, _, _| unreachable!()),
                Err(SpaceError::Initialization));
            assert_eq!(e.protect_range(entry, 4096, Protection::ReadWrite), Err(SpaceError::Initialization));
            assert_eq!(e.attach_image(entry, Access::Execute, data, &mut writer, |_, _, _|
                Err(SpaceError::Physical(crate::memory::Error::Exhausted))),
                Err(SpaceError::Physical(crate::memory::Error::Exhausted)));
            Ok(())
        }).unwrap();
        assert!(space.is_image_pending(entry));
        assert_eq!(memory.statistics().free_pages, free);
        space.edit(&mut tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |e| {
            // Simulate a full shared index; the private fallback remains immutable.
            e.attach_image(entry, Access::Execute, data, &mut writer, |_, _, _| Ok(None))?;
            assert_eq!(e.protect_range(entry, 4096, Protection::ReadWrite), Err(SpaceError::Initialization));
            Ok(())
        }).unwrap();
        assert_eq!(space.page_count(), 1);
        assert!(space.translate(entry, Access::Execute).is_some());
        assert!(space.is_image_pending(image.base()));
        assert_eq!(writer.initialized, 1);
        space.edit(&mut tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |e|
            e.unmap_range(image.base(), image.bytes().len() as u64)).unwrap();
        assert_eq!(space.committed_page_count(), 0);
        space.retire(&mut memory, &mut Cpu { refuse: false }).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
    }
    #[test]
    fn reconstructible_images_trim_aliases_without_destroying_other_owners_or_eager_bytes() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let source = crate::process::fixtures::executable();
        let mut storage = [0; 8192];
        let image = crate::process::UnboundImage::prepare(&source, &mut storage, 0x140000000)
            .unwrap().bind(&mut [], |_, _| unreachable!()).unwrap();
        let kernel = TEST_KERNEL;
        let mut a_tables = [[0; 512]; 8];
        let mut b_tables = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut a = SpaceBuilder::<4>::new(&mut a_tables, 0x800000, kernel, &mut memory).unwrap();
        a.demand_image_with(&image, &mut writer, |_, _, _, _| unreachable!()).unwrap();
        // An unrelated ordinary writable page is never a trim candidate.
        a.map(0x150000000, Protection::ReadWrite, b"data", &mut writer).unwrap();
        let mut a = a.seal();
        // Eager image bytes may contain fixups; even an identical frame
        // retained by a pinned mapping must survive the clean alias trim.
        let code = memory.allocate().unwrap();
        let code = memory.share(code).unwrap();
        let mut b = SpaceBuilder::<4>::new(&mut b_tables, 0x800000, kernel, &mut memory).unwrap();
        b.image_with(&image, &mut writer, |m, address, _, _| {
            if Some(address) == image.entry() { m.retain_shared(&code).map(Some).map_err(SpaceError::Physical) }
            else { Ok(None) }
        }).unwrap();
        let mut b = b.seal();
        let entry = image.entry().unwrap();
        let data: &[u8; 4096] = image.bytes()[4096..8192].try_into().unwrap();
        let header: &[u8; 4096] = image.bytes()[..4096].try_into().unwrap();
        a.edit(&mut a_tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |e| {
            e.attach_image(entry, Access::Execute, data, &mut writer, |m, _, _|
                m.retain_shared(&code).map(Some).map_err(SpaceError::Physical))?;
            e.attach_image(image.base(), Access::Read, header, &mut writer, |_, _, _| Ok(None))
        }).unwrap();
        assert_eq!(memory.shared_reference_count(&code), Some(3));
        let resident = memory.statistics().free_pages;
        assert_eq!(a.edit(&mut a_tables, 0x800000, &mut memory, &mut Cpu { refuse: true }, |e|
            e.trim_image_limited(2, false)), Err(SpaceError::Active));
        assert_eq!(a.page_count(), 3);
        assert_eq!(b.edit(&mut b_tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |e|
            e.trim_image_limited(usize::MAX, false)).unwrap(), 0);
        assert_eq!(a.edit(&mut a_tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |e|
            e.trim_image_limited(1, false)).unwrap(), 1);
        assert_eq!(a.page_count(), 2);
        assert_eq!(a.edit(&mut a_tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |e|
            e.trim_image_limited(1, false)).unwrap(), 1);
        assert_eq!(a.page_count(), 1);
        assert_eq!(a.committed_page_count(), 3);
        assert_eq!(memory.statistics().free_pages, resident + 1); // private fallback only
        assert_eq!(memory.shared_reference_count(&code), Some(2));
        assert!(a.is_image_pending(entry));
        assert!(a.is_image_pending(image.base()));
        assert!(a.permits(entry, 1, Access::Execute));
        assert!(!a.permits(entry, 1, Access::Write));
        assert_eq!(b.translate(entry, Access::Execute), Some(code.address()));
        a.edit(&mut a_tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |e|
            e.attach_image(entry, Access::Execute, data, &mut writer, |m, _, _|
                m.retain_shared(&code).map(Some).map_err(SpaceError::Physical))).unwrap();
        assert_eq!(a.translate(entry, Access::Execute), Some(code.address()));
        b.retire(&mut memory, &mut Cpu { refuse: false }).unwrap();
        assert_eq!(memory.shared_reference_count(&code), Some(2));
        a.retire(&mut memory, &mut Cpu { refuse: false }).unwrap();
        assert_eq!(memory.shared_reference_count(&code), Some(1));
        memory.release_shared(code).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
    }
    #[test]
    fn immutable_image_loans_survive_other_spaces_and_never_gain_write_access() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let source = crate::process::fixtures::executable();
        let mut image_bytes = [0; 8192];
        let image = crate::process::UnboundImage::prepare(&source, &mut image_bytes, 0x140000000)
            .unwrap().bind(&mut [], |_, _| unreachable!()).unwrap();
        let entry = image.entry().unwrap();
        let header = memory.allocate().unwrap();
        let code = memory.allocate().unwrap();
        let header = memory.share(header).unwrap();
        let code = memory.share(code).unwrap();
        let with = |memory: &mut PhysicalMemory<'_>, address, protection, _: &[u8]| {
            assert!(matches!(protection, Protection::Read | Protection::ExecuteRead));
            memory.retain_shared(if address == image.base() { &header } else { &code })
                .map(Some).map_err(SpaceError::Physical)
        };
        let kernel = TEST_KERNEL;
        let mut a_tables = [[0; 512]; 8];
        let mut b_tables = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut a = SpaceBuilder::<4>::new(&mut a_tables, 0x800000, kernel, &mut memory).unwrap();
        a.image_with(&image, &mut writer, with).unwrap();
        let mut a = a.seal();
        let mut b = SpaceBuilder::<4>::new(&mut b_tables, 0x800000, kernel, &mut memory).unwrap().seal();
        b.edit(&mut b_tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |edit| {
            edit.image_with(&image, &mut writer, with)
        }).unwrap();
        assert_eq!(writer.initialized, 0);
        assert_eq!(a.private_page_count(), 0);
        assert_eq!(b.private_page_count(), 0);
        assert_eq!(a.translate(entry, Access::Execute), Some(code.address()));
        assert_eq!(b.translate(entry, Access::Execute), Some(code.address()));
        b.validate_image_range(entry, 4096).unwrap();
        assert!(!b.permits(entry, 1, Access::Write));
        assert_eq!(memory.shared_reference_count(&code), Some(3));
        assert_eq!(b.edit(&mut b_tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |edit|
            edit.protect_range(entry, 4096, Protection::ReadWrite)), Err(SpaceError::Initialization));
        // The data page can be detached without making the loan writable.
        let data = image.base();
        b.validate_image_range(data, 4096).unwrap();
        let before = memory.statistics().free_pages;
        b.edit(
            &mut b_tables,
            0x800000,
            &mut memory,
            &mut Cpu { refuse: false },
            |edit| {
                // Writer defaults to rejecting copies.
                assert!(edit.detach_image(entry, &mut writer).is_err());
                edit.detach_image(data, &mut writer)
            },
        )
        .unwrap_err();
        assert_eq!(memory.statistics().free_pages, before);
        assert_eq!(b.translate(data, Access::Read), Some(header.address()));
        assert_eq!(memory.shared_reference_count(&header), Some(3));
        assert_eq!(b.translate(entry, Access::Execute), Some(code.address()));
        assert_eq!(memory.shared_reference_count(&code), Some(3));
        struct CopyData(u64);
        impl PageInitializer for CopyData {
            fn initialize(&mut self, _: u64, _: &[u8]) -> Result<(), SpaceError> {
                unreachable!()
            }
            fn copy_shared(&mut self, dest: u64, source: &SharedFrame) -> Result<(), SpaceError> {
                assert_ne!(dest, self.0);
                assert_eq!(source.address(), self.0);
                Ok(())
            }
        }
        b.edit(
            &mut b_tables,
            0x800000,
            &mut memory,
            &mut Cpu { refuse: false },
            |edit| edit.detach_image(data, &mut CopyData(header.address())),
        )
        .unwrap();
        assert!(!b.permits(data, 1, Access::Write));
        assert_eq!(memory.shared_reference_count(&header), Some(2));
        for (next, old) in [(Protection::ReadWrite, Protection::Read),
                            (Protection::Read, Protection::ReadWrite)] {
            let previous = b.edit(&mut b_tables, 0x800000, &mut memory, &mut Cpu { refuse: false },
                |edit| edit.protect_range(data, 4096, next)).unwrap();
            assert_eq!(previous, old);
            assert_eq!(b.permits(data, 1, Access::Write), next == Protection::ReadWrite);
            assert_ne!(b.translate(data, Access::Read), Some(header.address()));
            assert_eq!(a.translate(data, Access::Read), Some(header.address()));
            assert!(!a.permits(data, 1, Access::Write));
        }
        // Detached code keeps running until its protection changes, and the
        // other address space keeps the original frame.
        a.edit(
            &mut a_tables,
            0x800000,
            &mut memory,
            &mut Cpu { refuse: false },
            |edit| edit.detach_image(entry, &mut CopyData(code.address())),
        )
        .unwrap();
        let detached = a.translate(entry, Access::Execute).unwrap();
        assert_ne!(detached, code.address());
        assert!(!a.permits(entry, 1, Access::Write));
        assert_eq!(memory.shared_reference_count(&code), Some(2));
        for (next, old) in [
            (Protection::ReadWrite, Protection::ExecuteRead),
            (Protection::ExecuteRead, Protection::ReadWrite),
        ] {
            let previous = a
                .edit(
                    &mut a_tables,
                    0x800000,
                    &mut memory,
                    &mut Cpu { refuse: false },
                    |edit| edit.protect_range(entry, 4096, next),
                )
                .unwrap();
            assert_eq!(previous, old);
            assert_eq!(
                a.permits(entry, 1, Access::Write),
                next == Protection::ReadWrite
            );
            assert_eq!(a.translate(entry, Access::Read), Some(detached));
            assert_eq!(b.translate(entry, Access::Execute), Some(code.address()));
            assert!(!b.permits(entry, 1, Access::Write));
        }
        a.retire(&mut memory, &mut Cpu { refuse: false }).unwrap();
        assert_eq!(memory.shared_reference_count(&code), Some(2));
        assert_eq!(b.translate(entry, Access::Execute), Some(code.address()));
        b.edit(&mut b_tables, 0x800000, &mut memory, &mut Cpu { refuse: false }, |edit|
            edit.unmap_range(image.base(), image.bytes().len() as u64)).unwrap();
        assert_eq!(memory.shared_reference_count(&code), Some(1));
        b.retire(&mut memory, &mut Cpu { refuse: false }).unwrap();
        // Mapping the second page into a one-record builder fails; both
        // the rejected loan and the first staged loan must return.
        let mut short_tables = [[0; 512]; 8];
        {
            let mut short = SpaceBuilder::<1>::new(&mut short_tables, 0x800000, kernel, &mut memory).unwrap();
            assert!(short.image_with(&image, &mut writer, with).is_err());
        }
        assert_eq!(memory.shared_reference_count(&header), Some(1));
        assert_eq!(memory.shared_reference_count(&code), Some(1));
        memory.release_shared(header).unwrap();
        memory.release_shared(code).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
    }
    #[test]
    fn dynamic_commit_rolls_back_failure_and_reclaims_only_owned_range_after_retirement() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let mut words = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap();
        builder
            .map(0x140000000, Protection::ExecuteRead, b"code", &mut writer)
            .unwrap();
        let mut space = builder.seal();
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: true },
                |edit| edit.zeroed(0x1000000000, 8192, Protection::ReadWrite, &mut writer)
            ),
            Err(SpaceError::Active)
        );
        assert_eq!(space.page_count(), 1);
        struct Fails {
            left: usize,
        }
        impl PageInitializer for Fails {
            fn initialize(&mut self, _: u64, _: &[u8]) -> Result<(), SpaceError> {
                if self.left == 0 {
                    return Err(SpaceError::Initialization);
                }
                self.left -= 1;
                Ok(())
            }
        }
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.zeroed(
                    0x1000000000,
                    8192,
                    Protection::ReadWrite,
                    &mut Fails { left: 1 }
                )
            ),
            Err(SpaceError::Initialization)
        );
        assert_eq!(space.page_count(), 1);
        assert_eq!(memory.statistics().allocated_pages, 1);
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.zeroed(0x1000000000, 8192, Protection::ReadWrite, &mut writer),
            )
            .unwrap();
        let committed = writer.initialized;
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.zeroed(0x1000000000, 8192, Protection::ReadWrite, &mut writer),
            )
            .unwrap();
        assert_eq!(
            writer.initialized, committed,
            "recommit retains existing bytes"
        );
        assert!(space.permits(0x1000000fff, 2, Access::Write));
        assert!(!space.permits(0x1000000000, 1, Access::Execute));
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.unmap_range(0x1000000000, 8192),
            )
            .unwrap();
        assert_eq!(space.page_count(), 1);
        assert!(!space.permits(0x1000000000, 1, Access::Read));
        assert!(space.permits(0x140000000, 1, Access::Execute));
        let data = [0x5au8; 8192];
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.read_only_data(0x1000000000, &data, &mut Fails { left: 1 })
            ),
            Err(SpaceError::Initialization)
        );
        assert_eq!(space.page_count(), 1);
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.read_only_data(0x1000000000, &data, &mut writer),
            )
            .unwrap();
        assert!(space.permits(0x1000000000, 8192, Access::Read));
        assert!(!space.permits(0x1000000000, 1, Access::Write));
        assert!(!space.permits(0x1000000000, 1, Access::Execute));
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.read_only_data(0x140000000, &data, &mut writer)
            ),
            Err(SpaceError::Initialization)
        );
        assert!(space.permits(0x140000000, 1, Access::Execute));
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.unmap_range(0x1000000000, 8192),
            )
            .unwrap();
        space
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(
            memory.statistics(),
            crate::memory::physical::Statistics {
                peak_allocated_pages: 3,
                ..before
            }
        );
    }
    impl RootRetirement for Cpu {
        fn retire(&mut self, root: u64) -> Result<(), SpaceError> {
            assert_eq!(root, 0x800000);
            if self.refuse {
                Err(SpaceError::Active)
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn section_views_share_exact_frames_and_retain_them_through_unmap() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let frame = memory.allocate().unwrap();
        let physical = frame.address();
        let frames = [Some(memory.share(frame).unwrap())];
        let mut first_words = [[0; 512]; 8];
        let mut second_words = [[0; 512]; 8];
        let mut first = SpaceBuilder::<4>::new(
            &mut first_words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let mut second = SpaceBuilder::<4>::new(
            &mut second_words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x1000000000;
        first
            .edit(
                &mut first_words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.map_shared_range(base, &frames, Protection::ReadWrite),
            )
            .unwrap();
        second
            .edit(
                &mut second_words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.map_shared_range(base + 65536, &frames, Protection::Read),
            )
            .unwrap();
        assert_eq!(first.translate(base, Access::Write), Some(physical));
        assert_eq!(second.translate(base + 65536, Access::Read), Some(physical));
        assert!(!second.permits(base + 65536, 1, Access::Write));
        assert_eq!(first.private_page_count(), 0);
        assert_eq!(first.page_count(), 1);
        assert_eq!(memory.statistics().allocated_pages, 1);
        assert_eq!(
            first.edit(
                &mut first_words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.map_shared_range(base, &frames, Protection::Read)
            ),
            Err(SpaceError::Initialization)
        );
        memory
            .release_shared(frames.into_iter().next().unwrap().unwrap())
            .unwrap();
        // Retiring the section handle cannot invalidate any outstanding view.
        first
            .edit(
                &mut first_words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.unmap_shared_range(base, 4096),
            )
            .unwrap();
        assert_eq!(memory.statistics().allocated_pages, 1);
        assert_eq!(second.translate(base + 65536, Access::Read), Some(physical));
        assert_eq!(first.translate(base, Access::Read), None);
        second
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        first
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn trim_preserves_private_copies_and_reclaims_only_the_final_shared_owner() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let a = memory.allocate().unwrap();
        let b = memory.allocate().unwrap();
        let mut frames = [
            Some(memory.share(a).unwrap()),
            Some(memory.share(b).unwrap()),
        ];
        let mut words = [[0; 512]; 8];
        let mut space = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x1000000000;
        let copy = base + 65536;
        let mut cpu = Cpu { refuse: false };
        struct ClonePage;
        impl PageInitializer for ClonePage {
            fn initialize(&mut self, _: u64, _: &[u8]) -> Result<(), SpaceError> {
                unreachable!()
            }
            fn copy_shared(&mut self, dest: u64, source: &SharedFrame) -> Result<(), SpaceError> {
                assert_ne!(dest, source.address());
                Ok(())
            }
        }
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.map_shared_range(base, &frames, Protection::ReadWrite)?;
                edit.map_shared_range(copy, &frames, Protection::WriteCopy)?;
                assert!(edit.materialize(copy, Access::Write, &mut ClonePage)?);
                Ok(())
            })
            .unwrap();
        let private = space.translate(copy, Access::Write).unwrap();
        let committed = memory.committed_pages();
        assert_eq!(space.page_count(), 4);
        assert_eq!(space.private_page_count(), 2);
        // A selective sweep may retire just one shared leaf without
        // touching the other shared page or either COW mapping.
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.trim_shared_range_if(base, 8192, |page| page == base + 4096)
            }),
            Ok(1)
        );
        assert!(space.is_section_pending(base + 4096));
        assert_eq!(
            space.translate(base, Access::Read),
            Some(frames[0].as_ref().unwrap().address())
        );
        assert_eq!(space.translate(copy, Access::Write), Some(private));
        assert_eq!(space.page_count(), 3);
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| edit
                .trim_shared_range(base, 8192)),
            Ok(1)
        );
        assert_eq!(space.page_count(), 2);
        assert_eq!(space.translate(copy, Access::Write), Some(private));
        let charge_a = memory
            .dematerialize_shared(frames[0].take().unwrap())
            .unwrap();
        let (_, still_shared) = memory
            .dematerialize_shared(frames[1].take().unwrap())
            .unwrap_err();
        frames[1] = Some(still_shared);
        assert_eq!(
            space.translate(copy + 4096, Access::Read),
            Some(frames[1].as_ref().unwrap().address())
        );
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| edit
                .trim_shared_range(copy, 8192)),
            Ok(1)
        );
        assert_eq!(space.page_count(), 1);
        assert_eq!(space.private_page_count(), 2);
        assert_eq!(space.translate(copy, Access::Write), Some(private));
        assert!(space.is_section_pending(copy + 4096));
        assert_eq!(
            space.protection_run(copy + 4096, copy + 8192),
            (Some(Protection::WriteCopy), copy + 8192)
        );
        let charge_b = memory
            .dematerialize_shared(frames[1].take().unwrap())
            .unwrap();
        assert_eq!(memory.statistics().free_pages, free - 1);
        assert_eq!(memory.committed_pages(), committed);
        let restored = memory.materialize_shared_commit(charge_a).unwrap();
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.attach_shared(base, &restored, Access::Write, &mut ClonePage)
            })
            .unwrap();
        assert_eq!(
            space.translate(base, Access::Write),
            Some(restored.address())
        );
        assert_eq!(space.translate(copy, Access::Write), Some(private));
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.unmap_shared_range(base, 8192)?;
                edit.unmap_shared_range(copy, 8192)
            })
            .unwrap();
        memory.release_shared(restored).unwrap();
        memory.release_shared_commit(charge_b).unwrap();
        space.retire(&mut memory, &mut cpu).unwrap();
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.pending_commit_pages(), 0);
    }

    #[test]
    fn pending_views_attach_shared_pages_only_on_access_and_retire_unused_charges() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let available = memory.shared_available();
        let charge = memory.reserve_shared_commit().unwrap();
        let unused = memory.reserve_shared_commit().unwrap();
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.commit_available(), free - 2);
        assert_eq!(memory.shared_available(), available - 2);
        let mut words = [[0; 512]; 8];
        let mut space = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x1000000000;
        let copy = base + 65536;
        let mut cpu = Cpu { refuse: false };
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.reserve_shared_range(base, 8192, Protection::Read)?;
                edit.reserve_shared_range(copy, 8192, Protection::WriteCopy)
            })
            .unwrap();
        assert_eq!(space.committed_page_count(), 4);
        assert_eq!(space.page_count(), 0);
        assert_eq!(space.private_page_count(), 2);
        assert_eq!(memory.pending_commit_pages(), 4);
        assert_eq!(
            space.protection_run(base, base + 8192),
            (Some(Protection::Read), base + 8192)
        );
        assert!(space.is_section_pending(base));
        assert!(!space.is_demand(base));
        assert!(space.permits(base, 1, Access::Read));
        assert!(!space.permits(base, 1, Access::Write));
        assert_eq!(space.translate(base, Access::Read), None);
        let frame = memory.materialize_shared_commit(charge).unwrap();
        assert_eq!(memory.pending_shared_pages(), 1);
        assert_eq!(memory.shared_available(), available - 2);
        assert_eq!(memory.statistics().free_pages, free - 1);
        let mut writer = Writer { initialized: 0 };
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                assert!(
                    edit.attach_shared(base, &frame, Access::Write, &mut writer)
                        .is_err()
                );
                edit.attach_shared(base, &frame, Access::Read, &mut writer)?;
                edit.attach_shared(copy, &frame, Access::Read, &mut writer)?;
                assert!(
                    edit.attach_shared(base, &frame, Access::Read, &mut writer)
                        .is_err()
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(space.translate(base, Access::Read), Some(frame.address()));
        assert_eq!(space.translate(copy, Access::Read), Some(frame.address()));
        assert_eq!(space.page_count(), 2);
        assert!(space.is_section_pending(copy + 4096));
        assert_eq!(space.private_page_count(), 2);
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.unmap_shared_range(base, 8192)?;
                edit.unmap_shared_range(copy, 8192)
            })
            .unwrap();
        assert_eq!(space.page_count(), 0);
        assert_eq!(space.committed_page_count(), 0);
        assert_eq!(memory.pending_commit_pages(), 1);
        memory.release_shared_commit(unused).unwrap();
        memory.release_shared(frame).unwrap();
        assert_eq!(memory.pending_shared_pages(), 0);
        assert_eq!(memory.pending_commit_pages(), 0);
        assert_eq!(memory.shared_available(), available);
        assert_eq!(memory.statistics().free_pages, free);
        space.retire(&mut memory, &mut cpu).unwrap();
    }

    #[test]
    fn copy_views_charge_all_pages_clone_once_and_restore_failed_copy() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let a = memory.allocate().unwrap();
        let b = memory.allocate().unwrap();
        let source = a.address();
        let frames = [
            Some(memory.share(a).unwrap()),
            Some(memory.share(b).unwrap()),
        ];
        let mut words = [[0; 512]; 8];
        let mut space = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x1000000000;
        let mut cpu = Cpu { refuse: false };
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.map_shared_range(base, &frames, Protection::WriteCopy)
            })
            .unwrap();
        assert_eq!(space.private_page_count(), 2);
        assert_eq!(space.page_count(), 2);
        assert_eq!(memory.pending_commit_pages(), 2);
        assert_eq!(memory.commit_available(), free - 4);
        assert_eq!(space.translate(base, Access::Read), Some(source));
        assert_eq!(space.translate(base, Access::Write), None);
        assert_eq!(
            space.access_needs_materialization(base, 1, Access::Read),
            Some(false)
        );
        assert_eq!(
            space.access_needs_materialization(base, 1, Access::Write),
            Some(true)
        );
        let mut fail = Writer { initialized: 0 };
        assert_eq!(
            space.edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| edit
                .materialize(base, Access::Write, &mut fail)),
            Err(SpaceError::Initialization)
        );
        assert_eq!(memory.pending_commit_pages(), 2);
        assert_eq!(memory.commit_available(), free - 4);
        assert_eq!(space.translate(base, Access::Read), Some(source));
        struct CopyWriter {
            source: u64,
            copies: usize,
        }
        impl PageInitializer for CopyWriter {
            fn initialize(&mut self, _: u64, _: &[u8]) -> Result<(), SpaceError> {
                panic!("COW must copy the source, not zero it");
            }
            fn copy_shared(
                &mut self,
                destination: u64,
                source: &SharedFrame,
            ) -> Result<(), SpaceError> {
                assert_ne!(destination, source.address());
                assert_eq!(source.address(), self.source);
                self.copies += 1;
                Ok(())
            }
        }
        let mut writer = CopyWriter { source, copies: 0 };
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                assert_eq!(edit.materialize(base, Access::Read, &mut writer), Ok(false));
                assert_eq!(edit.materialize(base, Access::Write, &mut writer), Ok(true));
                assert_eq!(
                    edit.materialize(base, Access::Write, &mut writer),
                    Ok(false)
                );
                assert!(edit.unmap(base).is_err());
                assert!(edit.protect_range(base, 4096, Protection::Read).is_err());
                Ok(())
            })
            .unwrap();
        assert_eq!(writer.copies, 1);
        assert_eq!(memory.pending_commit_pages(), 1);
        assert_eq!(memory.commit_available(), free - 4);
        assert_ne!(space.translate(base, Access::Write), Some(source));
        assert!(space.translate(base, Access::Write).is_some());
        assert_eq!(
            space.protection_run(base, base + 8192),
            (Some(Protection::ReadWrite), base + 4096)
        );
        assert_eq!(
            space.protection_run(base + 4096, base + 8192),
            (Some(Protection::WriteCopy), base + 8192)
        );
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.unmap_shared_range(base, 8192)
            })
            .unwrap();
        assert_eq!(space.private_page_count(), 0);
        assert_eq!(memory.pending_commit_pages(), 0);
        assert_eq!(memory.commit_available(), free - 2);
        let mut held = Vec::new();
        // Leave just one free charge; a two-page view must fail atomically.
        while memory.commit_available() > 1 {
            held.push(memory.reserve_commit().unwrap());
        }
        assert!(
            space
                .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| edit
                    .map_shared_range(base, &frames, Protection::WriteCopy))
                .is_err()
        );
        assert_eq!(space.committed_page_count(), 0);
        assert_eq!(memory.commit_available(), 1);
        for charge in held {
            memory.release_commit(charge).unwrap();
        }
        // Also exercise total address-space retirement with untouched charges.
        space
            .edit(&mut words, 0x800000, &mut memory, &mut cpu, |edit| {
                edit.map_shared_range(base, &frames, Protection::WriteCopy)
            })
            .unwrap();
        space.retire(&mut memory, &mut cpu).unwrap();
        for frame in frames.into_iter().flatten() {
            memory.release_shared(frame).unwrap();
        }
        assert_eq!(memory.pending_commit_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn demand_zero_charges_before_residence_and_rolls_back_failed_admission() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let free = memory.statistics().free_pages;
        let mut words = [[0; 512]; 4];
        let mut writer = Writer { initialized: 0 };
        let mut space = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap()
        .seal();
        let base = 0x10001ff000;
        // Crossing a 2MiB boundary requires another PT. Failed preflight must
        // not consume a charge or the intermediate table needed by a valid commit.
        assert!(
            space
                .edit(
                    &mut words,
                    0x800000,
                    &mut memory,
                    &mut Cpu { refuse: false },
                    |edit| edit.commit_zeroed(base, 8192, Protection::ReadWrite)
                )
                .is_err()
        );
        assert_eq!(space.committed_page_count(), 0);
        assert_eq!(memory.committed_pages(), 0);
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.commit_zeroed(base - 4096, 8192, Protection::ReadWrite),
            )
            .unwrap();
        assert_eq!(space.committed_page_count(), 2);
        assert_eq!(space.page_count(), 0);
        assert_eq!(space.private_page_count(), 2);
        assert_eq!(memory.commit_available(), free - 2);
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(memory.pending_commit_pages(), 2);
        assert!(space.permits(base - 4096, 8192, Access::Write));
        assert_eq!(space.translate(base, Access::Read), None);
        assert_eq!(
            space.protection_run(base - 4096, base + 4096),
            (Some(Protection::ReadWrite), base + 4096)
        );
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.protect_range(base, 4096, Protection::NoAccess),
            )
            .unwrap();
        assert!(!space.permits(base, 1, Access::Read));
        assert!(space.is_demand(base));
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.materialize(base, Access::Read, &mut writer)
            ),
            Err(SpaceError::Initialization)
        );
        struct Refuse;
        impl PageInitializer for Refuse {
            fn initialize(&mut self, _: u64, _: &[u8]) -> Result<(), SpaceError> {
                Err(SpaceError::Initialization)
            }
        }
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.materialize(base - 4096, Access::Write, &mut Refuse)
            ),
            Err(SpaceError::Initialization)
        );
        assert_eq!(memory.pending_commit_pages(), 2);
        assert_eq!(memory.statistics().free_pages, free);
        assert_eq!(space.page_count(), 0);
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.materialize(base - 4096, Access::Write, &mut writer)
            ),
            Ok(true)
        );
        assert_eq!(writer.initialized, 1);
        assert_eq!(memory.pending_commit_pages(), 1);
        assert_eq!(memory.statistics().allocated_pages, 1);
        assert_eq!(memory.committed_pages(), 2);
        assert_eq!(space.page_count(), 1);
        let frame = space.translate(base - 4096, Access::Read).unwrap();
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.commit_zeroed(base - 4096, 8192, Protection::Read),
            )
            .unwrap();
        assert_eq!(space.translate(base - 4096, Access::Read), Some(frame));
        assert_eq!(space.page_count(), 1);
        assert_eq!(memory.committed_pages(), 2);
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.unmap_range(base, 4096),
            )
            .unwrap();
        assert_eq!(memory.pending_commit_pages(), 0);
        assert_eq!(memory.commit_available(), free - 1);
        space
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(memory.committed_pages(), 0);
        assert_eq!(memory.statistics().free_pages, free);
    }

    #[test]
    fn protection_is_atomic_and_noaccess_retains_commitment() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let mut words = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap();
        let base = 0x1000000000;
        builder
            .map(base, Protection::ReadWrite, &[], &mut writer)
            .unwrap();
        let mut space = builder.seal();
        let frame = space.translate(base, Access::Write).unwrap();
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.protect_range(base, 8192, Protection::Read)
            ),
            Err(SpaceError::NotCommitted)
        );
        assert_eq!(space.translate(base, Access::Write), Some(frame));
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: true },
                |edit| edit.protect_range(base, 4096, Protection::NoAccess)
            ),
            Err(SpaceError::Active)
        );
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.protect_range(base, 4096, Protection::NoAccess)
            ),
            Ok(Protection::ReadWrite)
        );
        for access in [Access::Read, Access::Write, Access::Execute] {
            assert!(!space.permits(base, 1, access));
        }
        assert_eq!(space.page_count(), 1);
        assert_eq!(
            space.protection_run(base, base + 8192),
            (Some(Protection::NoAccess), base + 4096)
        );
        assert_eq!(
            space.protection_run(base + 4096, base + 8192),
            (None, base + 8192)
        );
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.zeroed(base, 8192, Protection::ReadWrite, &mut writer),
            )
            .unwrap();
        assert_eq!(writer.initialized, 2);
        assert_eq!(space.translate(base, Access::Write), Some(frame));
        assert_eq!(
            space.protection_run(base, base + 8192),
            (Some(Protection::ReadWrite), base + 8192)
        );
        space
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(memory.statistics().allocated_pages, 0);
    }
    #[test]
    fn code_permissions_and_retirement_gate_preserve_owned_frames() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let mut tables = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<8>::new(
            &mut tables,
            0x800000,
            TEST_KERNEL,
            &mut memory,
        )
        .unwrap();
        builder
            .map(0x140000000, Protection::ExecuteRead, b"code", &mut writer)
            .unwrap();
        builder
            .map(0x700000000, Protection::ReadWrite, &[], &mut writer)
            .unwrap();
        let space = builder.seal();
        assert_eq!(writer.initialized, 2);
        assert!(space.permits(0x140000000, 4096, Access::Execute));
        assert!(!space.permits(0x140000000, 1, Access::Write));
        assert!(!space.permits(0x140000fff, 2, Access::Read));
        let (_, space) = space
            .retire(&mut memory, &mut Cpu { refuse: true })
            .unwrap_err();
        assert_eq!(memory.statistics().allocated_pages, 2);
        space
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(
            memory.statistics(),
            crate::memory::physical::Statistics {
                peak_allocated_pages: 2,
                ..before
            }
        );
    }
    #[test]
    fn dropping_a_failed_detached_build_returns_every_staged_page() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let mut tables = [[0; 512]; 4];
        let mut writer = Writer { initialized: 0 };
        {
            let mut builder = SpaceBuilder::<8>::new(
                &mut tables,
                0x800000,
                TEST_KERNEL,
                &mut memory,
            )
            .unwrap();
            builder
                .map(0x140000000, Protection::Read, b"data", &mut writer)
                .unwrap();
            assert!(
                builder
                    .map(0x700000000, Protection::Read, &[], &mut writer)
                    .is_err()
            );
        }
        assert_eq!(
            memory.statistics(),
            crate::memory::physical::Statistics {
                peak_allocated_pages: 2,
                ..before
            }
        );
    }
}
