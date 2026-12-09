//! Runtime I/O ownership; init constructs it, shutdown quiesces real backends.
use crate::drivers::{display::Display, input::Controller, serial::Serial, virtblk};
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
pub(crate) struct Devices {
    pub(crate) manager: Manager<9>,
    pub(crate) display: DeviceId,
    pub(crate) bochs_video: bool,
    pub(crate) input: DeviceId,
    pub(crate) storage: DeviceId,
    pub(crate) network_id: Option<DeviceId>,
    pub(crate) network: Option<Network>,
    pub(crate) external: [Option<virtblk::Disk>; virtblk::DISKS],
    pub(crate) external_ids: [Option<DeviceId>; virtblk::DISKS],
}
impl Devices {
    /// Project the retained PnP owner state, not simulated PCI inventory.
    pub(crate) fn query(&self, index: usize) -> Option<deados_abi::DeviceQuery> {
        use deados_kernel::io::pnp::State;
        let node = self.manager.devices().nth(index)?;
        let (description, class) = match node.hardware {
            "DEADOS\\BOOTDISPLAY" if self.bochs_video => ("Bochs Graphics Adapter", "Display"),
            "DEADOS\\BOOTDISPLAY" => ("Firmware framebuffer", "Display"),
            "DEADOS\\I8042" => ("i8042 keyboard and mouse controller", "System"),
            "DEADOS\\ATA_PIO" => ("Primary ATA PIO controller", "hdc"),
            "PCI\\VEN_10EC&DEV_8139" => ("Realtek RTL8139 PCI Ethernet Adapter", "Net"),
            "PCI\\VEN_1AF4&DEV_1001" => ("VirtIO Block Device", "DiskDrive"),
            _ => (node.hardware, "Unknown"),
        };
        let (status, problem) = match node.state {
            State::Started => (0x0000000a, 0),
            State::Disabled => (0x400, 22),
            State::Failed => (0x400, 10),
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
            instance: copy(node.instance),
            hardware: copy(node.hardware),
            service: copy(node.service.unwrap_or("")),
            description: copy(description),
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
        if let (Some(id), Some(mut net)) = (self.network_id, self.network.take()) {
            self.manager
                .stop(id, || net.stop())
                .expect("network DMA quiescence");
        }
        if let Some(storage) = storage {
            if storage.store.borrow().has_boot() {
                self.manager
                    .stop(self.storage, || {
                        storage.store.get_mut().flush_boot().map_err(|_| 0xc0000185)
                    })
                    .expect("data-device quiescence");
            }
            for (index, id) in self.external_ids[..virtblk::DATA_DISKS]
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
        }
        if let (Some(id), Some(paging)) = (self.external_ids[virtblk::DATA_DISKS], paging.take()) {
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
        if let Some(mut input) = input.take() {
            if let Err(error) = self.manager.stop(self.input, || {
                input.stop().map_err(|failure| {
                    let _ = writeln!(Serial::emergency(), "deados: i8042 stop failed: {failure:?}");
                    0xc0000185
                })
            }) {
                let _ = writeln!(Serial::emergency(), "deados: optional input stop failed: {error:?}");
            }
        }
        self.manager
            .stop(self.display, || {
                display.clear(0);
                Ok(())
            })
            .expect("display quiescence");
        for device in self.manager.devices() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: device stopped instance={} state={:?}",
                device.instance,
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
                    "deados: RTL8139 stopped after I/O error {status:#x}"
                );
            }
        }
    }
}
