//! USB and SD storage changes, serialized on the desktop BSP.
//! Retire old letters and partition loans before admitting replacements.
use super::{DEVICE_CAPACITY, DataVolume, Devices};
use crate::{
    drivers::{
        ehci, sdhci,
        serial::Serial,
        storage::{DATA_DISKS, Disk},
        xhci,
    },
    init::files::SystemVolume,
};
use core::fmt::Write;
use deados_kernel::{
    drivers::xhci_protocol::SLOTS,
    io::{
        foreign::VOLUME_SLOTS,
        partition::CAPACITY,
        pnp::{DeviceId, Identity},
    },
    memory::PhysicalMemory,
    registry::Registry,
};

// Keep USB slot numbers stable. Only USB bindings feed the tray icon.
const SD_SLOT: usize = SLOTS + ehci::HOSTS * ehci::DRIVES;
const TOTAL: usize = SD_SLOT + 1;

#[derive(Clone, Copy)]
enum Source<'a> {
    Xhci(&'a xhci::Host, usize),
    Ehci(&'a ehci::Host, usize),
    Sd(&'a sdhci::Host),
}
impl Source<'_> {
    fn open(self, connection: u64, writes: bool) -> Result<Disk, &'static str> {
        match self {
            Self::Sd(h) => h.open(connection).map(Disk::Sd),
            Self::Xhci(h, i) => h.open(i, connection, writes).map(Disk::Usb),
            Self::Ehci(h, i) => h.open(i, connection, writes).map(Disk::Ehci),
        }
    }
    fn eject(self, connection: u64) -> Result<(), &'static str> {
        match self {
            Self::Sd(h) => h.eject(connection),
            Self::Xhci(h, i) => h.eject(i, connection),
            Self::Ehci(h, i) => h.eject(i, connection),
        }
    }
}

fn sources<'a>(
    now: Option<u64>,
    sd: &'a Option<(DeviceId, sdhci::Host)>,
    usb: &'a Option<(DeviceId, xhci::Host)>,
    ehci: &'a [Option<(DeviceId, ehci::Host)>; ehci::HOSTS],
) -> ([u64; TOTAL], [Option<Source<'a>>; TOTAL]) {
    let mut connections = [0; TOTAL];
    let mut ready = [None; TOTAL];
    if let Some((_, host)) = usb {
        let (slots, idle) = host.connections();
        connections[..SLOTS].copy_from_slice(&slots);
        // Only opening a disk needs the control pipe. Eject invalidates the loan.
        if idle || now.is_none() {
            for (i, entry) in ready[..SLOTS].iter_mut().enumerate() {
                *entry = Some(Source::Xhci(host, i));
            }
        }
    }
    for (n, controller) in ehci.iter().enumerate() {
        let Some((_, host)) = controller else {
            continue;
        };
        for (i, address) in host.connections().into_iter().enumerate() {
            let at = SLOTS + n * ehci::DRIVES + i;
            connections[at] = address;
            ready[at] = Some(Source::Ehci(host, i));
        }
    }
    if let Some((_, host)) = sd {
        connections[SD_SLOT] = host.connection(now);
        ready[SD_SLOT] = Some(Source::Sd(host));
    }
    (connections, ready)
}

const _: () = assert!(VOLUME_SLOTS <= u8::BITS as usize);

#[derive(Default)]
pub(crate) struct Removable {
    bindings: [Option<Binding>; TOTAL],
    pub(crate) notify: bool,
    pub(crate) fat32_writes: bool,
}

#[derive(Clone, Copy)]
struct Binding {
    connection: u64,
    id: DeviceId,
    // Failed starts own only their diagnostic node.
    disk: Option<usize>,
    partitioned: bool,
    letters: u8,
    retry_at: Option<u64>,
}

impl Devices {
    pub(crate) fn mounted_usb_drives(&self, storage: &DataVolume) -> u32 {
        // A binding can own unrecognized media or a disconnected volume
        // retained by an open mapping. Only advertise live mounts.
        let slots = self.removable.bindings[..SD_SLOT]
            .iter()
            .flatten()
            .filter(|binding| binding.retry_at.is_none())
            .fold(0u8, |mask, binding| mask | binding.letters);
        let store = storage.store.borrow();
        let mut drives = 0;
        for i in 0..VOLUME_SLOTS {
            if slots & (1 << i) != 0 && store.mounted(u16::from(b'D') + i as u16) {
                drives |= 1 << (usize::from(b'D' - b'A') + i);
            }
        }
        drives
    }

    pub(crate) fn sd_letter(&self, letter: u64) -> bool {
        let n = letter.wrapping_sub(u64::from(b'D'));
        n < VOLUME_SLOTS as u64
            && self.removable.bindings[SD_SLOT].is_some_and(|b| b.letters & (1 << n) != 0)
    }

    pub(crate) fn eject_storage(
        &mut self,
        storage: &mut DataVolume,
        files: &SystemVolume,
        letter: u64,
    ) -> Result<(), u32> {
        let n = letter.wrapping_sub(u64::from(b'D'));
        if n >= VOLUME_SLOTS as u64 {
            return Err(50);
        }
        let (index, binding) = self
            .removable
            .bindings
            .iter()
            .enumerate()
            .find_map(|(i, b)| b.filter(|b| b.letters & (1 << n) != 0).map(|b| (i, b)))
            .ok_or(50u32)?;
        let (connections, sources) = sources(None, &self.sd, &self.usb, &self.ehci);
        let source = sources[index].ok_or(21u32)?;
        if binding.retry_at.is_some() || connections[index] != binding.connection {
            return Err(21);
        }
        storage
            .store
            .get_mut()
            .prepare_eject(binding.letters, files)?;
        source.eject(binding.connection).map_err(|_| 21u32)
    }

    pub(crate) fn sync_storage(
        &mut self,
        storage: &mut DataVolume,
        files: &mut SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        registry: &Registry<'static, 2>,
        now: u64,
    ) {
        let (connections, ready) = sources(Some(now), &self.sd, &self.usb, &self.ehci);
        let stores = storage.store.get_mut();
        for (index, binding) in self.removable.bindings.iter_mut().enumerate() {
            let Some(old) = binding.as_mut() else {
                continue;
            };
            if old.connection == connections[index] {
                continue;
            }
            if let Some(retry) = old.retry_at {
                if now < retry {
                    continue;
                }
            } else {
                self.removable.notify = true;
            }
            if let Some(slot) = old.disk {
                if !stores.withdraw(old.letters, files, &mut storage.cache, memory) {
                    // A long-lived mapping can pin the old volume. Avoid
                    // walking every file on every desktop poll while it does.
                    old.retry_at = Some(now.saturating_add(100));
                    continue;
                }
                if old.partitioned {
                    self.partitions.detach_removable(slot, &mut self.manager);
                } else {
                    assert_eq!(self.external_ids[slot].take(), Some(old.id));
                    self.manager
                        .stop(old.id, || Ok(()))
                        .expect("stop removable disk node");
                }
            }
            self.manager
                .remove_child(old.id)
                .expect("remove removable disk node");
            let _ = writeln!(
                Serial::emergency(),
                "deados: {} storage removed slot={} letters={:#x}",
                if index == SD_SLOT { "SD" } else { "USB" },
                index + 1,
                old.letters
            );
            *binding = None;
        }
        for (index, connection) in connections.into_iter().enumerate() {
            let Some(source) = ready[index] else { continue };
            if connection == 0 || self.removable.bindings[index].is_some() {
                continue;
            }
            let occupied = stores.occupied();
            let Some(slot) = (0..DATA_DISKS).find(|&n| {
                self.external_ids[n].is_none()
                    && self.partitions.available(n)
                    && occupied & (1 << n) == 0
            }) else {
                break;
            };
            if self.manager.devices().count() + CAPACITY >= DEVICE_CAPACITY {
                break;
            }
            let mut name = Identity::empty();
            let (hardware, service, kind) = if index == SD_SLOT {
                write!(name, "SD\\SLOT01").unwrap();
                ("DEADOS\\SD_MEMORY_CARD", "sdstor", "SD")
            } else {
                write!(name, "USBSTOR\\SLOT{:02}\\LUN0", index + 1).unwrap();
                ("DEADOS\\USB_BULK_DISK", "usbstor", "USB")
            };
            let id = self
                .manager
                .discover(name.as_str(), hardware, &[])
                .expect("reserved removable disk node");
            let result = self.manager.start(id, registry, service, || {
                source
                    .open(connection, self.removable.fat32_writes)
                    .map(Some)
                    .map_err(|reason| {
                        let _ = writeln!(
                            Serial::emergency(),
                            "deados: {kind} storage slot={} unavailable {reason}",
                            index + 1
                        );
                        0xc0000185
                    })
            });
            crate::init::devices::report(&self.manager, id);
            let mut binding = Binding {
                connection,
                id,
                disk: None,
                partitioned: false,
                letters: 0,
                retry_at: None,
            };
            if let Ok(Some(disk)) = result {
                let mut slots = [const { None }; VOLUME_SLOTS];
                binding.disk = Some(slot);
                binding.partitioned = self.partitions.attach_removable(
                    slot,
                    disk,
                    id,
                    &mut self.manager,
                    registry,
                    occupied,
                    &mut slots,
                );
                if !binding.partitioned {
                    self.external_ids[slot] = Some(id);
                }
                binding.letters = stores.attach(
                    slots,
                    &mut self.partitions,
                    &mut self.manager,
                    files,
                    &mut storage.cache,
                    memory,
                    storage.scratch,
                );
            }
            self.removable.bindings[index] = Some(binding);
            self.removable.notify = true;
        }
    }
}
