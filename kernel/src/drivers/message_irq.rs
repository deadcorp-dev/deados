//! Single-vector PCI MSI and MSI-X owners. Configuration is programmed
//! only for a driver that explicitly claims its masked device source.
//! No interrupt-remapping or x2APIC destination format is invented.
use super::{
    hal::MmioMapping,
    pci::{Bar, Function, Record},
};
use crate::arch::apic_irq::{Fabric, Vector};
use deados_kernel::drivers::interrupt::{MAX_MSIX_ENTRIES, MsiLayout, MsixLayout};

const INTX_DISABLE: u16 = 1 << 10;
const MSI_ENABLE: u16 = 1;
const MSIX_ENABLE: u16 = 1 << 15;
const MSIX_MASK: u16 = 1 << 14;

fn controls(pci: Function, record: Record) -> Result<(), &'static str> {
    if record.capabilities.malformed {
        return Err("malformed PCI capabilities");
    }
    if pci.command() & 4 == 0 {
        return Err("PCI bus mastering not admitted");
    }
    for (capability, mask, id) in [
        (record.capabilities.msi, MSI_ENABLE, 5),
        (record.capabilities.msix, MSIX_ENABLE, 0x11),
    ] {
        if let Some(cap) = capability {
            if pci.read16(u16::from(cap)).ok_or("PCI message capability")? as u8 != id {
                return Err("stale PCI capability");
            }
            if pci
                .read16(u16::from(cap) + 2)
                .ok_or("PCI message control")?
                & mask
                != 0
            {
                return Err("PCI message mode already enabled");
            }
        }
    }
    Ok(())
}
fn word(pci: Function, at: u16) -> u16 {
    pci.read16(at).expect("validated PCI message register")
}
unsafe fn put_word(pci: Function, at: u16, value: u16) {
    unsafe {
        pci.write16(at, value)
            .expect("validated PCI message register")
    };
}
unsafe fn put_dword(pci: Function, at: u16, value: u32) {
    unsafe {
        pci.write32(at, value)
            .expect("validated PCI message register")
    };
}

#[must_use = "mask the device source and retire MSI"]
pub(crate) struct Msi {
    pci: Function,
    layout: MsiLayout,
    original_control: u16,
    original_command: u16,
    original_lo: u32,
    original_hi: Option<u32>,
    original_data: u16,
    original_mask: Option<u32>,
    vector: Vector,
}
impl Msi {
    /// SAFETY: caller owns and has cleared/masked the device's interrupt
    /// causes. Only the stopped BSP touches its configuration.
    pub(crate) unsafe fn bind(
        fabric: &mut Fabric,
        pci: Function,
        record: Record,
    ) -> Result<Self, &'static str> {
        controls(pci, record)?;
        let cap = record.capabilities.msi.ok_or("MSI absent")?;
        let control = word(pci, u16::from(cap) + 2);
        let layout = MsiLayout::new(cap, control).ok_or("MSI geometry")?;
        let vector = fabric.vector().ok_or("interrupt vectors exhausted")?;
        let this = Self {
            pci,
            layout,
            original_control: control,
            original_command: pci.command(),
            original_lo: pci.read(layout.address_lo),
            original_hi: layout.address_hi.map(|at| pci.read(at)),
            original_data: word(pci, layout.data),
            original_mask: layout.mask.map(|at| pci.read(at)),
            vector,
        };
        let message = this.vector.message();
        unsafe {
            // Disable all old mode/multiple-message state while programming.
            put_word(
                pci,
                layout.control,
                MsiLayout::single_control(control, false),
            );
            if let (Some(at), Some(mask)) = (layout.mask, this.original_mask) {
                put_dword(pci, at, mask | 1);
            }
            pci.set_command(this.original_command | INTX_DISABLE);
            put_dword(pci, layout.address_lo, message.address);
            if let Some(at) = layout.address_hi {
                put_dword(pci, at, 0);
            }
            put_word(pci, layout.data, message.data);
            put_word(
                pci,
                layout.control,
                MsiLayout::single_control(control, true),
            );
            if let (Some(at), Some(mask)) = (layout.mask, this.original_mask) {
                put_dword(pci, at, mask & !1);
            }
        }
        let good = word(pci, layout.control) & 0x71 == 1
            && pci.read(layout.address_lo) == message.address
            && layout.address_hi.is_none_or(|at| pci.read(at) == 0)
            && word(pci, layout.data) == message.data
            && layout.mask.is_none_or(|at| pci.read(at) & 1 == 0);
        if !good {
            let _ = unsafe { this.retire() };
            return Err("MSI programming readback");
        }
        Ok(this)
    }
    pub(crate) fn number(&self) -> u8 {
        self.vector.number()
    }
    pub(crate) fn wait(&self) -> bool {
        self.vector.wait()
    }
    /// SAFETY: device source stopped/acknowledged, BSP stopped.
    pub(crate) unsafe fn retire(self) -> Result<(), &'static str> {
        let pci = self.pci;
        let l = self.layout;
        unsafe {
            if let (Some(at), Some(mask)) = (l.mask, self.original_mask) {
                put_dword(pci, at, mask | 1);
            }
            put_word(
                pci,
                l.control,
                MsiLayout::single_control(self.original_control, false),
            );
        }
        let disabled = word(pci, l.control) & MSI_ENABLE == 0;
        if disabled {
            unsafe {
                put_dword(pci, l.address_lo, self.original_lo);
                if let (Some(at), Some(value)) = (l.address_hi, self.original_hi) {
                    put_dword(pci, at, value);
                }
                put_word(pci, l.data, self.original_data);
                if let (Some(at), Some(value)) = (l.mask, self.original_mask) {
                    put_dword(pci, at, value);
                }
                put_word(pci, l.control, self.original_control);
                pci.set_command(self.original_command);
            }
        }
        self.vector.retire();
        if disabled
            && word(pci, l.control) == self.original_control
            && pci.command() == self.original_command
            && pci.read(l.address_lo) == self.original_lo
            && l.address_hi.map(|at| pci.read(at)) == self.original_hi
            && word(pci, l.data) == self.original_data
            && l.mask.map(|at| pci.read(at)) == self.original_mask
        {
            Ok(())
        } else {
            Err("MSI retirement")
        }
    }
}

/// Map the BARs using documented driver-assigned extents before admission.
/// The full table and PBA must fit those exact physical BARs.
pub(crate) fn msix_layout(pci: Function, record: Record) -> Result<MsixLayout, &'static str> {
    let cap = record.capabilities.msix.ok_or("MSI-X absent")?;
    if record.capabilities.malformed
        || cap < 0x40
        || cap > 0xf4
        || cap & 3 != 0
        || pci.read16(u16::from(cap)).ok_or("MSI-X capability")? as u8 != 0x11
    {
        return Err("MSI-X capability");
    }
    MsixLayout::new(
        cap,
        word(pci, u16::from(cap) + 2),
        pci.read(u16::from(cap) + 4),
        pci.read(u16::from(cap) + 8),
    )
    .ok_or("MSI-X geometry")
}
fn mapping_matches(mapping: &MmioMapping, record: Record, bar: u8) -> bool {
    matches!(record.bars[usize::from(bar)], Some(Bar::Memory{base,..}) if base == mapping.extent().start)
}

#[must_use = "mask the device source and retire MSI-X"]
pub(crate) struct Msix {
    pci: Function,
    layout: MsixLayout,
    original_control: u16,
    original_command: u16,
    table: MmioMapping,
    pba: Option<MmioMapping>,
    entry: u16,
    original_words: [u32; 3],
    original_masks: [u32; MAX_MSIX_ENTRIES as usize],
    vector: Vector,
}
impl Msix {
    fn table_read(&self, at: u64) -> u32 {
        unsafe { self.table.read32(at).expect("MSI-X mapped table") }
    }
    fn table_write(&self, at: u64, value: u32) {
        unsafe { self.table.write32(at, value).expect("MSI-X mapped table") };
    }

    /// SAFETY: caller owns the quiesced device and the translated MMIO BAR
    /// mappings; all selector/data accesses are on the stopped BSP.
    pub(crate) unsafe fn bind(
        fabric: &mut Fabric,
        pci: Function,
        record: Record,
        table: MmioMapping,
        pba: Option<MmioMapping>,
        entry: u16,
    ) -> Result<Self, &'static str> {
        controls(pci, record)?;
        let layout = msix_layout(pci, record)?;
        let pending_map = pba.as_ref().unwrap_or(&table);
        if (layout.table_bar == layout.pba_bar) != pba.is_none()
            || !mapping_matches(&table, record, layout.table_bar)
            || !mapping_matches(pending_map, record, layout.pba_bar)
            || !layout.fits(
                table.extent().end - table.extent().start,
                pending_map.extent().end - pending_map.extent().start,
            )
        {
            return Err("MSI-X unassigned table/PBA");
        }
        let at = layout.entry(entry).ok_or("MSI-X entry")?;
        let (pending, bit) = layout.pending(entry).unwrap();
        if unsafe { pending_map.read32(pending).unwrap() } & bit != 0 {
            return Err("MSI-X stale pending source");
        }
        let vector = fabric.vector().ok_or("interrupt vectors exhausted")?;
        let message = vector.message();
        let original_control = word(pci, layout.control);
        let original_command = pci.command();
        let mut original_masks = [0; MAX_MSIX_ENTRIES as usize];
        // Function mask before enabling; every vector other than the
        // selected entry stays masked throughout independent ownership.
        unsafe { put_word(pci, layout.control, original_control | MSIX_MASK) };
        for i in 0..layout.entries {
            let offset = layout.entry(i).unwrap() + 12;
            let old = unsafe { table.read32(offset).unwrap() };
            original_masks[i as usize] = old;
            unsafe { table.write32(offset, old | 1).unwrap() };
        }
        let original_words =
            core::array::from_fn(|i| unsafe { table.read32(at + 4 * i as u64).unwrap() });
        let this = Self {
            pci,
            layout,
            original_control,
            original_command,
            table,
            pba,
            entry,
            original_words,
            original_masks,
            vector,
        };
        this.table_write(at, message.address);
        this.table_write(at + 4, 0);
        this.table_write(at + 8, u32::from(message.data));
        pci.set_command(original_command | INTX_DISABLE);
        unsafe {
            put_word(
                pci,
                layout.control,
                original_control | MSIX_MASK | MSIX_ENABLE,
            )
        };
        if word(pci, layout.control) & (MSIX_ENABLE | MSIX_MASK) != MSIX_ENABLE | MSIX_MASK
            || this.table_read(at) != message.address
            || this.table_read(at + 4) != 0
            || this.table_read(at + 8) != u32::from(message.data)
            || (0..layout.entries).any(|i| this.table_read(layout.entry(i).unwrap() + 12) & 1 == 0)
        {
            let _ = unsafe { this.retire() };
            return Err("MSI-X programming readback");
        }
        Ok(this)
    }
    pub(crate) fn number(&self) -> u8 {
        self.vector.number()
    }
    pub(crate) fn wait(&self) -> bool {
        self.vector.wait()
    }
    pub(crate) fn take(&self) -> bool {
        self.vector.take()
    }
    pub(crate) fn pending(&self) -> bool {
        let (offset, bit) = self.layout.pending(self.entry).unwrap();
        unsafe {
            self.pba
                .as_ref()
                .unwrap_or(&self.table)
                .read32(offset)
                .unwrap()
                & bit
                != 0
        }
    }
    /// SAFETY: driver has configured its source to use exactly the selected
    /// table index. No other vector is unmasked.
    pub(crate) unsafe fn arm(&self) -> Result<(), &'static str> {
        let at = self.layout.entry(self.entry).unwrap() + 12;
        self.table_write(at, self.original_masks[usize::from(self.entry)] & !1);
        unsafe {
            put_word(
                self.pci,
                self.layout.control,
                (self.original_control | MSIX_ENABLE) & !MSIX_MASK,
            )
        };
        if self.table_read(at) & 1 != 0
            || word(self.pci, self.layout.control) & (MSIX_ENABLE | MSIX_MASK) != MSIX_ENABLE
        {
            return Err("MSI-X unmask");
        }
        Ok(())
    }
    /// SAFETY: driver stopped/acknowledged its interrupt source. Pending
    /// messages to the old vector remain quarantined.
    pub(crate) unsafe fn retire(self) -> Result<(), &'static str> {
        let pci = self.pci;
        let at = self.layout.entry(self.entry).unwrap();
        self.table_write(at + 12, self.table_read(at + 12) | 1);
        unsafe {
            put_word(
                pci,
                self.layout.control,
                word(pci, self.layout.control) | MSIX_MASK,
            );
            put_word(
                pci,
                self.layout.control,
                (self.original_control | MSIX_MASK) & !MSIX_ENABLE,
            );
        }
        let disabled = word(pci, self.layout.control) & MSIX_ENABLE == 0;
        if disabled {
            for (i, value) in self.original_words.iter().enumerate() {
                self.table_write(at + 4 * i as u64, *value);
            }
            for i in 0..self.layout.entries {
                self.table_write(
                    self.layout.entry(i).unwrap() + 12,
                    self.original_masks[usize::from(i)],
                );
            }
            unsafe { put_word(pci, self.layout.control, self.original_control) };
            pci.set_command(self.original_command);
        }
        let ok = disabled
            && word(pci, self.layout.control) == self.original_control
            && pci.command() == self.original_command
            && self
                .original_words
                .iter()
                .enumerate()
                .all(|(i, value)| self.table_read(at + 4 * i as u64) == *value)
            && (0..self.layout.entries).all(|i| {
                self.table_read(self.layout.entry(i).unwrap() + 12)
                    == self.original_masks[usize::from(i)]
            });
        self.vector.retire();
        if ok { Ok(()) } else { Err("MSI-X retirement") }
    }
}

/// The explicit Q35 fixture places EDU at 00:0a.0, INTA. QEMU's APIC
/// _PRT maps that slot/pin to GSIG (GSI 22), active-high level. This is a
/// fixture-specific declaration, not inferred from PCI INT_LINE or used
/// to route arbitrary hardware.
fn verify_edu_level(
    fabric: &mut Fabric,
    pci: Function,
    record: Record,
    registers: &MmioMapping,
    inventory: &super::pci::Inventory,
) -> Result<(), &'static str> {
    use core::fmt::Write;
    use deados_kernel::drivers::interrupt::{GsiRoute, Polarity, Trigger};
    if record.address.segment != 0
        || record.address.bus != 0
        || record.address.device != 0x0a
        || record.address.function != 0
        || record.interrupt.is_none_or(|irq| irq.pin != 1)
        || inventory.find(0x8086, 0x29c0, 0x0600).is_none()
    {
        return Err("Q35 level fixture BDF");
    }
    let route = unsafe {
        fabric.claim_gsi(GsiRoute {
            gsi: 22,
            polarity: Polarity::High,
            trigger: Trigger::Level,
        })
    }?;
    let vector = route.number();
    let original = pci.command();
    pci.set_command(original & !(1 << 10));
    let result = (|| -> Result<(), &'static str> {
        for cause in [1, 2] {
            unsafe {
                route.arm(fabric)?;
                registers.write32(0x60, cause).unwrap();
            }
            if !route.wait()
                || !route.masked(fabric)
                || unsafe { registers.read32(0x24).unwrap() } & cause == 0
            {
                return Err("EDU INTx delivery");
            }
            // Keep level asserted across independent timer wakes. The ISR
            // must have masked this route before EOI, preventing retrigger.
            for _ in 0..3 {
                crate::arch::idle();
            }
            if route.take() {
                return Err("EDU INTx repeated before acknowledge");
            }
            unsafe { registers.write32(0x64, cause).unwrap() };
        }
        Ok(())
    })();
    // Stop the source before restoring the original masked RTE.
    unsafe { registers.write32(0x64, u32::MAX).unwrap() };
    pci.set_command(original | INTX_DISABLE);
    let retired = unsafe { route.retire(fabric) };
    pci.set_command(original);
    retired?;
    result?;
    let _ = writeln!(
        super::serial::Serial::emergency(),
        "deados: HAL IOAPIC EDU level GSI=22 vector={vector:#x} masked delivery and rearm passed"
    );
    Ok(())
}

/// Explicit QEMU EDU fixture, not a production device match. Uses only the
/// documented interrupt raise/acknowledge registers; no DMA or storage writes.
pub(crate) fn verify_edu(
    fabric: &mut Fabric,
    boot: &deados_bootinfo::BootInfo<'_>,
    mapper: &mut super::hal::BootMmio,
    inventory: &super::pci::Inventory,
    level_fixture: bool,
) -> Result<(), &'static str> {
    use core::fmt::Write;
    let record = inventory
        .records()
        .find(|p| p.vendor == 0x1234 && p.device_id == 0x11e8)
        .ok_or("EDU MSI fixture")?;
    let pci = inventory.function(record);
    let bar = record.bars[0].ok_or("EDU BAR")?;
    if pci.command() & 2 == 0 {
        return Err("EDU memory decode");
    }
    let registers = unsafe { mapper.map_bar(boot, bar, 1 << 20) }?;
    let id = unsafe { registers.read32(0).unwrap() };
    if id & 0xffff != 0x00ed || unsafe { registers.read32(0x24).unwrap() } != 0 {
        return Err("EDU identity/current interrupt");
    }
    if level_fixture {
        verify_edu_level(fabric, pci, record, &registers, inventory)?;
    }
    // MSI is a device-originated memory write. The EDU fixture's DMA
    // command must be idle before enabling bus mastering; we never launch
    // a transfer. Real drivers supply their own DMA/command ownership.
    let original = pci.command();
    if unsafe { registers.read32(0x98).unwrap() } & 1 != 0 {
        return Err("EDU DMA active");
    }
    pci.set_command(original | 4);
    let result = (|| -> Result<u8, &'static str> {
        let binding = unsafe { Msi::bind(fabric, pci, record) }?;
        let mut passed = unsafe { Msi::bind(fabric, pci, record) }.is_err();
        let vector = binding.number();
        for cause in [1, 2] {
            unsafe { registers.write32(0x60, cause).unwrap() };
            let delivered = binding.wait();
            let status = unsafe { registers.read32(0x24).unwrap() };
            if !delivered || status & cause == 0 {
                let _ = writeln!(
                    super::serial::Serial::emergency(),
                    "deados: EDU MSI cause={cause:#x} status={status:#x} delivered={delivered} command={:#x}",
                    pci.command()
                );
                passed = false;
            }
            unsafe { registers.write32(0x64, cause).unwrap() };
        }
        unsafe { binding.retire() }?;
        if !passed || unsafe { registers.read32(0x24).unwrap() } != 0 {
            return Err("EDU MSI delivery");
        }
        Ok(vector)
    })();
    pci.set_command(original);
    if pci.command() != original {
        return Err("EDU command retirement");
    }
    let vector = result?;
    let _ = writeln!(
        super::serial::Serial::emergency(),
        "deados: HAL MSI EDU vector={vector:#x} two messages passed"
    );
    Ok(())
}
