//! Physical pages and address-space policy have one memory-subsystem owner.
mod physical;
mod regions;
mod space;
pub use physical::{Error, Frame, SharedFrame, PhysicalMemory, Range, Statistics};
pub use regions::{Region, RegionError, Regions};
pub use space::{
    Access, AddressSpace, PageInitializer, RootRetirement, SpaceBuilder, SpaceEditor, SpaceError,
};

pub use deados_paging::Protection;
