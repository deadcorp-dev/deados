//! Physical pages and address-space policy have one memory-subsystem owner.
mod physical;
mod regions;
mod space;
pub use physical::{Error, Frame, PhysicalMemory, Range, SharedFrame, Statistics};
pub use regions::{Region, RegionError, RegionKind, Regions};
pub use space::{
    Access, AddressSpace, PageInitializer, RootRetirement, SpaceBuilder, SpaceEditor, SpaceError,
};

pub use deados_paging::Protection;
