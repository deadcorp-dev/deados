//! Physical memory as the kernel sees it. The names are those of AMD64's
//! adapter, because pages.rs and the drivers use both.
pub(crate) use super::super::pages::{Physical, mapping_metadata, read_user, table_io, write_user};
use super::{hart, paging::WINDOW};
use deados_kernel::memory::{MANAGED_BYTES, PAGE_BYTES, RootRetirement, SharedFrame, SpaceError};

/// Page zero is never used.
pub(crate) const LOWEST: u64 = PAGE_BYTES;

/// The kernel's address for physical memory.
pub(crate) fn window<T>(physical: u64) -> *mut T {
    assert!(
        physical < MANAGED_BYTES,
        "physical address outside the window"
    );
    (WINDOW + physical) as *mut T
}

pub(in crate::arch) fn shared_alias(frame: &SharedFrame, offset: usize, bytes: usize) -> u64 {
    assert!(offset.checked_add(bytes).is_some_and(|end| end <= 4096));
    window::<u8>(frame.address() + offset as u64) as u64
}

impl RootRetirement for Physical {
    fn retire(&mut self, root: u64) -> Result<(), SpaceError> {
        hart::evict(root);
        Ok(())
    }
}
