//! Boot-owned translated MMIO and pinned coherent DMA resources.
//! Devices below 4 GiB use the kernel window; higher devices use a permanent
//! kernel aperture. Both are shared by every root.
mod pages;
pub(crate) use pages::Pages;
use core::{
    marker::PhantomData,
    mem::{align_of, size_of},
};
use deados_bootinfo::BootInfo;
use deados_kernel::{
    drivers::resources::{Extent, HighMmio},
    memory::{FrameRun, PhysicalMemory, Range},
};

const LIMIT: u64 = 1 << 32;
const HUGE: u64 = 1 << 21;
const PAGE: usize = 4096;

/// Permanent pre-SMP mapping. Register access is checked against the exact
/// device extent, not the surrounding huge-page mapping.
pub(crate) struct MmioMapping {
    extent: Extent,
    pages: Extent,
    virtual_start: u64,
}
impl MmioMapping {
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

pub(crate) struct BootMmio {
    retained: [Range; 2],
    claimed: [Option<Extent>; 64],
    high_used: u64,
}
impl BootMmio {
    pub(crate) fn new(retained: [Range; 2]) -> Self {
        Self {
            retained,
            claimed: [None; 64],
            high_used: 0,
        }
    }

    /// Only the boot lane maps MMIO, before APs or user page roots exist.
    /// Unknown BARs never grant an extent merely by appearing in config space.
    pub(crate) unsafe fn map(
        &mut self,
        boot: &BootInfo<'_>,
        start: u64,
        bytes: u64,
    ) -> Result<MmioMapping, &'static str> {
        let extent = Extent::new(start, bytes).ok_or("MMIO extent")?;
        let physical_limit = crate::arch::mmio::physical_limit();
        let pages = extent
            .rounded(HUGE, physical_limit)
            .ok_or("MMIO address limit")?;
        if pages.start < LIMIT && pages.end > LIMIT {
            return Err("MMIO crosses the kernel window limit");
        }
        if boot
            .regions()
            .any(|r| matches!(r.kind, 1 | 3 | 4 | 5) && r.overlaps(pages.start, pages.end))
            || boot
                .modules()
                .any(|m| m.start < pages.end && pages.start < m.end)
            || self
                .retained
                .iter()
                .any(|r| r.start < pages.end && pages.start < r.end)
            || self.claimed.iter().flatten().any(|r| extent.overlaps(*r))
        {
            return Err("MMIO overlaps owned memory");
        }
        let entry = self
            .claimed
            .iter_mut()
            .find(|slot| slot.is_none())
            .ok_or("MMIO capacity")?;
        // SAFETY: rounded span has no ordinary RAM/boot residents, and
        // tables are exclusively owned by the pre-SMP caller.
        let virtual_start = if pages.end <= LIMIT {
            unsafe { crate::arch::map_mmio(start, extent.end) };
            crate::arch::physical::window::<u8>(start) as u64
        } else {
            let plan = HighMmio::plan(extent, self.high_used, physical_limit)
                .ok_or("high MMIO aperture")?;
            unsafe { crate::arch::mmio::install(plan) }?;
            self.high_used = plan.next;
            plan.virtual_start
        };
        *entry = Some(extent);
        Ok(MmioMapping {
            extent,
            pages,
            virtual_start,
        })
    }
    /// Admit a firmware-assigned memory BAR using the driver's documented
    /// extent. No sizing write or resource relocation is performed.
    pub(crate) unsafe fn map_bar(
        &mut self,
        boot: &BootInfo<'_>,
        bar: super::pci::Bar,
        bytes: u64,
    ) -> Result<MmioMapping, &'static str> {
        let super::pci::Bar::Memory { base, .. } = bar else {
            return Err("not a memory BAR");
        };
        unsafe { self.map(boot, base, bytes) }
    }
}

/// Explicit, disposable QEMU verification. The host fixture provides
/// a 4 MiB ivshmem-plain BAR2 with two known words around a huge-page
/// boundary. No normal boot accesses or enables this unbound device.
pub(crate) fn verify_high_mmio(
    boot: &BootInfo<'_>,
    mapper: &mut BootMmio,
    inventory: &super::pci::Inventory,
) -> Result<MmioMapping, &'static str> {
    use super::pci::Bar;
    use core::fmt::Write;
    let record = inventory
        .records()
        .find(|p| p.vendor == 0x1af4 && p.device_id == 0x1110 && p.revision == 1)
        .ok_or("high MMIO verification device")?;
    let bar = record.bars[2].ok_or("fixture BAR2")?;
    if !matches!(bar, Bar::Memory { base, wide: true, .. } if base >= 1 << 32)
        || inventory.function(record).command() & 2 == 0
    {
        return Err("fixture not a decoded high memory BAR");
    }
    const BYTES: u64 = 4 << 20;
    let mapping = unsafe { mapper.map_bar(boot, bar, BYTES) }?;
    // Admission rejects claimed intervals and impossible physical addresses
    // without changing the existing live mapping.
    if unsafe { mapper.map_bar(boot, bar, BYTES) }.is_ok()
        || unsafe { mapper.map(boot, crate::arch::mmio::physical_limit(), 4096) }.is_ok()
        || boot
            .regions()
            .find(|r| r.usable() && r.length >= 4096)
            .is_some_and(|r| unsafe { mapper.map(boot, r.base, 4096) }.is_ok())
    {
        return Err("high MMIO verification admitted conflicting range");
    }
    // Read host-provided sentinels before any write; the explicit verification
    // mode admits only this test backing, never an arbitrary device.
    if unsafe { mapping.read32(0) } != Some(0x4d4d494f)
        || unsafe { mapping.read32((2 << 20) + 0x100) } != Some(0x48494748)
        || unsafe { mapping.read32(BYTES - 4) } != Some(0x454e4421)
        || mapping.register_address(BYTES, 4).is_some()
        || mapping.register_address(1, 4).is_some()
    {
        return Err("high MMIO verification read/bounds");
    }
    unsafe { mapping.write32((2 << 20) + 0x104, 0xdecafbad) }
        .ok_or("high MMIO verification write")?;
    if unsafe { mapping.read32((2 << 20) + 0x104) } != Some(0xdecafbad) {
        return Err("high MMIO verification readback");
    }
    let _ = writeln!(
        super::serial::Serial::emergency(),
        "deados: HAL high MMIO verification passed physical={:#x} virtual={:#x} bytes={:#x}",
        mapping.pages().start,
        mapping.virtual_start(),
        BYTES
    );
    Ok(mapping)
}

/// The test loan deliberately survives AP startup, user process execution
/// and retirement. Recheck it on the stopped BSP before firmware handoff.
pub(crate) fn verify_retained_mmio(mapping: MmioMapping) -> Result<(), &'static str> {
    use core::fmt::Write;
    let at = (2 << 20) + 0x104;
    if unsafe { mapping.read32(at) } != Some(0xdecafbad) {
        return Err("retained high MMIO readback");
    }
    unsafe { mapping.write32(at + 4, 0xfacecafe) }.ok_or("retained high MMIO write")?;
    if unsafe { mapping.read32(at + 4) } != Some(0xfacecafe) {
        return Err("retained high MMIO writeback");
    }
    let _ = writeln!(
        super::serial::Serial::emergency(),
        "deados: HAL high MMIO retained through desktop shutdown"
    );
    Ok(())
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
