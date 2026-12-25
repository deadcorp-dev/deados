//! ECAM windows from validated ACPI MCFG allocations.
use super::{CAPACITY, Config, Inventory, Window};
use crate::drivers::{hal::BootMmio, serial::Serial};
use core::fmt::Write;
use deados_bootinfo::BootInfo;
use deados_kernel::drivers::{
    acpi::{
        Catalog, Physical,
        mcfg::{self, Windows},
    },
    pci_bus,
    resources::{Extent, MMIO_PAGE},
};

impl Config {
    fn discover(boot: &BootInfo<'_>, mapper: &mut BootMmio) -> Self {
        let mut this = Self {
            windows: [const { None }; mcfg::CAPACITY],
        };
        let physical = crate::arch::power::Firmware(boot);
        let mut catalog = Catalog::empty();
        let result = boot
            .acpi_rsdp()
            .ok_or("missing RSDP")
            .and_then(|rsdp| catalog.load(&physical, rsdp).map_err(|_| "ACPI catalog"))
            .and_then(|_| Windows::discover(&catalog, &physical).map_err(|_| "MCFG validation"));
        let windows = match result {
            Ok(windows) => windows,
            Err(error) => {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: PCI ECAM unavailable ({error}); using mechanism 1"
                );
                return this;
            }
        };
        for (index, allocation) in windows.entries().enumerate() {
            let extent = allocation.extent().expect("validated MCFG");
            // Firmware display is already a retained owner even though its
            // complete VGA aperture is determined after PCI discovery.
            let overlaps_display = boot.framebuffer().is_some_and(|f| {
                extent.overlaps(Extent::new(f.address, f.bytes()).expect("framebuffer extent"))
            });
            let rounded = extent.rounded(MMIO_PAGE, crate::arch::mmio::physical_limit());
            let overlaps_tables = rounded.is_some_and(|pages| {
                catalog.tables().iter().any(|table| {
                    Extent::new(table.physical, u64::from(table.length))
                        .is_some_and(|r| pages.overlaps(r))
                }) || catalog.root().is_some_and(|(address, _)| {
                    let mut header = [0; 36];
                    physical.read(address, &mut header).is_err()
                        || Extent::new(
                            address,
                            u64::from(u32::from_le_bytes(header[4..8].try_into().unwrap())),
                        )
                        .is_some_and(|r| pages.overlaps(r))
                })
            });
            let mapping = if overlaps_display {
                Err("ECAM overlaps display")
            } else if overlaps_tables {
                Err("ECAM overlaps ACPI tables")
            } else {
                unsafe { mapper.map(boot, extent.start, extent.end - extent.start) }
            };
            match mapping {
                Ok(mapping) => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: PCI ECAM segment={:04x} buses={:02x}-{:02x} physical={:#x} virtual={:#x} bytes={:#x}",
                        allocation.segment,
                        allocation.first_bus,
                        allocation.last_bus,
                        extent.start,
                        mapping.virtual_start(),
                        extent.end - extent.start
                    );
                    this.windows[index] = Some(Window {
                        allocation,
                        mapping,
                    });
                }
                Err(error) => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: PCI ECAM segment={:04x} buses={:02x}-{:02x} refused: {error}",
                        allocation.segment,
                        allocation.first_bus,
                        allocation.last_bus
                    );
                }
            }
        }
        if this.windows.iter().all(Option::is_none) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: PCI using mechanism 1 (no admitted ECAM windows)"
            );
        }
        this
    }
}

impl Inventory {
    pub(crate) fn scan(boot: &BootInfo<'_>, mapper: &mut BootMmio) -> Self {
        let config = Config::discover(boot, mapper);
        let mut entries = [None; CAPACITY];
        let mut dropped = 0;
        let mut count = 0;
        let mut found = |record| {
            if count < CAPACITY {
                entries[count] = Some(record);
                count += 1;
            } else {
                dropped += 1;
            }
        };
        // Segment zero also has the conventional transport for uncovered
        // buses; each other segment is scanned only over its MCFG intervals.
        pci_bus::enumerate(&config, 0, 0..=255, &mut found);
        for window in config
            .windows
            .iter()
            .flatten()
            .filter(|w| w.allocation.segment != 0)
        {
            let a = window.allocation;
            pci_bus::enumerate(&config, a.segment, a.first_bus..=a.last_bus, &mut found);
        }
        Self {
            entries,
            dropped,
            config,
        }
    }
}
