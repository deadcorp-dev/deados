//! Exclusive guest RAM loans for graphics resources and queue storage.
use crate::arch::physical;
use deados_kernel::{
    graphics::memory::{Pool, gpu},
    memory::{FrameRun, PhysicalMemory},
};

pub(crate) struct Pages(FrameRun);

impl gpu::Backing for Pages {
    fn physical(&self) -> u64 {
        self.0.address()
    }
}

impl AsRef<[u8]> for Pages {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: this loan owns every page, below the direct-window limit.
        unsafe {
            core::slice::from_raw_parts(
                physical::window::<u8>(self.0.address()),
                self.0.pages() * 4096,
            )
        }
    }
}
impl AsMut<[u8]> for Pages {
    fn as_mut(&mut self) -> &mut [u8] {
        // SAFETY: there are no device or userspace aliases of the run.
        unsafe {
            core::slice::from_raw_parts_mut(
                physical::window::<u8>(self.0.address()),
                self.0.pages() * 4096,
            )
        }
    }
}
impl Pool<Pages> for PhysicalMemory<'_> {
    fn reserve(&mut self, pages: usize) -> Option<Pages> {
        let run = self.allocate_run(pages).ok()?;
        if run
            .address()
            .checked_add(run.pages() as u64 * 4096)
            .is_none_or(|end| end > deados_kernel::memory::MANAGED_BYTES)
        {
            self.release_run(run)
                .expect("unpublished graphics allocation");
            return None;
        }
        // Initialize raw storage before lending out even a shared byte slice.
        unsafe {
            core::ptr::write_bytes(physical::window::<u8>(run.address()), 0, pages * 4096);
        }
        Some(Pages(run))
    }
    fn release(&mut self, pages: Pages) {
        self.release_run(pages.0)
            .expect("exclusive graphics allocation");
    }
}
