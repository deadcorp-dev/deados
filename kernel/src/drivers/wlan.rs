//! PCI discovery and optional firmware for wireless drivers. Class 0280 includes non-WLAN controllers.
//! A matching ID identifies a possible driver, never a started radio.
pub mod iwl6300;
pub mod ipv4;
pub mod reconnect;
use super::pci_bus::Function;
use deados_abi::{WlanDevice, WlanInventory};
use deados_protection::digest::{Digest, SHA256};

/// Failed probes have no live MMIO owner. Keep a reason in the original
/// per-slot status even when no NVM data or firmware replies are available.
pub fn probe_failure(error: iwl6300::Error) -> u8 {
    use deados_abi as abi;
    use iwl6300::Error;
    match error {
        Error::Removed => abi::WLAN_PROBE_REMOVED,
        Error::HbusTimeout | Error::ScanBusLost => abi::WLAN_PROBE_HBUS,
        Error::Revision => abi::WLAN_PROBE_REVISION,
        Error::Busy => abi::WLAN_PROBE_BUSY,
        Error::NicReady => abi::WLAN_PROBE_READY,
        Error::Clock => abi::WLAN_PROBE_CLOCK,
        Error::Signature => abi::WLAN_PROBE_SIGNATURE,
        Error::Semaphore => abi::WLAN_PROBE_LOCK,
        Error::Timeout => abi::WLAN_PROBE_READ,
        Error::Ecc => abi::WLAN_PROBE_ECC,
        Error::Identity => abi::WLAN_PROBE_IDENTITY,
        Error::Layout => abi::WLAN_PROBE_LAYOUT,
        Error::Mac => abi::WLAN_PROBE_MAC,
        Error::Radio => abi::WLAN_PROBE_RADIO,
        Error::Restore => abi::WLAN_PROBE_RESTORE,
        Error::Quiesce => abi::WLAN_PROBE_QUIESCE,
        _ => abi::WLAN_PROBE_FAILED,
    }
}

pub const MAX_MODULE: usize = 48 + (4 << 20);

/// Private boot package, retaining an immutable loan from the boot owner.
/// The digest checks transport integrity, not origin or radio compatibility.
pub struct Firmware<'a> {
    vendor: u16,
    device: u16,
    payload: &'a [u8],
}

impl<'a> Firmware<'a> {
    pub fn parse(image: &'a [u8]) -> Option<Self> {
        if !(49..=MAX_MODULE).contains(&image.len()) || &image[..8] != b"DWLAN001" {
            return None;
        }
        let vendor = u16::from_le_bytes(image[8..10].try_into().ok()?);
        let device = u16::from_le_bytes(image[10..12].try_into().ok()?);
        let length = u32::from_le_bytes(image[12..16].try_into().ok()?);
        let payload = &image[48..];
        if matches!(vendor, 0 | 0xffff) || length as usize != payload.len() {
            return None;
        }
        let mut hash = Digest::new(SHA256);
        hash.update(&image[..16]);
        hash.update(payload);
        (hash.finish() == image[16..48]).then_some(Self {
            vendor,
            device,
            payload,
        })
    }

    pub fn for_device(&self, pci: Function) -> Option<&'a [u8]> {
        (model(pci).is_some() && pci.matches(self.vendor, self.device, 0x0280))
            .then_some(self.payload)
    }
}

fn model(pci: Function) -> Option<&'static str> {
    if (pci.class, pci.subclass, pci.header) != (2, 0x80, 0) {
        return None;
    }
    // ID references in DESIGN-REFERENCES.txt. No chipset I/O is performed.
    match (pci.vendor, pci.device_id) {
        (0x8086, 0x4238) => Some("Intel Centrino Ultimate-N 6300 WLAN"),
        (0x8086, 0x0082 | 0x0085) => Some("Intel Centrino Advanced-N 6205 WLAN"),
        (0x14e4, 0x4353 | 0x0576) => Some("Broadcom BCM43224 WLAN"),
        (0x14e4, 0x4727) => Some("Broadcom BCM4313 WLAN"),
        _ => None,
    }
}

/// Keep unrecognized network controllers visible without inferring their medium.
pub fn observe(
    inventory: &mut WlanInventory,
    pci: Function,
    firmware: Option<&Firmware<'_>>,
) -> Option<&'static str> {
    if (pci.class, pci.subclass, pci.header) != (2, 0x80, 0) {
        return None;
    }
    let name = model(pci);
    let Some(slot) = inventory.devices.get_mut(inventory.count as usize) else {
        inventory.omitted += 1;
        return name;
    };
    *slot = WlanDevice {
        vendor: pci.vendor,
        device: pci.device_id,
        segment: pci.address.segment,
        bus: pci.address.bus,
        slot: pci.address.device,
        function: pci.address.function,
        revision: pci.revision,
        recognized: u8::from(name.is_some()),
        reserved: 0,
        firmware_bytes: firmware
            .and_then(|fw| fw.for_device(pci))
            .map_or(0, |bytes| bytes.len() as u32),
    };
    inventory.count += 1;
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::pci_bus::Address;

    fn card() -> Function {
        Function {
            address: Address {
                segment: 0,
                bus: 3,
                device: 1,
                function: 0,
            },
            vendor: 0x8086,
            device_id: 0x0082,
            class: 2,
            subclass: 0x80,
            revision: 1,
            interface: 0,
            header: 0,
            extended_config: false,
            capabilities: Default::default(),
            bars: [None; 6],
            interrupt: None,
            bridge_buses: None,
        }
    }

    #[test]
    fn discovery_separates_ethernet_unknown_and_known_without_claiming_resources() {
        let mut report = WlanInventory::default();
        for other in [
            Function {
                subclass: 0,
                ..card()
            },
            Function {
                header: 1,
                ..card()
            },
        ] {
            assert!(observe(&mut report, other, None).is_none());
        }
        assert_eq!(report.count, 0);
        let unknown = Function {
            device_id: 0x9999,
            ..card()
        };
        assert!(observe(&mut report, unknown, None).is_none());
        assert_eq!(report.devices[0].recognized, 0);
        assert_eq!(report.devices[0].device, 0x9999);
        let broadcom = Function {
            vendor: 0x14e4,
            device_id: 0x4353,
            ..card()
        };
        assert_eq!(
            observe(&mut report, broadcom, None),
            Some("Broadcom BCM43224 WLAN")
        );
        assert_eq!(report.devices[1].firmware_bytes, 0);
        for _ in 2..=deados_abi::WLAN_LIMIT {
            assert!(observe(&mut report, card(), None).is_some());
        }
        assert_eq!(report.count as usize, deados_abi::WLAN_LIMIT);
        assert_eq!(report.omitted, 1);
    }

    #[test]
    fn pre_firmware_and_teardown_failures_have_distinct_inventory_status() {
        use deados_abi as abi;
        use iwl6300::Error;
        for (error, expected) in [
            (Error::Busy, abi::WLAN_PROBE_BUSY),
            (Error::Clock, abi::WLAN_PROBE_CLOCK),
            (Error::Semaphore, abi::WLAN_PROBE_LOCK),
            (Error::Timeout, abi::WLAN_PROBE_READ),
            (Error::Layout, abi::WLAN_PROBE_LAYOUT),
            (Error::Quiesce, abi::WLAN_PROBE_QUIESCE),
            (Error::Restore, abi::WLAN_PROBE_RESTORE),
        ] {
            assert_eq!(probe_failure(error), expected);
        }
    }

    #[test]
    fn staging_binds_the_exact_id_and_checks_all_bytes() {
        // Generated independently using the image builder's SHA-256 layout.
        let mut bytes = [
            68, 87, 76, 65, 78, 48, 48, 49, 134, 128, 130, 0, 4, 0, 0, 0, 127, 247, 159, 15, 221,
            161, 143, 168, 55, 37, 133, 46, 97, 122, 50, 9, 102, 237, 88, 104, 145, 94, 63, 238,
            246, 68, 120, 245, 114, 178, 199, 174, 116, 101, 115, 116,
        ];
        let fw = Firmware::parse(&bytes).unwrap();
        assert_eq!(fw.for_device(card()), Some(&b"test"[..]));
        assert!(
            fw.for_device(Function {
                device_id: 0x0085,
                ..card()
            })
            .is_none()
        );
        assert!(
            fw.for_device(Function {
                subclass: 0,
                ..card()
            })
            .is_none()
        );
        let mut report = WlanInventory::default();
        observe(&mut report, card(), Some(&fw));
        assert_eq!(report.devices[0].firmware_bytes, 4);
        for i in 0..bytes.len() {
            assert!(Firmware::parse(&bytes[..i]).is_none());
            bytes[i] ^= 1;
            assert!(Firmware::parse(&bytes).is_none());
            bytes[i] ^= 1;
        }
    }
}
