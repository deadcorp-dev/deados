//! Enumerate the proven firmware devices and start their matched built-ins.
use crate::drivers::{display::Display, input::Controller, serial::Serial, storage::Ata};
use crate::io::Devices;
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
    ) -> (Self, Display, Controller, Option<Ata>) {
        let mut manager = Manager::new().expect("PnP owner");
        let display = manager
            .discover(
                "FIRMWARE\\FRAMEBUFFER\\0",
                "DEADOS\\BOOTDISPLAY",
                &[Resource::Memory {
                    start: mode.address & !((1 << 21) - 1),
                    bytes: ((mode.end() + ((1 << 21) - 1)) & !((1 << 21) - 1))
                        - (mode.address & !((1 << 21) - 1)),
                }],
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
            Ok(Some(unsafe { Display::claim(mode) }))
        });
        report(&manager, display);
        let display_owner = display_owner
            .expect("configured boot display")
            .expect("firmware display");
        let input_owner = manager.start(input, registry, "i8042", || {
            Controller::initialize().map(Some).map_err(|_| 0xc0000185)
        });
        report(&manager, input);
        let input_owner = input_owner
            .expect("configured i8042 controller")
            .expect("required PS/2 devices");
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
        (
            Self {
                manager,
                display,
                input,
                storage,
            },
            display_owner,
            input_owner,
            disk_owner,
        )
    }
}

fn report(manager: &Manager<3>, id: DeviceId) {
    let device = manager.device(id).unwrap();
    let _ = writeln!(
        Serial::emergency(),
        "deados: device instance={} service={} state={:?} failure={:?}",
        device.instance,
        device.service.unwrap_or(""),
        device.state,
        device.failure
    );
}
