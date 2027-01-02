//! Enumerate the proven firmware devices and start their matched built-ins.
use crate::drivers::{
    ahci, bootlog, hda, sdhci,
    display::Display,
    hal::DmaPool,
    ide_dma,
    input::Controller,
    pci, intel_gigabit, iwl6300,
    rtl8139::{Adapter, Rtl8139},
    serial::Serial,
    storage::{Ata, DISKS, Disk},
    virtblk, ehci, xhci,
};
use crate::io::{Devices, Network};
use core::fmt::Write;
use deados_bootinfo::Framebuffer;
use deados_kernel::{
    drivers::ide_protocol,
    io::{
        pnp::{DeviceId, Error, Manager, Resource, State},
        storage,
    },
    memory::PhysicalMemory,
    registry::Registry,
};
impl Devices {
    /// Init donates the disjoint framebuffer mapping and all selected legacy
    /// ports once. The manager checks matching and exclusivity before each call.
    pub(crate) unsafe fn start(
        registry: &Registry<'static, 2>,
        mode: Framebuffer,
        screen: u64,
        bochs: Option<crate::drivers::bochs::Bochs>,
        intel: Option<crate::drivers::intel_display::Candidate>,
        device_start: u64,
        device_end: u64,
        inventory: &pci::Inventory,
        memory: &mut PhysicalMemory<'_>,
        boot: &deados_bootinfo::BootInfo<'static>,
        mapper: &mut crate::drivers::hal::BootMmio,
    ) -> (Self, Display, Option<Controller>, Option<Ata>) {
        let mut manager = Manager::new().expect("PnP owner");
        let mut dma = DmaPool::new();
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
        let mut panel_status = None;
        let mut inspection = None;
        let mut gt_base = None;
        let software = boot.command().split_ascii_whitespace()
            .any(|arg| matches!(arg, "basic-display" | "verify-boot"));
        let virtio = if !software && bochs.is_none() && intel.is_none() {
            crate::drivers::virtgpu::Candidate::probe(inventory, mode)
        } else {
            None
        };
        let (display, display_service) = if let Some(video) = intel {
            let registers = Resource::Memory {
                start: video.base,
                bytes: crate::drivers::intel_display::MMIO,
            };
            (manager.discover_pci(video.pci, &[resources[0], registers]).unwrap(), "intelpanel")
        } else if let Some(video) = virtio {
            let registers = Resource::Memory {
                start: video.base,
                bytes: deados_kernel::graphics::virtio::BAR_BYTES,
            };
            (manager.discover_pci(video.pci, &[resources[0], registers]).unwrap(), "virtiogpu")
        } else if let Some(bochs) = bochs {
            (
                manager.discover_pci(bochs.pci(), &resources).unwrap(),
                "bochsvga",
            )
        } else {
            (
                manager
                    .discover(
                        "FIRMWARE\\FRAMEBUFFER\\0",
                        "DEADOS\\BOOTDISPLAY",
                        &resources[..1],
                    )
                    .unwrap(),
                "bootdisplay",
            )
        };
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
        let bus_master = ide_dma::Controller::find(inventory);
        let legacy_ports = [
            Resource::Ports {
                start: 0x1f0,
                count: 8,
            },
            Resource::Ports {
                start: 0x3f6,
                count: 1,
            },
            Resource::Ports {
                start: bus_master.map_or(0, |controller| controller.port),
                count: ide_protocol::PORTS,
            },
        ];
        let storage = manager
            .discover(
                "LEGACY\\IDE\\PRIMARY",
                "DEADOS\\ATA_PIO",
                &legacy_ports[..if bus_master.is_some() { 3 } else { 2 }],
            )
            .unwrap();
        let display_owner = manager.start(display, registry, display_service, || {
            let panel = if let Some(video) = intel {
                match unsafe { video.start(boot, mapper, mode, &mut inspection) } {
                    Ok((panel, base)) => {
                        gt_base = Some(base);
                        panel_status = Some("native 1366x768 available");
                        Some(panel)
                    }
                    Err(reason) => {
                        panel_status = Some(reason);
                        bootlog::line(format_args!("deados: Intel LVDS skipped: {reason}"));
                        // No register was written. Release the reservations
                        // so the original firmware plane can be bound.
                        return Ok(None);
                    }
                }
            } else {
                None
            };
            let gpu = if let Some(video) = virtio {
                match unsafe { video.start(boot, mapper, mode, memory) } {
                    Ok(gpu) => Some(gpu),
                    Err(reason) => {
                        bootlog::line(format_args!("deados: VirtIO-GPU skipped: {reason}"));
                        return Ok(None);
                    }
                }
            } else {
                None
            };
            Ok(Some(unsafe { Display::claim(mode, screen, bochs, panel, gpu) }))
        });
        if virtio.is_some() && matches!(display_owner, Ok(None)) {
            manager.probe_failure(display, 0xc0000185).expect("rolled back display");
        }
        report(&manager, display);
        // Configuration failures precede reservation and device access.
        // Leave the PCI node visible with its failure and bind the fixed
        // firmware plane independently. Never take over a partial start.
        let (display, mut display_owner) = match display_owner {
            Ok(Some(owner)) => (display, owner),
            Ok(None) | Err(Error::Disabled | Error::Configuration)
                if bochs.is_some() || intel.is_some() || virtio.is_some() => {
                let fixed = manager
                    .discover("FIRMWARE\\FRAMEBUFFER\\0", "DEADOS\\BOOTDISPLAY", &resources[..1])
                    .expect("firmware display node");
                let started = manager.start(fixed, registry, "bootdisplay", || {
                    Ok(Some(unsafe { Display::claim(mode, screen, None, None, None) }))
                });
                report(&manager, fixed);
                (fixed, started.expect("configured fallback").expect("fixed display"))
            }
            _ => panic!("no configured boot display"),
        };
        display_owner.inspection = inspection;
        if display_owner.virgl() {
            manager.describe(display, "VirtIO GPU (VirGL)").expect("active 3D display");
        }
        // Normal and verbose boots use the same validated graphics path.
        // Leave the firmware-only recovery entry and CPU checkpoint alone.
        if software {
            bootlog::line(format_args!("deados: software graphics requested"));
        } else if let (Some(video), Some(base), true) = (intel, gt_base, display_owner.intel_panel()) {
            // SAFETY: the display service owns the entire permanent
            // register BAR and has validated the single LVDS plane.
            // The panel touches only display registers and reads GGTT.
            let result = unsafe { crate::drivers::intel_bcs::Blitter::start(
                base, inventory.function(video.pci), video.stolen, &mut dma, memory,
            ) };
            display_owner.install_blitter(result);
            if display_owner.blitter_ready() {
                // SAFETY: the same permanent BAR; the copy engine and the
                // RCS checkpoint searched GGTT only below 384 MiB.
                let frames = unsafe { crate::drivers::intel_bcs::Frames::start(base, memory) };
                display_owner.install_frames(frames);
            }
        } else {
            bootlog::line(format_args!("deados: Gen6 BLT skipped (no Intel panel owner)"));
            bootlog::line(format_args!("deados: Gen6 RCS skipped (no Intel panel owner)"));
        }
        display_owner.panel_status = panel_status.or(intel.map(|_| "Intel panel service unavailable"));
        bootlog::line(format_args!(
            "deados: boot: initializing i8042 keyboard/mouse"
        ));
        let elitebook_lpc = crate::drivers::elitebook::matches(inventory);
        let input_owner = manager.start(input, registry, "i8042", || {
            Controller::initialize(elitebook_lpc).map(Some)
        });
        report(&manager, input);
        let input_owner = match input_owner {
            Ok(owner) => owner,
            Err(error) => {
                bootlog::line(format_args!(
                    "deados: boot: continuing without PS/2 input ({error:?})"
                ));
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
            Ok(mut disk) => {
                if let (Some(disk), Some(controller)) = (&mut disk, bus_master) {
                    // SAFETY: the started node reserves both port ranges, and
                    // no driver claims the primary IDE interrupt line.
                    match unsafe { disk.enable_dma(controller, &mut dma, memory) } {
                        Ok(()) => {
                            manager
                                .describe(storage, "Primary ATA controller (bus-master DMA)")
                                .expect("started ATA node");
                            bootlog::line(format_args!("deados: legacy ATA uses DMA"));
                        }
                        Err(reason) => bootlog::line(format_args!(
                            "deados: legacy ATA uses programmed I/O: {reason}"
                        )),
                    }
                }
                disk
            }
            Err(Error::Disabled) => None,
            Err(e) => {
                bootlog::line(format_args!(
                    "deados: boot: continuing without legacy ATA ({e:?})"
                ));
                None
            }
        };
        let mut usb = None;
        let mut sd = None;
        let mut ehci = [const { None }; ehci::HOSTS];
        let ehci_usb = ehci::enabled(boot.command());
        let mut audio = None;
        let mut networks = [const { None }; deados_abi::NETWORK_LIMIT];
        let mut wlan = deados_abi::WlanInventoryV2::default();
        let mut wlan_startup = [iwl6300::Snapshot::default(); deados_abi::WLAN_LIMIT];
        let mut radios = [const { None }; deados_abi::WLAN_LIMIT];
        let firmware = wlan_firmware(boot);
        let mut external = core::array::from_fn(|_| None);
        let mut external_ids = [None; DISKS];
        let mut slot = 0;
        let mut unbound = 0;
        bootlog::line(format_args!("deados: boot: matching PCI inventory"));
        for record in inventory.records() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: PCI {:04x}:{:02x}:{:02x}.{} {:04x}:{:04x} class={:02x}{:02x}{:02x} irq={:?} bars={:?} bridge={:?} ecam={} caps={:?}",
                record.address.segment,
                record.address.bus,
                record.address.device,
                record.address.function,
                record.vendor,
                record.device_id,
                record.class,
                record.subclass,
                record.interface,
                record.interrupt,
                record.bars,
                record.bridge_buses,
                record.extended_config,
                record.capabilities
            );
            if bochs.is_some_and(|video| video.pci().address == record.address)
                || intel.is_some_and(|video| video.pci.address == record.address)
                || virtio.is_some_and(|video| video.pci.address == record.address)
            {
                continue;
            }
            if let Some(model) = intel_gigabit::Model::from_record(record) {
                if let Some(port) = networks.iter_mut().find(|port| port.is_none()) {
                    if let Some(adapter) = intel_gigabit::Adapter::from_record(record, inventory) {
                        let id = manager.discover_pci(record, &[Resource::Memory {
                            start: adapter.base, bytes: intel_gigabit::BAR_BYTES,
                        }]).unwrap();
                        let result = manager.start(id, registry, model.service(), || {
                            let mapping = unsafe { mapper.map_bar(boot, adapter.bar, intel_gigabit::BAR_BYTES) };
                            mapping.and_then(|mapping| intel_gigabit::IntelGigabit::start(adapter, mapping, &mut dma, memory))
                                .map(|nic| Some(Network::intel(nic)))
                                .map_err(|error| {
                                    bootlog::line(format_args!("deados: {} start failed: {error}", model.name()));
                                    0xc0000185
                                })
                        });
                        if manager.device(id).unwrap().state == State::Discovered {
                            manager.resource_failure(id).unwrap();
                        }
                        report(&manager, id);
                        if let Ok(Some(owner)) = result {
                            *port = Some((Some(id), owner));
                        }
                        continue;
                    }
                    let id = manager.discover_pci(record, &[]).unwrap();
                    manager.resource_failure(id).unwrap();
                    report(&manager, id);
                    continue;
                }
            }
            if record.matches(0x10ec, 0x8139, 0x0200)
                && let Some(port) = networks.iter_mut().find(|port| port.is_none())
            {
                if let Some(adapter) = Adapter::from_record(record, inventory) {
                    let id = manager
                        .discover_pci(
                            record,
                            &[Resource::Ports {
                                start: adapter.port,
                                count: 256,
                            }],
                        )
                        .unwrap();
                    match manager.start(id, registry, "rtl8139", || {
                        unsafe { Rtl8139::start(adapter, &mut dma, memory) }
                            .map(|nic| Some(Network::new(nic)))
                    }) {
                        Ok(owner) => {
                            *port = owner.map(|owner| (Some(id), owner));
                        },
                        Err(error) => {
                            if manager.device(id).unwrap().state == State::Discovered {
                                manager.resource_failure(id).unwrap();
                            }
                            let _ = writeln!(
                                Serial::emergency(),
                                "deados: optional RTL8139 start failed: {error:?}"
                            );
                        }
                    }
                    report(&manager, id);
                    continue;
                }
                let id = manager.discover_pci(record, &[]).unwrap();
                manager.resource_failure(id).unwrap();
                report(&manager, id);
                continue;
            }
            if record.vendor == 0x1af4 && record.device_id == 0x1001 && slot < DISKS {
                if let Some(adapter) = virtblk::Adapter::from_record(record, inventory) {
                    let id = manager
                        .discover_pci(
                            record,
                            &[Resource::Ports {
                                start: adapter.port,
                                count: 32,
                            }],
                        )
                        .unwrap();
                    external_ids[slot] = Some(id);
                    match manager.start(id, registry, "virtblk", || {
                        unsafe { virtblk::Disk::start(adapter, slot, &mut dma, memory) }
                            .map(|disk| Some(Disk::Virtio(disk)))
                            .map_err(|_| 0xc0000185)
                    }) {
                        Ok(owner) => external[slot] = owner,
                        Err(error) => {
                            if manager.device(id).unwrap().state == State::Discovered {
                                manager.resource_failure(id).unwrap();
                            }
                            let _ = writeln!(
                                Serial::emergency(),
                                "deados: virtblk start failed {error:?}"
                            );
                        }
                    }
                    slot += 1;
                    report(&manager, id);
                    continue;
                }
                let id = manager.discover_pci(record, &[]).unwrap();
                manager.resource_failure(id).unwrap();
                report(&manager, id);
                continue;
            }
            if sd.is_none() && sdhci::matches(record, inventory.function(record)) {
                let bytes = sdhci::BAR_BYTES;
                let Some(pci::Bar::Memory { base, wide: false, prefetch: false }) =
                    record.bars[0].filter(|b| matches!(b, pci::Bar::Memory { base, .. }
                        if *base != 0 && *base % bytes == 0))
                else {
                    let id = manager.discover_pci(record, &[]).unwrap();
                    manager.resource_failure(id).unwrap();
                    report(&manager, id);
                    continue;
                };
                let resource = Resource::Memory { start: base, bytes };
                let id = manager.discover_pci(record, &[resource]).unwrap();
                let result = manager.start_pci_class(id, registry, "sdhci", || {
                    // SAFETY: single BSP startup and exclusive ownership of the matched BAR.
                    unsafe {
                        mapper.map(boot, base, bytes)
                            .and_then(|regs| sdhci::Host::start(record, inventory.function(record), regs))
                    }
                    .map(Some)
                    .map_err(|error| {
                        let _ = writeln!(Serial::emergency(), "deados: SDHCI start failed {error}");
                        0xc0000185
                    })
                });
                if manager.device(id).unwrap().state == State::Discovered {
                    manager.resource_failure(id).unwrap();
                }
                report(&manager, id);
                if let Ok(Some(host)) = result {
                    sd = Some((id, host));
                }
                continue;
            }
            if ehci_usb && let Some(index) = ehci.iter().position(Option::is_none)
                && let Some(bytes) = ehci::bar_bytes(record, inventory.function(record))
            {
                let Some(pci::Bar::Memory { base, wide: false, prefetch: false }) =
                    record.bars[0].filter(|b| matches!(b, pci::Bar::Memory { base, .. }
                        if *base != 0 && *base % bytes == 0))
                else {
                    let id = manager.discover_pci(record, &[]).unwrap();
                    manager.resource_failure(id).unwrap();
                    report(&manager, id);
                    continue;
                };
                let resource = Resource::Memory { start: base, bytes };
                let id = manager.discover_pci(record, &[resource]).unwrap();
                let result = manager.start_pci_class(id, registry, "usbehci", || {
                    // SAFETY: this matched controller owns the reserved BAR.
                    let regs = unsafe { mapper.map(boot, base, bytes) };
                    regs.and_then(|m| {
                        ehci::Controller::start(record, inventory.function(record), m, &mut dma, memory)
                    })
                    .map(Some)
                    .map_err(|error| {
                        let _ = writeln!(Serial::emergency(), "deados: EHCI start failed {error}");
                        0xc0000185
                    })
                });
                if manager.device(id).unwrap().state == State::Discovered {
                    manager.resource_failure(id).unwrap();
                }
                report(&manager, id);
                if let Ok(Some(owner)) = result {
                    // SAFETY: this BSP startup slot is assigned once.
                    ehci[index] = Some((id, unsafe { ehci::Host::install(index, owner) }));
                }
                continue;
            }
            if usb.is_none() && let Some(bytes) = xhci::bar_bytes(record) {
                let Some(pci::Bar::Memory { base, wide: true, prefetch: false }) =
                    record.bars[0].filter(|b| matches!(b, pci::Bar::Memory { base, .. }
                        if *base != 0 && *base % bytes == 0))
                else {
                    let id = manager.discover_pci(record, &[]).unwrap();
                    manager.resource_failure(id).unwrap();
                    report(&manager, id);
                    continue;
                };
                let resource = Resource::Memory { start: base, bytes };
                let id = manager.discover_pci(record, &[resource]).unwrap();
                let result = manager.start_pci_class(id, registry, "usbxhci", || {
                    // SAFETY: this matched controller owns the reserved BAR.
                    let regs = unsafe { mapper.map(boot, base, bytes) };
                    regs.and_then(|m| {
                        xhci::Controller::start(record, inventory.function(record), m, &mut dma, memory)
                    })
                    .map(Some)
                    .map_err(|error| {
                        let _ = writeln!(Serial::emergency(), "deados: xHCI start failed {error}");
                        0xc0000185
                    })
                });
                if manager.device(id).unwrap().state == State::Discovered {
                    manager.resource_failure(id).unwrap();
                }
                report(&manager, id);
                if let Ok(Some(owner)) = result {
                    // SAFETY: this is the one successful xHCI start on the BSP.
                    usb = Some((id, unsafe { xhci::Host::install(owner) }));
                }
                continue;
            }
            if audio.is_none() && record.class == 4 && record.subclass == 3 {
                let pci = inventory.function(record);
                if let Some(profile) = hda::profile(record, pci) {
                    let Some(pci::Bar::Memory {
                        base,
                        prefetch: false,
                        ..
                    }) = record.bars[0].filter(|b| {
                        matches!(b, pci::Bar::Memory { base, .. }
                            if *base != 0 && *base % hda::BAR_BYTES == 0)
                    })
                    else {
                        let id = manager.discover_pci(record, &[]).unwrap();
                        manager.resource_failure(id).unwrap();
                        report(&manager, id);
                        continue;
                    };
                    let resource = Resource::Memory {
                        start: base,
                        bytes: hda::BAR_BYTES,
                    };
                    let id = manager.discover_pci(record, &[resource]).unwrap();
                    let result = manager.start_pci_class(id, registry, "hdaudio", || {
                        let regs = unsafe { mapper.map(boot, base, hda::BAR_BYTES) };
                        regs.and_then(|m| {
                            hda::Controller::start(profile, record, pci, m, &mut dma, memory)
                        })
                        .map(Some)
                        .map_err(|error| {
                            let _ =
                                writeln!(Serial::emergency(), "deados: HDA start failed {error}");
                            0xc0000185
                        })
                    });
                    if manager.device(id).unwrap().state == State::Discovered {
                        manager.resource_failure(id).unwrap();
                    }
                    report(&manager, id);
                    if let Ok(Some(owner)) = result {
                        audio = Some((id, owner));
                    }
                    continue;
                }
            }
            if ahci::matches(record) {
                continue;
            }
            let index = wlan.inventory.count as usize;
            let name = deados_kernel::drivers::wlan::observe(
                &mut wlan.inventory, record, firmware.as_ref(),
            );
            if index < radios.len() && name.is_some() && record.matches(0x8086, 0x4238, 0x0280) {
                wlan.radios[index].firmware = deados_abi::WLAN_PROBE_PROFILE;
            }
            if let Some(description) = name
                && index < radios.len()
                && let Some(adapter) = iwl6300::Adapter::from_record(record, inventory)
            {
                let id = manager.discover_pci(record, &[Resource::Memory {
                    start: adapter.base, bytes: iwl6300::BAR_BYTES,
                }]).unwrap();
                manager.describe(id, "Intel Ultimate-N 6300").unwrap();
                let radio = &mut wlan.radios[index];
                radio.firmware = deados_abi::WLAN_PROBE_PNP;
                let result = manager.start(id, registry, "iwl6300", || {
                    radio.firmware = deados_abi::WLAN_PROBE_MAP;
                    let bytes = firmware.as_ref().and_then(|fw| fw.for_device(record));
                    let mapping = unsafe { mapper.map_bar(boot, adapter.bar, iwl6300::BAR_BYTES) };
                    mapping.and_then(|m| iwl6300::Controller::start(
                        adapter, m, bytes, radio, &mut wlan_startup[index],
                        iwl6300::Test::from_command(boot.command())
                            .map(|test| (&mut dma, &mut *memory, test)),
                    )).map(Some).map_err(|error| {
                        bootlog::line(format_args!("deados: {description} start failed: {error}"));
                        0xc0000185
                    })
                });
                if manager.device(id).unwrap().state == State::Discovered {
                    manager.resource_failure(id).unwrap();
                }
                report(&manager, id);
                if let Ok(Some(owner)) = result {
                    radios[index] = Some((id, owner));
                }
                continue;
            }
            let id = manager.discover_pci(record, &[]).unwrap();
            if let Some(description) = name {
                manager.describe(id, description).expect("WLAN identity");
            }
            manager.unsupported(id).unwrap();
            unbound += 1;
        }
        let wifi_enabled = boot.command().split_ascii_whitespace().any(|a| a == "iwl6300-wifi");
        let wifi_rng = if wifi_enabled && elitebook_lpc
            && core::arch::x86_64::__cpuid(1).ecx & (1 << 30) == 0
            && radios.iter().flatten().any(|(_, radio)| radio.lab_enabled())
        {
            let generator = crate::drivers::tpm::seed(boot, mapper);
            bootlog::line(format_args!("deados: Wi-Fi TPM random ready={}", generator.is_some()));
            generator
        } else {
            None
        };
        Self::attach_usb_networks(&mut networks, &ehci);
        bootlog::line(format_args!(
            "deados: network started={} WLAN recognized={} other={} omitted={}",
            networks.iter().flatten().count(),
            wlan.inventory.devices.iter().filter(|d| d.recognized != 0).count(),
            wlan.inventory.devices[..wlan.inventory.count as usize].iter().filter(|d| d.recognized == 0).count(),
            wlan.inventory.omitted,
        ));
        // Existing VirtIO slots keep their original letters. SATA disks fill
        // the remaining slots, in controller BDF and port order.
        let mut ahci = [const { None }; crate::io::AHCI_CONTROLLERS];
        for record in inventory.records().filter(|r| ahci::matches(*r)) {
            let Some(controller_slot) = ahci.iter_mut().find(|slot| slot.is_none()) else {
                let id = manager.discover_pci(record, &[]).unwrap();
                manager.unsupported(id).unwrap();
                report(&manager, id);
                unbound += 1;
                continue;
            };
            let probe = match ahci::Probe::inspect(record, inventory, boot, mapper) {
                Ok(probe) => probe,
                Err(error) => {
                    let id = manager.discover_pci(record, &[]).unwrap();
                    manager.resource_failure(id).unwrap();
                    report(&manager, id);
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: AHCI admission refused {error}"
                    );
                    continue;
                }
            };
            let id = manager
                .discover_pci(
                    record,
                    &[Resource::Memory {
                        start: probe.base(),
                        bytes: probe.bytes,
                    }],
                )
                .unwrap();
            let result = manager.start_pci_class(id, registry, "ahci", || {
                probe.start(boot, mapper).map(Some).map_err(|error| {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: AHCI controller start failed {error}"
                    );
                    0xc0000185
                })
            });
            if manager.device(id).unwrap().state == State::Discovered {
                manager.resource_failure(id).unwrap();
            }
            report(&manager, id);
            let Ok(Some((controller, ports))) = result else {
                continue;
            };
            *controller_slot = Some((id, controller));
            for port in ports.into_iter().flatten() {
                let Some(signature) = port.signature() else {
                    continue;
                };
                let address = record.address;
                let mut name = deados_kernel::io::pnp::Identity::empty();
                write!(
                    name,
                    "AHCI\\S{:04X}B{:02X}D{:02X}F{:X}\\P{:02X}",
                    address.segment, address.bus, address.device, address.function, port.index
                )
                .unwrap();
                let hardware = if ahci::Port::is_disk(signature) {
                    "DEADOS\\AHCI_SATA_DISK"
                } else if ahci::Port::is_packet(signature) {
                    "DEADOS\\AHCI_ATAPI"
                } else {
                    "DEADOS\\AHCI_UNKNOWN"
                };
                let child = manager.discover(name.as_str(), hardware, &[]).unwrap();
                let available = external_ids.iter().position(Option::is_none);
                if !ahci::Port::is_disk(signature) || available.is_none() {
                    manager.unsupported(child).unwrap();
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: AHCI port={} unsupported signature={signature:#x} slot={available:?}",
                        port.index
                    );
                } else {
                    let slot = available.unwrap();
                    external_ids[slot] = Some(child);
                    match manager.start(child, registry, "ahcidsk", || {
                        port.start(&mut dma, memory)
                            .map(|d| Some(Disk::Ahci(d)))
                            .map_err(|error| {
                                let _ = writeln!(
                                    Serial::emergency(),
                                    "deados: AHCI port start failed {error:?}"
                                );
                                match error {
                                    storage::Error::Timeout => 0xc00000b5,
                                    storage::Error::Unsupported => 0xc00000bb,
                                    _ => 0xc0000185,
                                }
                            })
                    }) {
                        Ok(owner) => {
                            if let Some(Disk::Ahci(disk)) = owner.as_ref() {
                                if !disk.model().is_empty() {
                                    manager.describe(child, disk.model()).expect("ATA model");
                                }
                            }
                            external[slot] = owner;
                        }
                        Err(error) => {
                            let _ = writeln!(
                                Serial::emergency(),
                                "deados: AHCI disk start failed {error:?}"
                            );
                        }
                    }
                }
                report(&manager, child);
            }
        }
        bootlog::line(format_args!(
            "deados: PCI inventory functions={} unsupported={} omitted={} DMA pages={}",
            inventory.records().count(),
            unbound,
            inventory.dropped,
            dma.pages()
        ));
        (
            Self {
                manager,
                elitebook_lpc,
                display,
                dma,
                usb,
                sd,
                ehci,
                removable: Default::default(),
                audio,
                verify_mmio: None,
                interrupts: None,
                input,
                storage,
                networks,
                network_lost: false,
                wlan,
                wlan_startup,
                wifi_enabled,
                wifi_rng,
                wlan_owner: None,
                wlan_link: Default::default(),
                wlan_ip: None,
                wlan_lab: {
                    let mut lab = deados_abi::WlanLabReportV4::default();
                    lab.v3.v2.v1.slot = radios.iter()
                        .position(|port| port.as_ref().is_some_and(|(_, radio)| radio.lab_enabled()))
                        .map_or(0, |i| i as u32 + 1);
                    lab
                },
                radios,
                external,
                external_ids,
                ahci,
                partitions: unsafe { crate::io::PartitionDisks::new() },
            },
            display_owner,
            input_owner,
            disk_owner,
        )
    }
}

/// PhysicalMemory excludes every boot module from allocation through
/// shutdown. A deferred radio can retain its verified immutable image.
fn wlan_firmware(boot: &deados_bootinfo::BootInfo<'static>)
    -> Option<deados_kernel::drivers::wlan::Firmware<'static>>
{
    use crate::arch::physical;
    use deados_kernel::drivers::wlan::{Firmware, MAX_MODULE};
    let mut modules = boot.modules().filter(|m| m.command == "wlan-firmware");
    let module = modules.next()?;
    let size = module.end.checked_sub(module.start)?;
    if modules.next().is_some() || size == 0 || size > MAX_MODULE as u64
        || module.end > physical::WINDOW_BYTES || !boot.usable_range(module.start, size)
    {
        bootlog::line(format_args!("deados: WLAN firmware module rejected"));
        return None;
    }
    // SAFETY: a single, bounded immutable boot module within the direct map.
    let bytes = unsafe {
        core::slice::from_raw_parts(physical::window::<u8>(module.start), size as usize)
    };
    let firmware = Firmware::parse(bytes);
    bootlog::line(format_args!("deados: WLAN firmware integrity={}", firmware.is_some()));
    firmware
}

pub(crate) fn report(manager: &Manager<{ crate::io::DEVICE_CAPACITY }>, id: DeviceId) {
    let device = manager.device(id).unwrap();
    bootlog::line(format_args!(
        "deados: device instance={} service={} state={:?} failure={:?}",
        device.instance.as_str(),
        device.service.unwrap_or(""),
        device.state,
        device.failure
    ));
}
