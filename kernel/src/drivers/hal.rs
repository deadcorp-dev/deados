//! Boot-owned translated MMIO and pinned coherent DMA resources.
//! Devices below 4 GiB use the kernel window; higher devices use a permanent
//! kernel aperture. Both are shared by every root.
#[cfg(target_arch = "x86_64")]
mod boot;
mod pages;
#[cfg(target_arch = "x86_64")]
pub(crate) use boot::{BootMmio, verify_high_mmio, verify_retained_mmio};
use core::{
    marker::PhantomData,
    mem::{align_of, size_of},
};
use deados_kernel::{
    drivers::resources::Extent,
    memory::{FrameRun, PhysicalMemory},
};
pub(crate) use pages::Pages;

const LIMIT: u64 = 1 << 32;
const PAGE: usize = 4096;

/// Permanent pre-SMP mapping. Register access is checked against the exact
/// device extent, not the surrounding huge-page mapping.
pub(crate) struct MmioMapping {
    extent: Extent,
    pages: Extent,
    virtual_start: u64,
}
impl MmioMapping {
    /// SAFETY: `virtual_start` maps the extent's first byte, and the mapping
    /// of `pages` is permanent and shared by every root.
    pub(crate) unsafe fn new(extent: Extent, pages: Extent, virtual_start: u64) -> Self {
        Self {
            extent,
            pages,
            virtual_start,
        }
    }
    pub(crate) fn extent(&self) -> Extent {
        self.extent
    }
    pub(crate) fn pages(&self) -> Extent {
        self.pages
    }
    pub(crate) fn register_address(&self, offset: u64, width: u64) -> Option<u64> {
        self.extent.register(offset, width)?;
        self.virtual_start.checked_add(offset)
    }
    pub(crate) fn virtual_start(&self) -> u64 {
        self.virtual_start
    }
    /// SAFETY: the caller owns this register, its access width and side effects,
    /// and uses the active boot root for high-half mappings.
    pub(crate) unsafe fn read32(&self, offset: u64) -> Option<u32> {
        let address = self.register_address(offset, 4)?;
        Some(unsafe { (address as *const u32).read_volatile() })
    }
    /// SAFETY: the caller owns this register and the device accepts the value.
    pub(crate) unsafe fn write32(&self, offset: u64, value: u32) -> Option<()> {
        let address = self.register_address(offset, 4)?;
        unsafe { (address as *mut u32).write_volatile(value) };
        Some(())
    }
}

/// A driver receives an exclusive typed buffer: a CPU pointer through the
/// kernel window and the separate bus address a device must be given. The
/// pool retains the non-copyable physical allocation. A failed reset cannot
/// recycle DMA-active RAM. The pool is deliberately pinned until terminal
/// firmware handoff.
pub(crate) struct DmaBuffer<T> {
    address: u64,
    _layout: PhantomData<T>,
}
impl<T> DmaBuffer<T> {
    pub(crate) fn as_ptr(&self) -> *mut T {
        crate::arch::physical::window(self.address)
    }
    pub(crate) fn bus_address(&self) -> u64 {
        self.address
    }
    /// Bus address of a CPU pointer inside this buffer.
    pub(crate) fn bus_address_of<U>(&self, pointer: *const U) -> u64 {
        let offset = (pointer as u64)
            .checked_sub(self.as_ptr() as u64)
            .filter(|offset| offset + size_of::<U>() as u64 <= size_of::<T>() as u64)
            .expect("pointer outside its DMA buffer");
        self.address + offset
    }
}
pub(crate) struct DmaPool {
    runs: [Option<FrameRun>; 32],
}
impl DmaPool {
    pub(crate) const fn new() -> Self {
        Self {
            runs: [const { None }; 32],
        }
    }
    pub(crate) fn allocate<T>(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        address_bits: u8,
    ) -> Result<DmaBuffer<T>, &'static str> {
        if size_of::<T>() == 0 || align_of::<T>() > PAGE || !(1..=64).contains(&address_bits) {
            return Err("DMA geometry");
        }
        let slot = self
            .runs
            .iter_mut()
            .find(|r| r.is_none())
            .ok_or("DMA slots")?;
        let run = memory
            .allocate_run32(size_of::<T>().div_ceil(PAGE))
            .map_err(|_| "DMA RAM")?;
        let extent =
            Extent::new(run.address(), (run.pages() * PAGE) as u64).expect("allocator extent");
        if !extent.dma_fits(PAGE as u64, address_bits) || extent.end > LIMIT {
            memory.release_run(run).expect("unpublished DMA");
            return Err("DMA address limit");
        }
        let address = run.address();
        // The new contiguous RAM is not mapped into userspace and has not
        // been published to a device. Drivers access only through raw pointers.
        unsafe {
            core::ptr::write_bytes(
                crate::arch::physical::window::<u8>(address),
                0,
                run.pages() * PAGE,
            )
        };
        *slot = Some(run);
        Ok(DmaBuffer {
            address,
            _layout: PhantomData,
        })
    }
    pub(crate) fn pages(&self) -> usize {
        self.runs.iter().flatten().map(FrameRun::pages).sum()
    }
}
