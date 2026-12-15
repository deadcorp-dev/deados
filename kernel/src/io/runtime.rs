//! Runtime I/O ownership; init constructs it, shutdown quiesces real backends.
use crate::drivers::{display::Display, input::Controller, serial::Serial, storage as block};
use core::fmt::Write;
use deados_kernel::io::pnp::{DeviceId, Manager};
#[path = "network.rs"]
mod network;
pub(crate) use network::Network;
#[path = "mounts.rs"]
mod mounts;
pub(crate) use mounts::{Cache, DataVolume, Stores};
#[path = "transfer.rs"]
mod transfer;
pub(crate) use transfer::Transfer;
#[path = "paging.rs"]
mod paging;
pub(crate) use paging::{PagingDevice, PagingDisk};
#[path = "removable.rs"]
mod removable;
#[path = "partitions.rs"]
mod partitions;
pub(crate) use partitions::{MountDisk, PartitionDisks};
pub(crate) const DEVICE_CAPACITY: usize = crate::drivers::pci::CAPACITY
    + 3
    + AHCI_CONTROLLERS * 32
    + partitions::DISK_COUNT * deados_kernel::io::partition::CAPACITY;
pub(crate) const AHCI_CONTROLLERS: usize = 2;
const _: () = assert!(DEVICE_CAPACITY == deados_abi::DEVICE_NODE_LIMIT);
pub(crate) struct Devices {
    pub(crate) manager: Manager<DEVICE_CAPACITY>,
    pub(crate) display: DeviceId,
    pub(crate) usb: Option<(DeviceId, crate::drivers::xhci::Host)>,
    pub(crate) removable: removable::Removable,
    pub(crate) audio: Option<(DeviceId, crate::drivers::hda::Controller)>,
    pub(crate) _dma: crate::drivers::hal::DmaPool,
    pub(crate) verify_mmio: Option<crate::drivers::hal::MmioMapping>,
    pub(crate) interrupts: Option<crate::arch::apic_irq::Fabric>,
    pub(crate) input: DeviceId,
    pub(crate) storage: DeviceId,
    pub(crate) network_id: Option<DeviceId>,
    pub(crate) network: Option<Network>,
    pub(crate) external: [Option<block::Disk>; block::DISKS],
    pub(crate) external_ids: [Option<DeviceId>; block::DISKS],
    pub(crate) ahci: [Option<(DeviceId, crate::drivers::ahci::Controller)>; AHCI_CONTROLLERS],
    pub(crate) partitions: PartitionDisks,
}
impl Devices {
    /// Project the retained PnP owner state, not simulated PCI inventory.
    pub(crate) fn query(&self, index: usize) -> Option<deados_abi::DeviceQuery> {
        use deados_kernel::io::pnp::State;
        let node = self.manager.devices().nth(index)?;
        let (description, class) = match node.hardware.as_str() {
            "PCI\\VEN_1234&DEV_1111" if node.service == Some("bochsvga") => {
                ("QEMU Standard VGA (Bochs VBE)", "Display")
            }
            "DEADOS\\BOOTDISPLAY" => ("BasicDisplay (firmware)", "Display"),
            "DEADOS\\I8042" => ("i8042 keyboard and mouse controller", "System"),
            "DEADOS\\DISK_PARTITION" => ("Disk partition (unmounted)", "Volume"),
            "DEADOS\\AHCI_SATA_DISK" => ("SATA disk", "DiskDrive"),
            "DEADOS\\AHCI_ATAPI" => ("SATA optical drive", "CDROM"),
            "DEADOS\\AHCI_UNKNOWN" => ("Unsupported SATA device", "Unknown"),
            "DEADOS\\ATA_PIO" => ("Primary ATA PIO controller", "hdc"),
            r"PCI\VEN_10EC&DEV_8139" => ("Realtek RTL8139 PCI Ethernet Adapter", "Net"),
            r"PCI\VEN_8086&DEV_1502" => ("Intel 82579LM Gigabit Network Connection", "Net"),
            r"PCI\VEN_8086&DEV_10D3" => ("Intel 82574L Gigabit Network Connection", "Net"),
            "PCI\\VEN_1AF4&DEV_1001" => ("VirtIO Block Device", "DiskDrive"),
            _ => node
                .pci
                .map(|p| p.category())
                .unwrap_or((node.hardware.as_str(), "Unknown")),
        };
        let (status, problem) = match node.state {
            State::Started => (0x0000000a, 0),
            State::Disabled => (0x400, 22),
            State::Failed if node.failure == Some(deados_kernel::io::pnp::Error::Resource) => {
                (0x400, 12)
            }
            State::Failed => (0x400, 10),
            State::Unsupported => (0x400, 28),
            State::Absent => (0x400, 24),
            _ => (0, 0),
        };
        fn copy<const N: usize>(text: &str) -> [u16; N] {
            let mut units = [0; N];
            for (unit, byte) in units[..N - 1].iter_mut().zip(text.bytes()) {
                *unit = u16::from(byte);
            }
            units
        }
        Some(deados_abi::DeviceQuery {
            devinst: index as u32 + 1,
            present: u32::from(node.state != State::Absent),
            status,
            problem,
            instance: copy(node.instance.as_str()),
            hardware: copy(node.hardware.as_str()),
            service: copy(node.service.unwrap_or("")),
            description: copy(
                node.description
                    .as_ref()
                    .map_or(description, |model| model.as_str()),
            ),
            class: copy(class),
        })
    }
    /// Terminal handoff: no further scheduler/input/I/O work can run afterwards.
    pub(crate) fn quiesce(
        &mut self,
        display: &mut Display,
        input: &mut Option<Controller>,
        storage: Option<&mut DataVolume>,
        mut paging: Option<&mut PagingDevice>,
    ) {
        if let Some((id, audio)) = self.audio.take() {
            self.manager
                .stop(id, || audio.stop().map_err(|_| 0xc0000185))
                .expect("audio DMA quiescence");
        }
        if let (Some(id), Some(mut net)) = (self.network_id, self.network.take()) {
            self.manager
                .stop(id, || net.stop())
                .expect("network DMA quiescence");
        }
        let mut mounted_partitions = 0;
        if let Some(storage) = storage {
            if storage.store.borrow().has_boot() {
                self.manager
                    .stop(self.storage, || {
                        storage.store.get_mut().flush_boot().map_err(|_| 0xc0000185)
                    })
                    .expect("data-device quiescence");
            }
            for (index, id) in self.external_ids[..block::DATA_DISKS]
                .iter()
                .copied()
                .enumerate()
            {
                if let Some(id) = id.filter(|id| {
                    self.manager
                        .device(*id)
                        .is_ok_and(|n| n.state == deados_kernel::io::pnp::State::Started)
                }) {
                    if let Err(error) = self.manager.stop(id, || {
                        storage
                            .store
                            .get_mut()
                            .stop_external(index)
                            .map_err(|_| 0xc0000185)
                    }) {
                        let _ = writeln!(
                            Serial::emergency(),
                            "deados: optional disk stop failed {error:?}"
                        );
                    }
                }
            }
            mounted_partitions = storage.store.get_mut().retire_partitions();
        }
        if let (Some(id), Some(paging)) = (self.external_ids[block::DATA_DISKS], paging.take()) {
            if let Err(error) = self
                .manager
                .stop(id, || paging.stop().map_err(|_| 0xc0000185))
            {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: paging device stop failed {error:?}"
                );
            }
        }
        self.partitions
            .retire(mounted_partitions, &mut self.manager);
        if let Some((id, usb)) = self.usb.take() {
            self.manager
                .stop(id, || usb.stop().map_err(|_| 0xc0000185))
                .expect("USB DMA quiescence");
        }
        for owner in self.ahci.iter_mut().filter_map(Option::take) {
            if let Err(error) = self
                .manager
                .stop(owner.0, || owner.1.stop().map_err(|_| 0xc0000185))
            {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: AHCI controller stop failed {error:?}"
                );
            }
        }
        if let Some(mut input) = input.take() {
            if let Err(error) = self.manager.stop(self.input, || {
                input.stop().map_err(|failure| {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: i8042 stop failed: {failure:?}"
                    );
                    0xc0000185
                })
            }) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: optional input stop failed: {error:?}"
                );
            }
        }
        self.manager
            .stop(self.display, || {
                display.shutdown();
                Ok(())
            })
            .expect("display quiescence");
        if let Some(fabric) = self.interrupts.as_ref() {
            assert!(fabric.quiescent(), "interrupt source owners retired");
        }
        if let Some(mapping) = self.verify_mmio.take() {
            crate::drivers::hal::verify_retained_mmio(mapping).expect("retained high MMIO");
        }
        for device in self.manager.devices() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: device stopped instance={} state={:?}",
                device.instance.as_str(),
                device.state
            );
        }
    }
    pub(crate) fn pump_network(&mut self, now: u64, seed: u64) {
        if let Some(network) = self.network.as_mut() {
            if let Err(error) = network.pump(now, seed) {
                let mut network = self.network.take().unwrap();
                let status = network.stop().err().unwrap_or(error);
                if let Some(id) = self.network_id {
                    let _ = self.manager.stop(id, || Err(status));
                }
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: {} stopped after I/O error {status:#x}", network.name()
                );
            }
        }
    }
}
