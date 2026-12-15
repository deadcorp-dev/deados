//! Root-port USB storage changes, serialized on the desktop BSP.
//! Retire old letters and partition loans before admitting replacements.
use super::{DEVICE_CAPACITY, DataVolume, Devices};
use crate::{
    drivers::{
        serial::Serial,
        storage::{DATA_DISKS, Disk},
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

const _: () = assert!(VOLUME_SLOTS <= u8::BITS as usize);

#[derive(Default)]
pub(crate) struct Removable {
    bindings: [Option<Binding>; SLOTS],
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
        let (_, host) = self.usb.as_ref().ok_or(21u32)?;
        if binding.retry_at.is_some() || host.connections().0[index] != binding.connection {
            return Err(21);
        }
        storage
            .store
            .get_mut()
            .prepare_eject(binding.letters, files)?;
        host.eject(index, binding.connection).map_err(|_| 21u32)
    }

    pub(crate) fn sync_storage(
        &mut self,
        storage: &mut DataVolume,
        files: &mut SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        registry: &Registry<'static, 2>,
        now: u64,
    ) {
        let Some((_, host)) = &self.usb else { return };
        let (connections, ready) = host.connections();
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
                    self.partitions.detach_usb(slot, &mut self.manager);
                } else {
                    assert_eq!(self.external_ids[slot].take(), Some(old.id));
                    self.manager
                        .stop(old.id, || Ok(()))
                        .expect("stop USB disk node");
                }
            }
            self.manager
                .remove_child(old.id)
                .expect("remove USB disk node");
            let _ = writeln!(
                Serial::emergency(),
                "deados: USB storage removed slot={} letters={:#x}",
                index + 1,
                old.letters
            );
            *binding = None;
        }
        if !ready {
            return;
        }
        for (index, connection) in connections.into_iter().enumerate() {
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
            write!(name, "USBSTOR\\SLOT{:02}\\LUN0", index + 1).unwrap();
            let id = self
                .manager
                .discover(name.as_str(), "DEADOS\\USB_BULK_DISK", &[])
                .expect("reserved USB disk node");
            let result = self.manager.start(id, registry, "usbstor", || {
                host.open(index, connection, self.removable.fat32_writes)
                    .map(|d| Some(Disk::Usb(d)))
                    .map_err(|reason| {
                        let _ = writeln!(
                            Serial::emergency(),
                            "deados: USB storage slot={} unavailable {reason}",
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
                binding.partitioned = self.partitions.attach_usb(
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
