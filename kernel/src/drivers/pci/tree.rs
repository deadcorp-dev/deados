//! The ECAM window that a device tree describes. No firmware has given the
//! devices behind it any addresses.
use super::{CAPACITY, Config, Inventory, Window};
use crate::drivers::hal::MmioMapping;
use deados_bootinfo::fdt::platform::PciHost;
use deados_kernel::drivers::{
    acpi::mcfg::{self, Allocation},
    pci_assign::{self, Report, Writable},
    pci_bus::{self, Address},
};

impl Writable for Config {
    fn write(&self, address: Address, offset: u16, value: u32) {
        if let Some(function) = self.function(address) {
            // SAFETY: `scan` runs before any driver has a function.
            unsafe { function.write32(offset, value) };
        }
    }
}

impl Inventory {
    /// Set up and list the functions on the first bus, which the mapping
    /// covers. Buses behind bridges would need numbers first.
    pub(crate) fn scan(host: &PciHost, mapping: MmioMapping) -> (Self, Report) {
        let bus = host.first_bus;
        let allocation = Allocation {
            base: host
                .configuration
                .wrapping_sub(u64::from(bus) * mcfg::BUS_BYTES),
            segment: 0,
            first_bus: bus,
            last_bus: bus,
        };
        let mut windows = [const { None }; mcfg::CAPACITY];
        windows[0] = Some(Window {
            allocation,
            mapping,
        });
        let config = Config { windows };
        let window = |range: Option<deados_bootinfo::fdt::platform::Window>, start: u64, end| {
            range.map_or_else(Default::default, |range| {
                let last = (range.bus + range.length).min(end);
                pci_assign::Window::new(range.bus.max(start), last)
            })
        };
        // Drivers use 16-bit port numbers, and none below 0x1000.
        let mut ports = window(host.ports, 0x1000, 0x1_0000);
        let mut memory = window(host.memory, 0, u64::MAX);
        let report = pci_assign::assign(&config, 0, bus, &mut ports, &mut memory);
        let mut entries = [None; CAPACITY];
        let mut count = 0;
        pci_bus::enumerate(&config, 0, bus..=bus, |record| {
            if let Some(entry) = entries.get_mut(count) {
                *entry = Some(record);
            }
            count += 1;
        });
        let inventory = Self {
            entries,
            dropped: count.saturating_sub(CAPACITY),
            config,
        };
        (inventory, report)
    }
}
