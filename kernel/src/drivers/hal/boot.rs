//! Device mappings that the boot processor makes before the others start.
use super::{LIMIT, MmioMapping};
use deados_bootinfo::BootInfo;
use deados_kernel::{
    drivers::resources::{Extent, HighMmio},
    memory::Range,
};

const HUGE: u64 = 1 << 21;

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
        // SAFETY: the permanent mapping made above.
        Ok(unsafe { MmioMapping::new(extent, pages, virtual_start) })
    }
    /// Admit a firmware-assigned memory BAR using the driver's documented
    /// extent. No sizing write or resource relocation is performed.
    pub(crate) unsafe fn map_bar(
        &mut self,
        boot: &BootInfo<'_>,
        bar: crate::drivers::pci::Bar,
        bytes: u64,
    ) -> Result<MmioMapping, &'static str> {
        let crate::drivers::pci::Bar::Memory { base, .. } = bar else {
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
    inventory: &crate::drivers::pci::Inventory,
) -> Result<MmioMapping, &'static str> {
    use crate::drivers::pci::Bar;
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
        crate::drivers::serial::Serial::emergency(),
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
        crate::drivers::serial::Serial::emergency(),
        "deados: HAL high MMIO retained through desktop shutdown"
    );
    Ok(())
}
