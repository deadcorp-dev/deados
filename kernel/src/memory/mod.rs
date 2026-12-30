//! Physical pages and address-space policy have one memory-subsystem owner.
mod fault;
pub mod pagefile;
mod physical;
mod frame_list;
mod pressure;
mod read_ahead;
mod regions;
mod space;
pub use fault::PageCause;
pub use frame_list::{FRAMES_PER_LIST_PAGE, FrameList, FrameListPage, ListAllocation, ListSource};
pub use physical::{
    Error, Frame, FrameRun, MANAGED_BYTES, PAGE_BYTES, PagingSlot, PhysicalMemory, Range, SharedCommitment, SharedFrame, Statistics,
};
pub use pressure::{CachePressure, ImagePressure, PrivatePressure};
pub use read_ahead::{Direction, PAGE_IN_BATCH, ReadAhead, StoredRun, ZERO_FILL_BATCH, speculative_budget};
pub use regions::{Region, RegionError, RegionKind, Regions};
pub use space::{
    Access, AddressSpace, MAX_DYNAMIC_BYTES, ImagePatchStorage, MappingDemand, MetadataAllocation, MetadataPage, MetadataSource, PageInitializer,
    PageIo, PageRead, PrivateVictim, RootRetirement, SpaceBuilder, SpaceEditor, SpaceError,
};

pub use deados_paging::{KernelLinks, Protection, TableIo, UserLayout};
