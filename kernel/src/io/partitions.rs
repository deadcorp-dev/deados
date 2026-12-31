//! Boot partition discovery and physical-disk lifetime. Partition-bearing
//! or ambiguous media never enter the writable whole-device mount or paging
//! paths. Eligible data extents may loan a bounded logical volume.
use super::{DEVICE_CAPACITY, DataVolume, Devices};
use crate::drivers::{
    serial::Serial,
    storage::{Ata, DISKS, Disk},
};
use core::{cell::RefCell, fmt::Write};
use deados_abi::{self as abi, InstallTarget};
use deados_kernel::io::install::{self, CopyJob, Image, Snapshot};
use deados_kernel::{
    io::{
        foreign::{self, Format, Layout},
        fs,
        partition::{
            self, CAPACITY, Copies, Kind, ReadOnly, Scheme, SharedReadOnly, SharedWritable, Table,
        },
        pnp::{DeviceId, Identity, Manager, State},
        storage::{Block, Error, SECTOR},
    },
    registry::Registry,
};

pub(crate) const DISK_COUNT: usize = DISKS + 1; // legacy ATA and external slots
struct Child {
    id: DeviceId,
    layout: Option<Layout>,
    letter: Option<u16>,
}
enum Discovery {
    Valid {
        table: Table,
        children: [Option<Child>; CAPACITY],
    },
    Rejected {
        error: Error,
        node: DeviceId,
    },
}
const _: () = assert!(abi::INSTALL_TARGETS == DISKS);
pub(crate) struct PartitionDisks {
    media: Option<&'static [u8]>,
    targets: [Option<(InstallTarget, Snapshot)>; abi::INSTALL_TARGETS],
    copying: Option<(InstallTarget, CopyJob<'static>)>,
    inventory: [Option<Discovery>; DISK_COUNT],
    parents: [Option<DeviceId>; DISK_COUNT],
    bank: &'static [RefCell<Option<PhysicalDisk>>; DISK_COUNT],
}
// Static backing gives logical volume loans stable addresses across the
// boot-to-World move. Only the stopped BSP may access these non-Sync cells;
// the sole PartitionDisks owner installs and retires their contents once.
static mut PARTITION_BANK: [RefCell<Option<PhysicalDisk>>; DISK_COUNT] =
    [const { RefCell::new(None) }; DISK_COUNT];
pub(crate) enum PhysicalDisk {
    Ata(Ata),
    External(Disk),
}
impl Block for PhysicalDisk {
    fn sectors(&self) -> u64 {
        match self {
            Self::Ata(d) => d.sectors(),
            Self::External(d) => d.sectors(),
        }
    }
    fn read(&mut self, lba: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
        match self {
            Self::Ata(d) => d.read(lba, out),
            Self::External(d) => d.read(lba, out),
        }
    }
    fn read_sectors(&mut self, lba: u64, out: &mut [u8]) -> Result<(), Error> {
        match self {
            Self::Ata(d) => d.read_sectors(lba, out),
            Self::External(d) => d.read_sectors(lba, out),
        }
    }
    // Only a `SharedWritable` partition view writes, after its range check.
    fn write(&mut self, lba: u64, data: &[u8; SECTOR]) -> Result<(), Error> {
        match self {
            Self::Ata(d) => d.write(lba, data),
            Self::External(d) => d.write(lba, data),
        }
    }
    fn write_sectors(&mut self, lba: u64, data: &[u8]) -> Result<(), Error> {
        match self {
            Self::Ata(d) => d.write_sectors(lba, data),
            Self::External(d) => d.write_sectors(lba, data),
        }
    }
    fn replacement_pages(&self) -> usize {
        match self {
            Self::Ata(_) => 1,
            Self::External(d) => d.replacement_pages(),
        }
    }
    fn stage_write_sectors(&mut self, lba: u64, data: &[u8]) -> Result<(), Error> {
        match self {
            Self::Ata(_) => Err(Error::Unsupported),
            Self::External(d) => d.stage_write_sectors(lba, data),
        }
    }
    fn complete_staged_writes(&mut self) -> Result<(), Error> {
        match self {
            Self::Ata(_) => Ok(()),
            Self::External(d) => d.complete_staged_writes(),
        }
    }
    fn abort_staged_writes(&mut self) {
        if let Self::External(d) = self {
            d.abort_staged_writes();
        }
    }
    fn flush(&mut self) -> Result<(), Error> {
        match self {
            Self::Ata(d) => d.flush(),
            Self::External(d) => d.flush(),
        }
    }
}
/// DOSFS uses synchronous writes, with a flush before each root switch.
/// Only installed stores borrow a partition. Legacy images own their ATA disk.
pub(crate) enum BootDisk {
    Legacy(Ata),
    Installed(DeviceId, SharedWritable<'static, PhysicalDisk>),
}
macro_rules! boot_block {
    ($this:expr, $d:ident => $call:expr) => {
        match $this {
            BootDisk::Legacy($d) => $call,
            BootDisk::Installed(_, $d) => $call,
        }
    };
}
impl Block for BootDisk {
    fn sectors(&self) -> u64 {
        boot_block!(self, d => d.sectors())
    }
    fn media_offset(&self) -> u64 {
        boot_block!(self, d => d.media_offset())
    }
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
        boot_block!(self, d => d.read(sector, out))
    }
    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), Error> {
        boot_block!(self, d => d.read_sectors(sector, out))
    }
    fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), Error> {
        boot_block!(self, d => d.write(sector, data))
    }
    fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), Error> {
        boot_block!(self, d => d.write_sectors(sector, data))
    }
    // Every write still completes before the next one, in larger requests.
    fn replacement_pages(&self) -> usize {
        8
    }
    fn flush(&mut self) -> Result<(), Error> {
        boot_block!(self, d => d.flush())
    }
}
/// All logical volume I/O routes through this transport-independent owner.
/// Partition views confine every request to their range.
pub(crate) enum MountDisk {
    Whole(Disk),
    UsbPartition {
        id: DeviceId,
        view: Disk,
    },
    Partition {
        id: DeviceId,
        view: SharedReadOnly<'static, PhysicalDisk>,
    },
    WritablePartition {
        id: DeviceId,
        view: SharedWritable<'static, PhysicalDisk>,
    },
}
macro_rules! block {
    ($this:expr,$d:ident=>$call:expr) => {
        match $this {
            MountDisk::Whole($d) => $call,
            MountDisk::Partition { view: $d, .. } => $call,
            MountDisk::WritablePartition { view: $d, .. } => $call,
            MountDisk::UsbPartition { view: $d, .. } => $call,
        }
    };
}
impl MountDisk {
    pub(crate) fn partition(&self) -> Option<DeviceId> {
        match self {
            Self::Partition { id, .. }
            | Self::WritablePartition { id, .. }
            | Self::UsbPartition { id, .. } => Some(*id),
            _ => None,
        }
    }
    pub(crate) fn writable(&self) -> bool {
        match self {
            Self::Whole(d) => d.writable(),
            Self::UsbPartition { view, .. } => view.writable(),
            Self::WritablePartition { .. } => true,
            Self::Partition { .. } => false,
        }
    }
    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        match self {
            Self::Whole(d) => d.stop(),
            Self::Partition { .. } | Self::WritablePartition { .. } | Self::UsbPartition { .. } => {
                Err(Error::Unsupported)
            }
        }
    }
}
impl Block for MountDisk {
    fn sectors(&self) -> u64 {
        block!(self,d=>d.sectors())
    }
    fn media_offset(&self) -> u64 {
        block!(self,d=>d.media_offset())
    }
    fn read(&mut self, lba: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
        block!(self,d=>d.read(lba,out))
    }
    fn read_sectors(&mut self, lba: u64, out: &mut [u8]) -> Result<(), Error> {
        block!(self,d=>d.read_sectors(lba,out))
    }
    fn write(&mut self, lba: u64, data: &[u8; SECTOR]) -> Result<(), Error> {
        block!(self,d=>d.write(lba,data))
    }
    fn write_sectors(&mut self, lba: u64, data: &[u8]) -> Result<(), Error> {
        block!(self,d=>d.write_sectors(lba,data))
    }
    fn replacement_pages(&self) -> usize {
        block!(self,d=>d.replacement_pages())
    }
    fn stage_write_sectors(&mut self, lba: u64, data: &[u8]) -> Result<(), Error> {
        block!(self,d=>d.stage_write_sectors(lba,data))
    }
    fn complete_staged_writes(&mut self) -> Result<(), Error> {
        block!(self,d=>d.complete_staged_writes())
    }
    fn abort_staged_writes(&mut self) {
        block!(self,d=>d.abort_staged_writes())
    }
    fn flush(&mut self) -> Result<(), Error> {
        block!(self,d=>d.flush())
    }
}
impl PartitionDisks {
    /// SAFETY: single boot invocation on the BSP before any runtime work.
    pub(crate) unsafe fn new() -> Self {
        let bank = unsafe { &*(&raw const PARTITION_BANK) };
        assert!(bank.iter().all(|cell| cell.borrow().is_none()));
        Self {
            media: None,
            targets: [const { None }; abi::INSTALL_TARGETS],
            copying: None,
            inventory: [const { None }; DISK_COUNT],
            parents: [None; DISK_COUNT],
            bank,
        }
    }
    pub(crate) fn set_installer(&mut self, source: &'static [u8]) {
        if Image::parse(source, 32).is_some() && Image::parse(source, 16).is_some() {
            self.media = Some(source);
        }
    }
    pub(crate) fn installing(&self) -> bool {
        self.copying.is_some()
    }
    pub(crate) fn live(&self) -> bool {
        self.media.is_some()
    }
    fn record_target(&mut self, index: usize, transport: u32, disk: &mut impl Block) -> bool {
        if !self.live() || index >= self.targets.len() {
            return false;
        }
        let Ok(snapshot) = Snapshot::read(disk) else {
            return false;
        };
        let target = InstallTarget {
            slot: index as u32,
            sectors: disk.sectors(),
            transport,
            ..InstallTarget::default()
        };
        self.targets[index] = Some((target, snapshot));
        true
    }
    pub(crate) fn target(&self, index: u32) -> Option<InstallTarget> {
        self.targets.get(index as usize)?.as_ref().map(|t| t.0)
    }

    fn mounted_letters(&self, index: usize) -> u8 {
        let Some(Discovery::Valid { children, .. }) = &self.inventory[index] else {
            return 0;
        };
        children
            .iter()
            .flatten()
            .filter_map(|child| child.letter)
            .fold(0, |mask, letter| mask | (1 << (letter - u16::from(b'D'))))
    }

    pub(crate) fn advance_install(&mut self, target: InstallTarget) -> Result<u32, Error> {
        let index = target.slot as usize;
        let disk = self.bank.get(index).ok_or(Error::Range)?;
        let mut disk = disk.try_borrow_mut().map_err(|_| Error::Device)?;
        let disk = disk.as_mut().ok_or(Error::Absent)?;
        if disk.sectors() != target.sectors || self.inventory[index].is_some() {
            return Err(Error::Unsupported);
        }
        let (active, job) = self.copying.as_mut().ok_or(Error::Absent)?;
        if *active != target {
            return Err(Error::Unsupported);
        }
        let result = match disk {
            PhysicalDisk::Ata(d) => job.advance(d),
            PhysicalDisk::External(d @ (Disk::Virtio(_) | Disk::Ahci(_))) if d.writable() => {
                job.advance(d)
            }
            _ => Err(Error::Unsupported),
        };
        if !matches!(result, Ok(0..=99)) {
            self.copying = None;
            let _ = writeln!(
                Serial::emergency(),
                "deados: system install disk={index} FAT{} result={result:?}",
                target.fat_bits
            );
        }
        result
    }
    fn instance(
        manager: &Manager<DEVICE_CAPACITY>,
        parent: DeviceId,
        number: Option<u32>,
    ) -> Identity {
        let parent = manager
            .device(parent)
            .expect("physical disk owner")
            .instance;
        let mut name = Identity::empty();
        match number {
            Some(number) => write!(name, "{}\\PART{number:04}", parent.as_str()),
            None => write!(name, "{}\\PARTTABLE", parent.as_str()),
        }
        .expect("bounded partition instance");
        name
    }
    fn node(
        manager: &mut Manager<DEVICE_CAPACITY>,
        parent: DeviceId,
        number: Option<u32>,
        description: &str,
    ) -> DeviceId {
        let instance = Self::instance(manager, parent, number);
        let id = manager
            .discover(instance.as_str(), "DEADOS\\DISK_PARTITION", &[])
            .expect("reserved partition capacity");
        manager
            .describe(id, description)
            .expect("partition description");
        id
    }
    fn discover(
        device: &mut impl Block,
        parent: DeviceId,
        manager: &mut Manager<DEVICE_CAPACITY>,
        registry: &Registry<'static, 2>,
    ) -> Option<Discovery> {
        let instance = manager.device(parent).unwrap().instance;
        let table = match partition::scan(device) {
            Ok(None) => return None,
            Ok(Some(table)) => table,
            Err(error) => {
                let description = match error {
                    Error::Unsupported => "Partition table exceeds supported profile (not mounted)",
                    Error::Corrupt => "Invalid or ambiguous partition table (not mounted)",
                    _ => "Partition table read failure (not mounted)",
                };
                let node = Self::node(manager, parent, None, description);
                let status = match error {
                    Error::Corrupt => 0xc0000032,
                    Error::Unsupported => 0xc00000bb,
                    Error::Timeout => 0xc00000b5,
                    _ => 0xc0000185,
                };
                let _ = manager.start::<()>(node, registry, "partmgr", || Err(status));
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: partition table disk={} rejected={error:?}; whole-device mount withheld",
                    instance.as_str()
                );
                return Some(Discovery::Rejected { error, node });
            }
        };
        let prefix = match table.scheme {
            Scheme::Mbr { signature } => {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: partition table disk={} MBR signature={signature:08x} count={} read-only",
                    instance.as_str(),
                    table.count()
                );
                "MBR"
            }
            Scheme::Gpt { disk, copies } => {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: partition table disk={} GPT disk_guid={disk} copies={copies:?} count={} read-only",
                    instance.as_str(),
                    table.count()
                );
                match copies {
                    Copies::Both => "GPT",
                    Copies::PrimaryOnly => "GPT primary",
                    Copies::BackupOnly => "GPT backup",
                }
            }
        };
        let mut children = [const { None }; CAPACITY];
        for (slot, part) in table.entries().enumerate() {
            // The range view enforces partition-relative LBA bounds even if
            // a filesystem's BPB lies about its own size. Only probe boot
            // records; no filesystem import, journal recovery or writes.
            let result =
                ReadOnly::new(device, part).and_then(|mut extent| foreign::probe(&mut extent));
            let layout = result.ok();
            let format = match layout.map(|l| l.format) {
                Some(Format::Fat12) => "FAT12",
                Some(Format::Fat16) => "FAT16",
                Some(Format::Fat32) => "FAT32",
                Some(Format::Ntfs) => "NTFS",
                Some(Format::Exfat) => "exFAT",
                Some(Format::Unknown) => "unknown",
                None => "read error",
            };
            let mut desc = Identity::empty();
            write!(
                desc,
                "{prefix} {} {} ({format}) {} MiB",
                part.number,
                part.kind.label(),
                part.sectors / 2048
            )
            .expect("bounded partition description");
            let id = Self::node(manager, parent, Some(part.number), desc.as_str());
            let _ = manager.start(id, registry, "partmgr", || {
                result.map(|_| Some(())).map_err(|_| 0xc0000185)
            });
            children[slot] = Some(Child {
                id,
                layout,
                letter: None,
            });
            let _ = writeln!(
                Serial::emergency(),
                "deados: partition disk={} number={} start={} sectors={} format={format} mounted=false",
                instance.as_str(),
                part.number,
                part.start,
                part.sectors
            );
            match part.kind {
                Kind::Mbr { type_id, bootable } => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: partition MBR type={type_id:02x} bootable={bootable}"
                    );
                }
                Kind::Gpt {
                    type_id,
                    unique,
                    attributes,
                    name,
                } => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: partition GPT type={type_id} id={unique} attributes={attributes:#018x} name_utf16={:?}",
                        &name[..name.iter().position(|&v| v == 0).unwrap_or(name.len())]
                    );
                }
            }
        }
        Some(Discovery::Valid { table, children })
    }
    fn authored_ata(disk: &mut Ata) -> bool {
        let Some(layout) = fs::geometry(disk.sectors()) else {
            return false;
        };
        // Either alternating root may be the active one. Full DOSFS
        // validation still belongs to Store::mount, never to this sniff.
        let mut b = [0; SECTOR];
        [0, (layout.root_bytes() / SECTOR) as u64]
            .into_iter()
            .any(|lba| disk.read(lba, &mut b).is_ok() && &b[..8] == fs::MAGIC)
    }
    pub(crate) fn scan(
        &mut self,
        ata: &mut Option<Ata>,
        external: &mut [Option<Disk>; DISKS],
        ids: &mut [Option<DeviceId>; DISKS],
        legacy: DeviceId,
        manager: &mut Manager<DEVICE_CAPACITY>,
        registry: &Registry<'static, 2>,
    ) {
        if let Some(disk) = ata.as_mut() {
            self.inventory[0] = Self::discover(disk, legacy, manager, registry);
            if self.inventory[0].is_some() || !Self::authored_ata(disk) {
                self.record_target(0, abi::INSTALL_ATA, disk);
                self.parents[0] = Some(legacy);
                *self.bank[0].borrow_mut() = ata.take().map(PhysicalDisk::Ata);
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: legacy ATA is not an admitted whole-device DOSFS store; checking partition layout"
                );
            }
        }
        for slot in 0..DISKS {
            let Some(disk) = external[slot].as_mut() else {
                continue;
            };
            let id = ids[slot].expect("admitted disk owner");
            self.inventory[slot + 1] = Self::discover(disk, id, manager, registry);
            let target = match disk {
                Disk::Virtio(_) if disk.writable() => {
                    self.record_target(slot + 1, abi::INSTALL_VIRTIO, disk)
                }
                Disk::Ahci(_) if disk.writable() => {
                    self.record_target(slot + 1, abi::INSTALL_AHCI, disk)
                }
                _ => false,
            };
            // Preserve whole-device data mounts on the live desktop. Setup
            // can reclaim their transport only after a successful dismount.
            let partitioned = self.inventory[slot + 1].is_some();
            if partitioned
                || (target && !foreign::probe(disk).is_ok_and(|l| l.format != Format::Unknown))
            {
                // Take the transport itself, not just a flag which a later
                // mount or pagefile path might accidentally ignore.
                self.parents[slot + 1] = ids[slot].take();
                *self.bank[slot + 1].borrow_mut() =
                    external[slot].take().map(PhysicalDisk::External);
            }
        }
    }
    pub(crate) fn boot_disk(
        &self,
        command: &str,
        legacy: Option<Ata>,
        manager: &Manager<DEVICE_CAPACITY>,
    ) -> Option<BootDisk> {
        let Some(tag) = install::store_tag(command).filter(|_| !self.live()) else {
            return legacy.map(BootDisk::Legacy);
        };
        // Never substitute an unrelated whole-disk store for a missing SSD.
        if legacy.is_some() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: separate ATA store left unused"
            );
        }
        let mut found = None;
        for index in 0..abi::INSTALL_TARGETS {
            let Some(Discovery::Valid { table, children }) = &self.inventory[index] else {
                continue;
            };
            let owner = &self.bank[index];
            let mut loan = owner.borrow_mut();
            let Some(disk) = loan.as_mut() else { continue };
            if !matches!(
                disk,
                PhysicalDisk::Ata(_) | PhysicalDisk::External(Disk::Ahci(_) | Disk::Virtio(_))
            ) {
                continue;
            }
            let Some(part) = install::installed_store(disk, table, tag) else {
                continue;
            };
            if found.is_some() {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: duplicate installed DOSFS tag; C: persistence disabled"
                );
                return None;
            }
            found = Some((index, part, children[1].as_ref()?.id));
        }
        let (index, part, child) = found?;
        if manager.device(child).ok()?.state != State::Started
            || matches!(self.bank[index].borrow().as_ref(), Some(PhysicalDisk::External(d)) if !d.writable())
        {
            return None;
        }
        let view = SharedWritable::new(&self.bank[index], part).ok()?;
        Some(BootDisk::Installed(child, view))
    }

    /// Partitioned ATA disks retire with their children, whole stores separately.
    pub(crate) fn owns_legacy(&self) -> bool {
        self.parents[0].is_some()
    }

    /// Preserve the original D:G whole-device slots. Select data partitions
    /// in physical-disk/table order, using only unoccupied logical slots.
    pub(crate) fn candidates(
        &self,
        manager: &Manager<DEVICE_CAPACITY>,
        slots: &mut [Option<MountDisk>],
    ) {
        self.select(manager, slots, 0, None);
    }
    pub(super) fn available(&self, slot: usize) -> bool {
        self.parents[slot + 1].is_none()
    }
    pub(super) fn attach_removable(
        &mut self,
        slot: usize,
        mut disk: Disk,
        id: DeviceId,
        manager: &mut Manager<DEVICE_CAPACITY>,
        registry: &Registry<'static, 2>,
        occupied: u8,
        slots: &mut [Option<MountDisk>],
    ) -> bool {
        let index = slot + 1;
        assert!(self.available(slot) && self.inventory[index].is_none());
        let Some(discovery) = Self::discover(&mut disk, id, manager, registry) else {
            slots[slot] = Some(MountDisk::Whole(disk));
            return false;
        };
        self.inventory[index] = Some(discovery);
        self.parents[index] = Some(id);
        *self.bank[index].borrow_mut() = Some(PhysicalDisk::External(disk));
        self.select(manager, slots, occupied, Some(index));
        true
    }

    /// The caller has already dropped all filesystem loans on this disk.
    pub(super) fn detach_removable(&mut self, slot: usize, manager: &mut Manager<DEVICE_CAPACITY>) {
        let index = slot + 1;
        self.remove_children(index, manager);
        let Some(PhysicalDisk::External(mut disk)) = self.bank[index].borrow_mut().take() else {
            unreachable!("missing removable disk")
        };
        let parent = self.parents[index].take().expect("removable disk owner");
        manager
            .stop(parent, || disk.stop().map_err(|_| 0xc0000185))
            .expect("stop removable disk");
    }

    fn remove_children(&mut self, index: usize, manager: &mut Manager<DEVICE_CAPACITY>) {
        let mut remove = |id| {
            if manager.device(id).unwrap().state == State::Started {
                manager.stop(id, || Ok(())).expect("stop disk partition");
            }
            manager.remove_child(id).expect("remove disk partition");
        };
        let Some(discovery) = self.inventory[index].take() else {
            return;
        };
        match discovery {
            Discovery::Rejected { node, .. } => remove(node),
            Discovery::Valid { children, .. } => {
                for child in children.into_iter().flatten() {
                    remove(child.id);
                }
            }
        }
    }

    fn select(
        &self,
        manager: &Manager<DEVICE_CAPACITY>,
        slots: &mut [Option<MountDisk>],
        occupied: u8,
        only: Option<usize>,
    ) {
        for (disk, discovery) in self.inventory.iter().enumerate() {
            if only.is_some_and(|target| target != disk) {
                continue;
            }
            let Some(Discovery::Valid { table, children }) = discovery else {
                continue;
            };
            // A degraded GPT remains diagnosable but is not assigned a drive
            // letter; only mutually confirmed copies admit file access.
            if matches!(
                table.scheme,
                Scheme::Gpt {
                    copies: Copies::PrimaryOnly | Copies::BackupOnly,
                    ..
                }
            ) {
                continue;
            }
            let mut probed = false;
            for (part, child) in table.entries().zip(children.iter().flatten()) {
                let Some(layout) = child.layout else { continue };
                if !part.kind.data_volume(layout.format)
                    || manager.device(child.id).unwrap().state != State::Started
                {
                    continue;
                }
                let Some((_, slot)) = slots
                    .iter_mut()
                    .enumerate()
                    .find(|(i, s)| occupied & (1 << i) == 0 && s.is_none())
                else {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: partition volume slots exhausted; remaining partitions stay unmounted"
                    );
                    return;
                };
                if only.is_some()
                    && layout.format == Format::Fat32
                    && let Some(PhysicalDisk::External(usb @ (Disk::Usb(_) | Disk::Ehci(_)))) =
                        self.bank[disk].borrow_mut().as_mut()
                    && partition::WriteExtent::fat32(part, usb.sectors()).is_some()
                {
                    if !probed {
                        usb.enable_usb_writes();
                        probed = true;
                    }
                    if let Some(view) = usb.usb_partition(part) {
                        *slot = Some(MountDisk::UsbPartition { id: child.id, view });
                        continue;
                    }
                }
                // exFAT partitions on internal SATA and VirtIO disks are
                // writable; the filesystem still validates before writing.
                let internal = matches!(
                    self.bank[disk].try_borrow().as_deref(),
                    Ok(Some(PhysicalDisk::External(d @ (Disk::Virtio(_) | Disk::Ahci(_)))))
                        if d.writable()
                );
                if layout.format == Format::Exfat && internal {
                    match SharedWritable::new(&self.bank[disk], part) {
                        Ok(view) => {
                            *slot = Some(MountDisk::WritablePartition { id: child.id, view });
                            continue;
                        }
                        Err(error) => {
                            let _ = writeln!(
                                Serial::emergency(),
                                "deados: writable partition range rejected {error:?}"
                            );
                        }
                    }
                }
                match SharedReadOnly::new(&self.bank[disk], part) {
                    Ok(view) => *slot = Some(MountDisk::Partition { id: child.id, view }),
                    Err(error) => {
                        let _ = writeln!(
                            Serial::emergency(),
                            "deados: partition range rejected {error:?}"
                        );
                    }
                }
            }
        }
    }
    pub(crate) fn mounted(
        &mut self,
        id: DeviceId,
        letter: u16,
        manager: &mut Manager<DEVICE_CAPACITY>,
    ) {
        let child = self
            .inventory
            .iter_mut()
            .filter_map(|entry| match entry {
                Some(Discovery::Valid { children, .. }) => Some(children),
                _ => None,
            })
            .flatten()
            .flatten()
            .find(|c| c.id == id)
            .expect("partition child owner");
        assert!(child.letter.replace(letter).is_none());
        let old = manager
            .device(id)
            .unwrap()
            .description
            .expect("partition description");
        let mut new = Identity::empty();
        let old = old.as_str();
        write!(
            new,
            "{}: {}",
            char::from(letter as u8),
            &old[..old.len().min(60)]
        )
        .expect("letter description");
        manager
            .describe(id, new.as_str())
            .expect("mounted partition description");
    }
    pub(crate) fn retire(&mut self, mounted: usize, manager: &mut Manager<DEVICE_CAPACITY>) {
        let mut retired = 0;
        // Retire all partition child identities before the parent hardware,
        // without sending any flush/write to discovered-only media.
        for discovery in self.inventory.iter_mut().filter_map(Option::take) {
            match discovery {
                Discovery::Rejected { error, node } => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: rejected partition table retained status={:?} error={error:?}",
                        manager.device(node).unwrap().state
                    );
                }
                Discovery::Valid { table, children } => {
                    assert_eq!(table.count(), children.iter().flatten().count());
                    let mut recognized = 0;
                    let mut partitions_mounted = 0;
                    for child in children.into_iter().flatten() {
                        partitions_mounted += usize::from(child.letter.is_some());
                        if child.layout.is_some_and(|l| l.format != Format::Unknown) {
                            recognized += 1;
                        }
                        if manager.device(child.id).unwrap().state == State::Started {
                            manager
                                .stop(child.id, || Ok(()))
                                .expect("partition child retirement");
                        }
                    }
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: partition inventory retired count={} recognized={recognized} mounted={partitions_mounted}",
                        table.count()
                    );
                    retired += partitions_mounted;
                }
            }
        }
        assert_eq!(
            retired, mounted,
            "logical partition volumes retired before transport"
        );
        for (index, parent) in self.parents.iter_mut().enumerate() {
            let Some(id) = parent.take() else { continue };
            // All filesystem volume loans have retired. Take the one physical
            // owner; any stale range would now report Absent.
            let disk = self.bank[index]
                .try_borrow_mut()
                .expect("no live partition I/O")
                .take()
                .expect("bank owner");
            if let Err(error) = manager.stop(id, || match disk {
                PhysicalDisk::External(mut d) => d.stop().map_err(|_| 0xc0000185),
                PhysicalDisk::Ata(_) => Ok(()),
            }) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: partitioned disk stop failed {error:?}"
                );
            }
        }
    }
}

impl Devices {
    /// Called only after shell confirmation. On the stopped BSP no open,
    /// mapping or USB change can interleave the idle check and withdrawal.
    pub(crate) fn begin_install(
        &mut self,
        target: InstallTarget,
        storage: Option<&mut DataVolume>,
        files: &mut crate::init::files::SystemVolume,
        memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
    ) -> Result<u32, Error> {
        let p = &mut self.partitions;
        let index = target.slot as usize;
        let (expected, saved) = p
            .targets
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(Error::Absent)?;
        if p.copying.is_some()
            || *expected
                != (InstallTarget {
                    fat_bits: 0,
                    ..target
                })
        {
            return Err(Error::Unsupported);
        }
        let image =
            Image::parse(p.media.ok_or(Error::Absent)?, target.fat_bits).ok_or(Error::Corrupt)?;
        let mut bank = p.bank[index].try_borrow_mut().map_err(|_| Error::Device)?;
        let stamp = crate::drivers::clock::ticks();
        let job = if let Some(disk) = bank.as_mut() {
            let job = CopyJob::begin(image, disk, saved, stamp)?;
            let letters = p.mounted_letters(index);
            if letters != 0 {
                let storage = storage.ok_or(Error::Absent)?;
                let stores = storage.store.get_mut();
                stores
                    .prepare_eject(letters, files)
                    .map_err(|_| Error::Device)?;
                if !stores.withdraw(letters, files, &mut storage.cache, memory) {
                    return Err(Error::Device);
                }
            }
            job
        } else {
            // An unpartitioned FAT/exFAT/NTFS mount owns its transport.
            let slot = index.checked_sub(1).ok_or(Error::Absent)?;
            let id = self.external_ids[slot].ok_or(Error::Absent)?;
            let storage = storage.ok_or(Error::Absent)?;
            let stores = storage.store.get_mut();
            stores
                .prepare_eject(1 << slot, files)
                .map_err(|_| Error::Device)?;
            let job = CopyJob::begin(image, stores.fixed_disk(slot)?, saved, stamp)?;
            let disk = stores.take_fixed(slot, files, &mut storage.cache, memory)?;
            *bank = Some(PhysicalDisk::External(disk));
            p.parents[index] = Some(id);
            self.external_ids[slot] = None;
            job
        };
        drop(bank);
        p.remove_children(index, &mut self.manager);
        self.removable.notify = true;
        p.targets[index] = None;
        p.copying = Some((target, job));
        Ok(0)
    }
}
