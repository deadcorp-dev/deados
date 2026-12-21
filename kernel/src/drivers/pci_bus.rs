//! Read-only PCI configuration inventory, independent of config transport.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Address {
    pub segment: u16,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}
impl Address {
    pub fn mechanism1(self, offset: u16) -> Option<u32> {
        if self.segment != 0
            || self.device >= 32
            || self.function >= 8
            || offset > 0xfc
            || offset & 3 != 0
        {
            return None;
        }
        Some(
            0x8000_0000
                | (u32::from(self.bus) << 16)
                | (u32::from(self.device) << 11)
                | (u32::from(self.function) << 8)
                | u32::from(offset),
        )
    }
}
pub trait Configuration {
    fn read(&self, address: Address, offset: u16) -> u32;
    fn extended(&self, _address: Address) -> bool {
        false
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bar {
    Io {
        base: u32,
    },
    Memory {
        base: u64,
        wide: bool,
        prefetch: bool,
    },
}
impl Bar {
    /// The driver supplies its documented register extent, not a BAR size
    /// manufactured by destructive sizing writes to live firmware devices.
    pub fn ports(self, bytes: u32, alignment: u32) -> Option<u16> {
        let Self::Io { base } = self else { return None };
        let end = base.checked_add(bytes)?;
        if bytes == 0
            || !alignment.is_power_of_two()
            || base % alignment != 0
            || base < 0x1000
            || end > 0x10000
            || (base < 0xd00 && end > 0xcf8)
        {
            return None;
        }
        Some(base as u16)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Interrupt {
    pub pin: u8,
    /// Firmware hint only. This is not a translated ACPI interrupt route.
    pub line_hint: Option<u8>,
}
/// Read-only capability locations. A malformed list never supplies a
/// partial set of offsets to a future interrupt or PCIe driver.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Capabilities {
    pub pcie: Option<u8>,
    pub msi: Option<u8>,
    pub msix: Option<u8>,
    pub aer: Option<u16>,
    pub ari: Option<u16>,
    pub sriov: Option<u16>,
    pub malformed: bool,
}
impl Capabilities {
    fn read(config: &impl Configuration, address: Address, header: u8) -> Self {
        let mut result = Self::default();
        if config.read(address, 4) & (1 << 20) == 0 || !matches!(header, 0 | 1) {
            return result;
        }
        let mut pointer = config.read(address, 0x34) as u8;
        let mut visited = 0u64;
        while pointer != 0 {
            if pointer < 0x40 || pointer > 0xfc || pointer & 3 != 0 {
                return Self {
                    malformed: true,
                    ..Self::default()
                };
            }
            let bit = 1u64 << (pointer / 4);
            if visited & bit != 0 {
                return Self {
                    malformed: true,
                    ..Self::default()
                };
            }
            visited |= bit;
            let entry = config.read(address, u16::from(pointer));
            let field = match entry as u8 {
                0x05 => Some(&mut result.msi),
                0x10 => Some(&mut result.pcie),
                0x11 => Some(&mut result.msix),
                0xff => {
                    return Self {
                        malformed: true,
                        ..Self::default()
                    };
                }
                _ => None,
            };
            if let Some(field) = field {
                if field.replace(pointer).is_some() {
                    return Self {
                        malformed: true,
                        ..Self::default()
                    };
                }
            }
            pointer = (entry >> 8) as u8;
        }
        // Conventional transport cannot reach extended capabilities, and
        // legacy PCI functions do not advertise a PCI Express capability.
        if result.pcie.is_none() || !config.extended(address) {
            return result;
        }
        let mut pointer = 0x100u16;
        let mut seen = [0u64; 16];
        while pointer != 0 {
            if !(0x100..=0xffc).contains(&pointer) || pointer & 3 != 0 {
                return Self {
                    malformed: true,
                    ..Self::default()
                };
            }
            let slot = usize::from(pointer / 4);
            let bit = 1u64 << (slot % 64);
            if seen[slot / 64] & bit != 0 {
                return Self {
                    malformed: true,
                    ..Self::default()
                };
            }
            seen[slot / 64] |= bit;
            let entry = config.read(address, pointer);
            if pointer == 0x100 && matches!(entry, 0 | u32::MAX) {
                return result;
            }
            let id = entry as u16;
            if matches!(id, 0 | 0xffff) || (entry >> 16) & 15 == 0 {
                return Self {
                    malformed: true,
                    ..Self::default()
                };
            }
            let field = match id {
                0x0001 => Some(&mut result.aer),
                0x000e => Some(&mut result.ari),
                0x0010 => Some(&mut result.sriov),
                _ => None,
            };
            if let Some(field) = field {
                if field.replace(pointer).is_some() {
                    return Self {
                        malformed: true,
                        ..Self::default()
                    };
                }
            }
            pointer = (entry >> 20) as u16;
        }
        result
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Function {
    pub address: Address,
    pub vendor: u16,
    pub device_id: u16,
    pub class: u8,
    pub subclass: u8,
    pub interface: u8,
    pub revision: u8,
    pub header: u8,
    pub extended_config: bool,
    pub capabilities: Capabilities,
    pub bars: [Option<Bar>; 6],
    pub interrupt: Option<Interrupt>,
    pub bridge_buses: Option<(u8, u8, u8)>,
}
impl Function {
    pub fn matches(self, vendor: u16, device: u16, class: u16) -> bool {
        self.vendor == vendor
            && self.device_id == device
            && (u16::from(self.class) << 8 | u16::from(self.subclass)) == class
    }
    pub fn read(config: &impl Configuration, address: Address) -> Option<Self> {
        let id = config.read(address, 0);
        let vendor = id as u16;
        if vendor == 0xffff || vendor == 0 {
            return None;
        }
        let class = config.read(address, 8);
        let header = (config.read(address, 0x0c) >> 16) as u8 & 0x7f;
        let count = match header {
            0 => 6,
            1 => 2,
            _ => 0,
        };
        let mut bars = [None; 6];
        let mut i = 0;
        while i < count {
            let raw = config.read(address, 0x10 + i as u16 * 4);
            if raw & 1 != 0 {
                let base = raw & !3;
                if base != 0 {
                    bars[i] = Some(Bar::Io { base });
                }
            } else {
                let low = u64::from(raw & !15);
                let prefetch = raw & 8 != 0;
                match raw & 6 {
                    0 if low != 0 => {
                        bars[i] = Some(Bar::Memory {
                            base: low,
                            wide: false,
                            prefetch,
                        })
                    }
                    4 if i + 1 < count => {
                        let base = low | u64::from(config.read(address, 0x14 + i as u16 * 4)) << 32;
                        if base != 0 {
                            bars[i] = Some(Bar::Memory {
                                base,
                                wide: true,
                                prefetch,
                            });
                        }
                        i += 1;
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        let irq = config.read(address, 0x3c);
        let pin = (irq >> 8) as u8;
        let line = irq as u8;
        let interrupt = (1..=4).contains(&pin).then_some(Interrupt {
            pin,
            line_hint: (line != 0xff && line != 0).then_some(line),
        });
        let bridge_buses = (header == 1).then(|| {
            let buses = config.read(address, 0x18);
            (buses as u8, (buses >> 8) as u8, (buses >> 16) as u8)
        });
        Some(Self {
            address,
            vendor,
            device_id: (id >> 16) as u16,
            class: (class >> 24) as u8,
            subclass: (class >> 16) as u8,
            interface: (class >> 8) as u8,
            revision: class as u8,
            header,
            extended_config: config.extended(address),
            capabilities: Capabilities::read(config, address, header),
            bars,
            interrupt,
            bridge_buses,
        })
    }
    /// Class-code description, not a claim about the installed driver.
    pub fn category(self) -> (&'static str, &'static str) {
        // Intel Cougar Point and Sandy Bridge identities (cougcore.inf,
        // SNB2009.inf). These descriptions confer no driver ownership.
        if self.vendor == 0x8086 && self.class == 6 {
            let name = match (self.device_id, self.subclass, self.header) {
                (0x0104, 0, 0) => Some("Intel Sandy Bridge DRAM Controller"),
                (0x1c4f, 1, 0) => Some("Intel QM67 LPC Interface Controller"),
                (0x1c10, 4, 1) => Some("Intel 6 Series/C200 PCIe Root Port 1"),
                (0x1c12, 4, 1) => Some("Intel 6 Series/C200 PCIe Root Port 2"),
                (0x1c14, 4, 1) => Some("Intel 6 Series/C200 PCIe Root Port 3"),
                _ => None,
            };
            if let Some(name) = name {
                return (name, "System");
            }
        }
        match (self.class, self.subclass, self.interface) {
            (1, 6, 1) => ("SATA AHCI controller", "SCSIAdapter"),
            (1, 8, 2) => ("NVM Express controller", "SCSIAdapter"),
            (1, 1, _) => ("PCI IDE controller", "hdc"),
            (1, _, _) => ("PCI mass storage controller", "SCSIAdapter"),
            (2, 0, _) => ("PCI Ethernet controller", "Net"),
            (2, 0x80, _) => ("PCI network controller", "Net"),
            (2, _, _) => ("PCI network controller", "Net"),
            (3, _, _) => ("PCI display controller", "Display"),
            (4, 3, _) => ("High Definition Audio controller", "MEDIA"),
            (4, _, _) => ("PCI multimedia controller", "MEDIA"),
            (6, 0, _) => ("PCI host bridge", "System"),
            (6, 4, _) => ("PCI-to-PCI bridge", "System"),
            (6, _, _) => ("PCI bridge", "System"),
            (0x0c, 3, 0x30) => ("USB xHCI controller", "USB"),
            (0x0c, 3, 0x20) => ("USB EHCI controller", "USB"),
            (0x0c, 3, _) => ("PCI USB controller", "USB"),
            (0x0c, 5, _) => ("SMBus controller", "System"),
            (8, 5, 1) if (self.vendor, self.device_id) == (0x197b, 0x2391) =>
                ("JMicron Standard SD Host Controller", "System"),
            (8, 5, _) => ("SD host controller", "System"),
            (0x08, _, _) => ("PCI system peripheral", "System"),
            (0x07, _, _) => ("PCI communications controller", "Ports"),
            _ => ("PCI device", "Unknown"),
        }
    }
}
/// Enumerate a declared bus interval in one segment. The caller selects
/// the configuration transport and prevents duplicate range enumeration.
/// No bridge renumbering, BAR sizing, decode or bus-master changes.
pub fn enumerate(
    config: &impl Configuration,
    segment: u16,
    buses: core::ops::RangeInclusive<u8>,
    mut found: impl FnMut(Function),
) {
    for bus in buses {
        for device in 0..32 {
            let first = Address {
                segment,
                bus,
                device,
                function: 0,
            };
            let Some(record) = Function::read(config, first) else {
                continue;
            };
            let multi = config.read(first, 0x0c) & (1 << 23) != 0;
            found(record);
            if multi {
                for function in 1..8 {
                    if let Some(record) = Function::read(config, Address { function, ..first }) {
                        found(record);
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Mock;
    impl Configuration for Mock {
        fn read(&self, a: Address, o: u16) -> u32 {
            match (a.bus, a.device, a.function, o) {
                (0, 1, 0, 0) => 0xabcd_1234,
                (0, 1, 0, 8) => 0x06040001,
                (0, 1, 0, 0x0c) => 0x00010000,
                (0, 1, 0, 0x18) => 0x00030200,
                (2, 3, 0, 0) => 0x5678_1234,
                (2, 3, 0, 8) => 0x01060102,
                (2, 3, 0, 0x0c) => 0x00800000,
                (2, 3, 0, 0x10) => 0x8000000c,
                (2, 3, 0, 0x14) => 1,
                (2, 3, 0, 0x18) => 0xd001,
                (2, 3, 0, 0x3c) => 0x010b,
                (2, 3, 4, 0) => 0x9876_1234,
                (2, 3, 4, 8) => 0x0c033001,
                (2, 3, 4, 0x0c) => 0,
                (_, _, _, 0) => u32::MAX,
                _ => 0,
            }
        }
    }
    #[test]
    fn capabilities_are_validated_and_legacy_transport_cannot_read_extended_space() {
        struct Caps {
            extended: bool,
            looped: bool,
        }
        impl Configuration for Caps {
            fn extended(&self, _: Address) -> bool {
                self.extended
            }
            fn read(&self, _: Address, offset: u16) -> u32 {
                match offset {
                    4 => 1 << 20,
                    0x34 => 0x40,
                    0x40 => 0x5010,
                    0x50 => 0x6011,
                    0x60 => 0x05,
                    0x100 => {
                        if self.looped {
                            0x1001_0001
                        } else {
                            0x1401_0001
                        }
                    }
                    0x140 => 0x0001_000e,
                    _ => 0,
                }
            }
        }
        let address = Address {
            segment: 3,
            bus: 0x40,
            device: 0,
            function: 0,
        };
        assert_eq!(address.mechanism1(0), None);
        let caps = Capabilities::read(
            &Caps {
                extended: true,
                looped: false,
            },
            address,
            0,
        );
        assert_eq!(caps.pcie, Some(0x40));
        assert_eq!(caps.msix, Some(0x50));
        assert_eq!(caps.msi, Some(0x60));
        assert_eq!(caps.aer, Some(0x100));
        assert_eq!(caps.ari, Some(0x140));
        assert_eq!(
            Capabilities::read(
                &Caps {
                    extended: false,
                    looped: false
                },
                address,
                0
            )
            .aer,
            None
        );
        assert_eq!(
            Capabilities::read(
                &Caps {
                    extended: true,
                    looped: true
                },
                address,
                0
            ),
            Capabilities {
                malformed: true,
                ..Capabilities::default()
            }
        );
    }
    #[test]
    fn intel_chipset_names_require_matching_function_types() {
        let mut f = Function::read(
            &Mock,
            Address {
                segment: 0,
                bus: 0,
                device: 1,
                function: 0,
            },
        )
        .unwrap();
        f.vendor = 0x8086;
        for (id, name) in [
            (0x1c10, "Intel 6 Series/C200 PCIe Root Port 1"),
            (0x1c12, "Intel 6 Series/C200 PCIe Root Port 2"),
            (0x1c14, "Intel 6 Series/C200 PCIe Root Port 3"),
        ] {
            f.device_id = id;
            assert_eq!(f.category(), (name, "System"));
        }
        f.header = 0;
        assert_eq!(f.category().0, "PCI-to-PCI bridge");
        f.device_id = 0x1c4f;
        f.subclass = 1;
        assert_eq!(
            f.category(),
            ("Intel QM67 LPC Interface Controller", "System")
        );
        f.device_id = 0x0104;
        assert_eq!(f.category().0, "PCI bridge");
        f.subclass = 0;
        assert_eq!(
            f.category(),
            ("Intel Sandy Bridge DRAM Controller", "System")
        );
        f.vendor = 0x1234;
        assert_eq!(f.category().0, "PCI host bridge");
    }

    #[test]
    fn downstream_multifunction_and_64bit_bars_without_config_writes() {
        let mut records = [None; 3];
        let mut n = 0;
        enumerate(&Mock, 0, 0..=255, |r| {
            records[n] = Some(r);
            n += 1;
        });
        assert_eq!(n, 3);
        assert_eq!(records[0].unwrap().bridge_buses, Some((0, 2, 3)));
        let r = records[1].unwrap();
        assert_eq!(r.address.mechanism1(0x10), Some(0x80021810));
        assert_eq!(
            r.bars[0],
            Some(Bar::Memory {
                base: 0x180000000,
                wide: true,
                prefetch: true
            })
        );
        assert_eq!(r.bars[1], None);
        assert_eq!(r.bars[2].unwrap().ports(32, 32), Some(0xd000));
        assert_eq!(r.interrupt.unwrap().line_hint, Some(11));
        assert_eq!(records[2].unwrap().address.function, 4);
        assert_eq!(records[2].unwrap().category().0, "USB xHCI controller");
        assert_eq!((Bar::Io { base: 0xfff0 }).ports(32, 16), None);
    }
}
