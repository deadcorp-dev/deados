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
pub(crate) use partitions::{BootDisk, MountDisk, PartitionDisks};
pub(crate) const DEVICE_CAPACITY: usize = crate::drivers::pci::CAPACITY
    + 3
    + AHCI_CONTROLLERS * 32
    + partitions::DISK_COUNT * deados_kernel::io::partition::CAPACITY;
pub(crate) const AHCI_CONTROLLERS: usize = 2;
const _: () = assert!(DEVICE_CAPACITY == deados_abi::DEVICE_NODE_LIMIT);
pub(crate) struct Devices {
    pub(crate) elitebook_lpc: bool,
    pub(crate) manager: Manager<DEVICE_CAPACITY>,
    pub(crate) display: DeviceId,
    pub(crate) ehci: [Option<(DeviceId, crate::drivers::ehci::Host)>; crate::drivers::ehci::HOSTS],
    pub(crate) usb: Option<(DeviceId, crate::drivers::xhci::Host)>,
    pub(crate) sd: Option<(DeviceId, crate::drivers::sdhci::Host)>,
    pub(crate) removable: removable::Removable,
    pub(crate) audio: Option<(DeviceId, crate::drivers::hda::Controller)>,
    pub(crate) dma: crate::drivers::hal::DmaPool,
    pub(crate) verify_mmio: Option<crate::drivers::hal::MmioMapping>,
    pub(crate) interrupts: Option<crate::arch::apic_irq::Fabric>,
    pub(crate) input: DeviceId,
    pub(crate) storage: DeviceId,
    // USB miniports borrow their controller. Only PCI NICs own a PnP ID.
    pub(crate) networks: [Option<(Option<DeviceId>, Network)>; deados_abi::NETWORK_LIMIT],
    /// A network left the table with its streams and lookups.
    pub(crate) network_lost: bool,
    pub(crate) wlan: deados_abi::WlanInventoryV2,
    // Snapshot survives a failed start and teardown of the MMIO owner.
    pub(crate) wlan_lab: deados_abi::WlanLabReportV4,
    pub(crate) wifi_enabled: bool,
    pub(crate) wifi_rng: Option<deados_protection::drbg::Generator>,
    pub(crate) wlan_owner: Option<u32>,
    pub(crate) wlan_link: deados_abi::WlanLink,
    pub(crate) wlan_ip: Option<deados_kernel::drivers::wlan::ipv4::Interface>,
    pub(crate) wlan_startup: [crate::drivers::iwl6300::Snapshot; deados_abi::WLAN_LIMIT],
    pub(crate) radios: [Option<(DeviceId, crate::drivers::iwl6300::Controller)>; deados_abi::WLAN_LIMIT],
    pub(crate) external: [Option<block::Disk>; block::DISKS],
    pub(crate) external_ids: [Option<DeviceId>; block::DISKS],
    pub(crate) ahci: [Option<(DeviceId, crate::drivers::ahci::Controller)>; AHCI_CONTROLLERS],
    pub(crate) partitions: PartitionDisks,
}
impl Devices {
    /// Called only during serialized boot or an explicit stopped-World service.
    pub(crate) fn resume_wlan(
        &mut self,
        index: usize,
        memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
        boot: bool,
    ) -> u32 {
        let Some(port) = self.radios.get_mut(index) else { return 87 };
        let Some((_, radio)) = port else { return 1168 };
        let report = &mut self.wlan.radios[index];
        match radio.resume(&mut self.dma, memory, report, &mut self.wlan_startup[index], boot) {
            Ok(code) => code,
            Err(error) => {
                report.firmware = deados_kernel::drivers::wlan::probe_failure(error);
                report.rf_switch = 0;
                let (id, radio) = port.take().expect("started radio");
                // Keep the reservation on a failed shutdown. No further MMIO
                // sampling or restart is permitted after this failure.
                let _ = self.manager.stop(id, || {
                    if radio.stop().is_err() {
                        report.firmware = deados_abi::WLAN_PROBE_RESTORE;
                    }
                    Err(0xc0000185)
                });
                31
            }
        }
    }

    /// One preselected controller per diagnostic boot. The history is
    /// separate from the MMIO owner so failed shutdown remains visible.
    pub(crate) fn wlan_lab_action(&mut self, action: u32, lookup: Option<&mut deados_abi::WlanLookup>,
        material: Option<deados_protection::wpa2::Material>) -> u32 {
        use deados_abi as abi;
        use deados_kernel::drivers::wlan::iwl6300::scan::{Authentication, Target};
        if self.wlan_owner.is_some() { return 170; }
        let connect = action == abi::WLAN_LAB_CONNECT_2G;
        if (connect || action == abi::WLAN_LAB_WPA2_2G) != material.is_some() { return 87; }
        let auth = connect || matches!(action, abi::WLAN_LAB_WPA2_2G | abi::WLAN_LAB_AUTH_2G | abi::WLAN_LAB_ASSOC_2G | abi::WLAN_LAB_EAPOL_2G);
        let link = matches!(action, abi::WLAN_LAB_LINK_2G | abi::WLAN_LAB_LINK_5G);
        let mut target = if let Some(request) = lookup.as_ref() {
            let Some(name) = request.name.get(..request.len as usize) else { return 87 };
            let request = match action {
                abi::WLAN_LAB_STATION_2G | abi::WLAN_LAB_STATION_5G => Target::station(name),
                abi::WLAN_LAB_AUTH_2G => Target::authenticate(name),
                abi::WLAN_LAB_ASSOC_2G => Target::associate(name),
                abi::WLAN_LAB_EAPOL_2G => Target::first_key(name),
                abi::WLAN_LAB_CONNECT_2G => material.and_then(|m| Target::connect(name, m)),
                abi::WLAN_LAB_WPA2_2G => material.and_then(|m| Target::handshake(name, m)),
                _ if link => Target::link(name),
                _ => Target::new(name),
            };
            let Some(target) = request else { return 87 };
            Some(target)
        } else { None };
        let action = match (action, target.is_some()) {
            (abi::WLAN_LAB_FIND_2G | abi::WLAN_LAB_STATION_2G | abi::WLAN_LAB_LINK_2G | abi::WLAN_LAB_AUTH_2G | abi::WLAN_LAB_ASSOC_2G | abi::WLAN_LAB_EAPOL_2G | abi::WLAN_LAB_WPA2_2G | abi::WLAN_LAB_CONNECT_2G, true) => abi::WLAN_LAB_LISTEN_2G,
            (abi::WLAN_LAB_FIND_5G | abi::WLAN_LAB_STATION_5G | abi::WLAN_LAB_LINK_5G, true) => abi::WLAN_LAB_LISTEN_5G,
            (_, true) => return 87,
            (_, false) => action,
        };
        if self.wlan_lab.v3.v2.v1.stopped != 0 { return 31; }
        let Some(index) = self.wlan_lab.v3.v2.v1.slot.checked_sub(1).map(|i| i as usize) else { return 50 };
        let Some((_, radio)) = &mut self.radios[index] else { return 1168 };
        let report = &mut self.wlan.radios[index];
        match radio.lab_action(action, report, &mut self.wlan_startup[index], &mut self.wlan_lab, target.as_mut()) {
            Ok(0) if target.is_some() => {
                if report.firmware != abi::WLAN_FW_SCAN_COMPLETE { return 1117; }
                let (Some(target), Some(out)) = (target, lookup) else { return 87 };
                if target.station_acknowledged() { out.flags |= abi::WLAN_MATCH_STATION_ACK; }
                if link {
                    out.flags |= u32::from(target.basic_rate()) << abi::WLAN_MATCH_RATE_SHIFT;
                }
                if target.management_ready() { out.flags |= abi::WLAN_MATCH_LINK_READY; }
                if auth {
                    let (state, status) = match target.authentication {
                        Authentication::Disabled => return 1117,
                        Authentication::Restricted => (abi::WLAN_AUTH_RESTRICTED, 0),
                        Authentication::NoFreshBeacon => (abi::WLAN_AUTH_NO_BEACON, 0),
                        Authentication::NoCompletion => (abi::WLAN_AUTH_NO_COMPLETION, 0),
                        Authentication::TxFailed(code) => (abi::WLAN_AUTH_TX_FAILED, u16::from(code)),
                        Authentication::NoReply => (abi::WLAN_AUTH_NO_REPLY, 0),
                        Authentication::Response(code) => (abi::WLAN_AUTH_RESPONSE, code),
                        Authentication::AssocNoCompletion => (abi::WLAN_ASSOC_NO_COMPLETION, 0),
                        Authentication::AssocNoReply => (abi::WLAN_ASSOC_NO_REPLY, 0),
                        Authentication::AssocTxFailed(code) => (abi::WLAN_ASSOC_TX_FAILED, u16::from(code)),
                        Authentication::AssocRefused(code) => (abi::WLAN_ASSOC_REFUSED, code),
                        Authentication::Associated(aid) => (abi::WLAN_ASSOC_ACCEPTED, aid),
                        Authentication::KeyTimeout(aid) => (abi::WLAN_KEY_TIMEOUT, aid),
                        Authentication::KeyTxTimeout(slot) => (abi::WLAN_KEY_TX_TIMEOUT, u16::from(slot)),
                        Authentication::KeyTxFailed(code) => (abi::WLAN_KEY_TX_FAILED, u16::from(code)),
                        Authentication::Handshake(aid) if connect => {
                            let Some(status) = radio.link_status() else { return 1117 };
                            self.wlan_link = status;
                            (abi::WLAN_ASSOC_RETAINED, aid)
                        }
                        Authentication::Handshake(aid) => (abi::WLAN_HANDSHAKE, aid),
                        Authentication::FirstKey(aid) => (abi::WLAN_FIRST_KEY, aid),
                        Authentication::NoFirstKey(aid) => (abi::WLAN_NO_FIRST_KEY, aid),
                    };
                    out.flags |= state << abi::WLAN_AUTH_SHIFT | u32::from(status) << abi::WLAN_AUTH_STATUS_SHIFT;
                }
                if target.multiple { out.flags |= abi::WLAN_MATCH_MULTIPLE; }
                if target.rejected { out.flags |= abi::WLAN_MATCH_REJECTED; }
                if let Some(ap) = target.first {
                    out.bssid = ap.bssid;
                    out.channel = ap.channel;
                    out.interval = ap.interval;
                    out.capability = ap.capability;
                    if let Some(rsn) = ap.rsn {
                        out.flags |= abi::WLAN_MATCH_RSN;
                        for (present, bit) in [
                            (rsn.group_ccmp, abi::WLAN_MATCH_GROUP_CCMP),
                            (rsn.pairwise_ccmp, abi::WLAN_MATCH_PAIRWISE_CCMP),
                            (rsn.psk, abi::WLAN_MATCH_PSK),
                            (rsn.sae, abi::WLAN_MATCH_SAE),
                            (rsn.mfpc, abi::WLAN_MATCH_MFPC),
                            (rsn.mfpr, abi::WLAN_MATCH_MFPR),
                        ] {
                            if present { out.flags |= bit; }
                        }
                    }
                }
                0
            }
            Ok(code) => code,
            Err(error) => {
                self.wlan_lab.v3.v2.v1.stopped = 1;
                report.firmware = deados_kernel::drivers::wlan::probe_failure(error);
                report.rf_switch = 0;
                let (id, radio) = self.radios[index].take().expect("lab owner");
                let _ = self.manager.stop(id, || {
                    if radio.stop().is_err() {
                        report.firmware = deados_abi::WLAN_PROBE_RESTORE;
                    }
                    Err(0xc0000185)
                });
                31
            }
        }
    }

    pub(crate) fn release_wlan(&mut self, owner: u32) -> u32 {
        if self.wlan_owner.is_some_and(|pid| pid != owner) { return 5; }
        self.service_wlan(true, 0);
        if self.wlan_lab.v3.v2.v1.stopped != 0 { 31 } else { 0 }
    }

    fn service_wlan(&mut self, disconnect: bool, now: u64) {
        use deados_abi as abi;
        if self.wlan_owner.is_none() { return; }
        let index = self.wlan_lab.v3.v2.v1.slot as usize - 1;
        let (_, radio) = self.radios[index].as_mut().expect("WLAN owner");
        // A public connection has exactly one stack, shared with sockets.
        // The development DHCP test never publishes its private client.
        let mut port = self.networks.iter_mut().find(|p| p.as_ref().is_some_and(|(_, n)| n.is_wireless()));
        let endpoint = if let Some(Some((_, network))) = port.as_deref_mut() {
            Some(network.ip.at(now))
        } else {
            self.wlan_ip.as_mut().map(|ip| ip.at(now))
        };
        match radio.service_link(disconnect, endpoint) {
            Ok(abi::WLAN_LINK_ACTIVE) => {
                self.wlan_link = radio.link_status().expect("live link");
                if let Some(Some((_, network))) = port {
                    network.update_wireless(self.wlan_link);
                }
                return;
            }
            Ok(state) => {
                self.wlan_link.state = state;
                let report = &mut self.wlan.radios[index];
                report.rf_switch = radio.switch();
                report.firmware = abi::WLAN_FW_LAB_READY;
            }
            Err(_) => {
                self.wlan_lab.v3.v2.v1.stopped = 1;
                self.wlan_link.state = abi::WLAN_LINK_STOP_FAILED;
                self.wlan.radios[index].firmware = abi::WLAN_PROBE_RESTORE;
                let (id, radio) = self.radios[index].take().expect("retiring WLAN");
                let _ = self.manager.stop(id, || {
                    let _ = radio.stop();
                    Err(0xc0000185)
                });
            }
        }
        if let Some(port) = port {
            *port = None;
            self.network_lost = true;
        }
        self.wlan_ip = None;
        self.wlan_owner = None;
    }

    pub(crate) fn stop_ehci(&mut self) {
        for (id, controller) in self.ehci.iter_mut().filter_map(Option::take) {
            self.manager
                .stop(id, || controller.stop().map_err(|_| 0xc0000185))
                .expect("EHCI DMA quiescence");
            let _ = writeln!(Serial::emergency(), "deados: EHCI halted, bus mastering disabled");
        }
    }

    /// Project the retained PnP owner state, not simulated PCI inventory.
    pub(crate) fn query(&self, index: usize) -> Option<deados_abi::DeviceQuery> {
        use deados_kernel::io::pnp::State;
        let node = self.manager.devices().nth(index)?;
        let (description, class) = match node.hardware.as_str() {
            "PCI\\VEN_1234&DEV_1111" if node.service == Some("bochsvga") => {
                ("QEMU Standard VGA (Bochs VBE)", "Display")
            }
            "PCI\\VEN_8086&DEV_0126" if node.service == Some("intelpanel") => {
                ("Intel HD Graphics (Sandy Bridge LVDS)", "Display")
            }
            "PCI\\VEN_1AF4&DEV_1050" if node.service == Some("virtiogpu") => {
                ("VirtIO GPU (2D)", "Display")
            }
            "DEADOS\\BOOTDISPLAY" => ("BasicDisplay (firmware)", "Display"),
            "DEADOS\\I8042" => ("i8042 keyboard and mouse controller", "System"),
            "DEADOS\\DISK_PARTITION" => ("Disk partition (unmounted)", "Volume"),
            "DEADOS\\AHCI_SATA_DISK" => ("SATA disk", "DiskDrive"),
            "DEADOS\\SD_MEMORY_CARD" => ("SD memory card", "DiskDrive"),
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
        memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
        input: &mut Option<Controller>,
        storage: Option<&mut DataVolume>,
        mut paging: Option<&mut PagingDevice>,
    ) {
        if let Some((id, audio)) = self.audio.take() {
            self.manager
                .stop(id, || audio.stop().map_err(|_| 0xc0000185))
                .expect("audio DMA quiescence");
        }
        self.service_wlan(true, 0);
        for (id, radio) in self.radios.iter_mut().filter_map(Option::take) {
            if self.manager.stop(id, || radio.stop().map_err(|_| 0xc0000185)).is_err() {
                let _ = writeln!(Serial::emergency(), "deados: WLAN PCI restore failed");
            }
        }
        for (id, mut net) in self.networks.iter_mut().filter_map(Option::take) {
            if let Some(id) = id {
                self.manager.stop(id, || net.stop()).expect("network DMA quiescence");
            }
            // EHCI halts both schedules and revokes DMA in stop_ehci below.
        }
        let mut mounted_partitions = 0;
        if let Some(storage) = storage {
            // A failed C: must not keep the other volumes from being flushed
            // or the remaining devices from being stopped.
            if storage.store.borrow().has_boot()
                && let Err(error) = storage.store.get_mut().retire_boot()
            {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: C: shutdown flush failed {error:?}"
                );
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
        if !self.partitions.owns_legacy()
            && self.manager.device(self.storage)
                .is_ok_and(|d| d.state == deados_kernel::io::pnp::State::Started)
        {
            self.manager.stop(self.storage, || Ok(())).expect("legacy ATA retirement");
        }
        self.partitions
            .retire(mounted_partitions, &mut self.manager);
        self.stop_ehci();
        if let Some((id, sd)) = self.sd.take() {
            self.manager
                .stop(id, || {
                    sd.stop();
                    Ok(())
                })
                .expect("SD controller shutdown");
        }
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
                display.shutdown(memory).then_some(()).ok_or(0xc0000185)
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
    pub(crate) fn preferred_network(&self) -> Option<usize> {
        self.networks.iter().enumerate()
            .filter_map(|(i, slot)| slot.as_ref().map(|(_, net)| (net.priority(), i)))
            .min().map(|(_, i)| i)
    }

    pub(crate) fn attach_usb_networks(
        networks: &mut [Option<(Option<DeviceId>, Network)>],
        controllers: &[Option<(DeviceId, crate::drivers::ehci::Host)>],
    ) {
        for (_, host) in controllers.iter().flatten() {
            if let Some(slot) = networks.iter_mut().find(|s| s.is_none())
                && let Some(nic) = host.take_ethernet()
            {
                *slot = Some((None, Network::usb(nic)));
            }
        }
    }

    pub(crate) fn pump_network(&mut self, now: u64, seed: u64) {
        Self::attach_usb_networks(&mut self.networks, &self.ehci);
        self.service_wlan(false, now);
        // Preserve interface indices across faults. A failed port never
        // takes down another client or its lease.
        for slot in &mut self.networks {
            let Some((_, network)) = slot else { continue };
            if let Err(error) = network.pump(now, seed) {
                let (id, mut network) = slot.take().unwrap();
                self.network_lost = true;
                // Detach already unlinked the old queues. A replacement
                // can be running on the same address by this point.
                if network.removed() {
                    let _ = writeln!(Serial::emergency(), "deados: {} removed", network.name());
                    continue;
                }
                let status = network.stop().err().unwrap_or(error);
                if let Some(id) = id {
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
