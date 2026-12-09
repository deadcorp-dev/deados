//! Enumerate the proven firmware devices and start their matched built-ins.
use crate::drivers::{
    bootlog,
    display::Display,
    input::Controller,
    rtl8139::{Adapter, Rtl8139},
    serial::Serial,
    storage::Ata,
    virtblk::{self, Disk},
};
use crate::io::{Devices, Network};
use core::fmt::Write;
use deados_bootinfo::Framebuffer;
use deados_kernel::{
    io::{
        pnp::{DeviceId, Error, Manager, Resource},
        storage,
    },
    registry::Registry,
};
impl Devices {
    /// Init donates the disjoint framebuffer mapping and all selected legacy
    /// ports once. The manager checks matching and exclusivity before each call.
    pub(crate) unsafe fn start(
        registry: &Registry<'static, 2>,
        mode: Framebuffer,
        bochs: Option<crate::drivers::bochs::Bochs>,
        device_start: u64,
        device_end: u64,
    ) -> (Self, Display, Option<Controller>, Option<Ata>) {
        let mut manager = Manager::new().expect("PnP owner");
        let resources = [
            Resource::Memory {
                start: device_start,
                bytes: device_end - device_start,
            },
            Resource::Ports {
                start: 0x1ce,
                count: 3,
            },
        ];
        let display = manager
            .discover(
                "FIRMWARE\\FRAMEBUFFER\\0",
                "DEADOS\\BOOTDISPLAY",
                &resources[..if bochs.is_some() { 2 } else { 1 }],
            )
            .unwrap();
        let input = manager
            .discover(
                "LEGACY\\I8042\\0",
                "DEADOS\\I8042",
                &[
                    Resource::Ports {
                        start: 0x60,
                        count: 1,
                    },
                    Resource::Ports {
                        start: 0x64,
                        count: 1,
                    },
                ],
            )
            .unwrap();
        let storage = manager
            .discover(
                "LEGACY\\IDE\\PRIMARY",
                "DEADOS\\ATA_PIO",
                &[
                    Resource::Ports {
                        start: 0x1f0,
                        count: 8,
                    },
                    Resource::Ports {
                        start: 0x3f6,
                        count: 1,
                    },
                ],
            )
            .unwrap();
        let display_owner = manager.start(display, registry, "bootdisplay", || {
            Ok(Some(unsafe { Display::claim(mode, bochs) }))
        });
        report(&manager, display);
        let display_owner = display_owner
            .expect("configured boot display")
            .expect("firmware display");
        bootlog::line(format_args!("deados: boot: initializing i8042 keyboard/mouse"));
        let input_owner = manager.start(input, registry, "i8042", || {
            Controller::initialize().map(Some)
        });
        report(&manager, input);
        let input_owner = match input_owner {
            Ok(owner) => owner,
            Err(error) => {
                bootlog::line(format_args!("deados: boot: continuing without PS/2 input ({error:?})"));
                None
            }
        };
        bootlog::line(format_args!("deados: boot: probing legacy ATA disk"));
        let disk_owner =
            manager.start(storage, registry, "ata", || match unsafe { Ata::probe() } {
                Ok(device) => Ok(Some(device)),
                Err(storage::Error::Absent) => Ok(None),
                Err(storage::Error::Timeout) => Err(0xc00000b5),
                Err(storage::Error::Unsupported) => Err(0xc00000bb),
                Err(_) => Err(0xc0000185),
            });
        report(&manager, storage);
        let disk_owner = match disk_owner {
            Ok(disk) => disk,
            Err(Error::Disabled) => None,
            Err(e) => panic!("ATA device start: {e:?}"),
        };
        let mut network_id = None;
        let mut network = None;
        bootlog::line(format_args!("deados: boot: probing PCI RTL8139 Ethernet"));
        if let Some(adapter) = Adapter::find() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: PCI RTL8139 bus=0 device={} function={} ports={:#x}",
                adapter.pci.device,
                adapter.pci.function,
                adapter.port
            );
            let id = manager
                .discover(
                    "PCI\\VEN_10EC&DEV_8139\\0",
                    "PCI\\VEN_10EC&DEV_8139",
                    &[Resource::Ports {
                        start: adapter.port,
                        count: 256,
                    }],
                )
                .expect("network device identity");
            network_id = Some(id);
            let result = manager.start(id, registry, "rtl8139", || {
                unsafe { Rtl8139::start(adapter) }.map(|nic| Some(Network::new(nic)))
            });
            report(&manager, id);
            match result {
                Ok(owner) => network = owner,
                Err(e) => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: optional RTL8139 start failed: {e:?}"
                    );
                }
            }
        }
        if network_id.is_none() {
            bootlog::line(format_args!("deados: boot: no RTL8139 detected"));
        }
        bootlog::line(format_args!("deados: boot: probing PCI VirtIO block devices"));
        let mut external = core::array::from_fn(|_| None);
        let mut external_ids = [None; virtblk::DISKS];
        const INSTANCES: [&str; virtblk::DISKS] = [
            "PCI\\VEN_1AF4&DEV_1001\\0",
            "PCI\\VEN_1AF4&DEV_1001\\1",
            "PCI\\VEN_1AF4&DEV_1001\\2",
            "PCI\\VEN_1AF4&DEV_1001\\3",
            "PCI\\VEN_1AF4&DEV_1001\\4",
        ];
        for (slot, adapter) in virtblk::adapters().take(virtblk::DISKS).enumerate() {
            let id = manager
                .discover(
                    INSTANCES[slot],
                    "PCI\\VEN_1AF4&DEV_1001",
                    &[Resource::Ports {
                        start: adapter.port,
                        count: 32,
                    }],
                )
                .expect("block device identity");
            external_ids[slot] = Some(id);
            match manager.start(id, registry, "virtblk", || {
                unsafe { Disk::start(adapter, slot) }
                    .map(Some)
                    .map_err(|_| 0xc0000185)
            }) {
                Ok(owner) => external[slot] = owner,
                Err(error) => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: virtblk start failed {error:?}"
                    );
                }
            }
            report(&manager, id);
        }
        (
            Self {
                manager,
                display,
                bochs_video: bochs.is_some(),
                input,
                storage,
                network_id,
                network,
                external,
                external_ids,
            },
            display_owner,
            input_owner,
            disk_owner,
        )
    }
}

fn report(manager: &Manager<9>, id: DeviceId) {
    let device = manager.device(id).unwrap();
    bootlog::line(format_args!(
        "deados: device instance={} service={} state={:?} failure={:?}",
        device.instance,
        device.service.unwrap_or(""),
        device.state,
        device.failure
    ));
}
