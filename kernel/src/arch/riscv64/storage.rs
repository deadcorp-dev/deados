//! The disk and the volume on it.
use super::{MEMORY, lock::Lock, log, paging, ports};
use crate::drivers::{
    hal::{DmaPool, MmioMapping},
    pci::Inventory,
    virtblk::{Adapter, Disk},
};
use deados_bootinfo::fdt::platform::Platform;
use deados_kernel::{
    drivers::{acpi::mcfg::BUS_BYTES, resources::Extent},
    io::{
        fat::{FatStorage, FatVolume},
        foreign,
        partition::{self, Partition, WriteExtent},
        storage::{Block, Error, SECTOR, check_sectors},
    },
};
use deados_paging::Error as MapError;

/// Devices keep using their buffers, so the pool must last.
static POOL: Lock<DmaPool> = Lock::new(DmaPool::new());
static mut FAT: FatStorage = FatStorage::new();
pub(super) type Volume = FatVolume<'static, Part>;

/// A partition, and the disk that it is on.
pub(super) struct Part {
    disk: Disk,
    partition: Partition,
}

impl Part {
    fn at(&self, sector: u64, bytes: usize) -> Result<u64, Error> {
        check_sectors(self.partition.sectors, sector, bytes)?;
        Ok(self.partition.start + sector)
    }

    /// The same rule as on AMD64 decides which partitions can be written.
    fn writable(&self) -> bool {
        self.disk.writable() && WriteExtent::fat32(self.partition, self.disk.sectors()).is_some()
    }
}

impl Block for Part {
    fn sectors(&self) -> u64 {
        self.partition.sectors
    }
    fn media_offset(&self) -> u64 {
        self.partition.start
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.read_sectors(sector, output)
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.write_sectors(sector, input)
    }
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        let at = self.at(sector, output.len())?;
        self.disk.read_sectors(at, output)
    }
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        if !self.writable() {
            return Err(Error::Unsupported);
        }
        let at = self.at(sector, input.len())?;
        self.disk.write_sectors(at, input)
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.disk.flush()
    }
}

/// Set up the PCI devices while the kernel's half can still be changed.
pub(super) fn discover(
    platform: &Platform<'_>,
    space: &mut paging::Space,
) -> Result<Option<Inventory>, MapError> {
    let Some(host) = platform.pci else {
        log!("pci=none");
        return Ok(None);
    };
    let start = space.device(host.configuration, BUS_BYTES)?;
    if let Some(window) = host.ports {
        ports::install(window, space.device(window.physical, window.length)?);
    }
    let extent = Extent::new(host.configuration, BUS_BYTES).ok_or(MapError::Address)?;
    // SAFETY: mapped above, in the half that every root shares.
    let mapping = unsafe { MmioMapping::new(extent, extent, start) };
    let (inventory, report) = Inventory::scan(&host, mapping);
    log!(
        "pci={:#x} bus={} functions={} assigned={} unassigned={} bridges={}",
        host.configuration,
        host.first_bus,
        inventory.records().count(),
        report.assigned,
        report.refused,
        report.bridges
    );
    Ok(Some(inventory))
}

/// Mount the first FAT partition of the first VirtIO disk that has one.
pub(super) fn mount(inventory: &Inventory) -> Option<Volume> {
    let adapters = inventory
        .records()
        .filter_map(|record| Adapter::from_record(record, inventory));
    for (slot, adapter) in adapters.enumerate() {
        let started = {
            let mut memory = MEMORY.lock();
            let memory = memory.as_mut().expect("admitted memory");
            // SAFETY: the adapter has been assigned its own ports, and no
            // other driver uses it.
            unsafe { Disk::start(adapter, slot, &mut POOL.lock(), memory) }
        };
        let mut disk = match started {
            Ok(disk) => disk,
            Err(error) => {
                log!("disk={slot} refused: {error:?}");
                continue;
            }
        };
        let table = partition::scan(&mut disk);
        log!(
            "disk={slot} sectors={} writable={} partitions={:?}",
            disk.sectors(),
            disk.writable(),
            table.as_ref().map(|t| t.as_ref().map_or(0, |t| t.count()))
        );
        let Ok(Some(table)) = table else {
            continue;
        };
        for partition in table.entries() {
            let number = partition.number;
            // SAFETY: the loop ends with the first volume.
            match unsafe { open(Part { disk, partition }) } {
                Ok(volume) => return Some(describe(slot, number, volume)),
                Err((part, error)) => {
                    log!("disk={slot} partition={number} not mounted: {error:?}");
                    disk = part.disk;
                }
            }
        }
    }
    None
}

/// SAFETY: there is no other volume, because it would use the same storage.
unsafe fn open(mut part: Part) -> Result<Volume, (Part, Error)> {
    let layout = match foreign::probe(&mut part) {
        Ok(layout) if layout.fat() => layout,
        Ok(_) => return Err((part, Error::Unsupported)),
        Err(error) => return Err((part, error)),
    };
    // SAFETY: as the caller promises.
    let storage = unsafe { &mut *(&raw mut FAT) };
    Volume::try_mount(part, layout, u16::from(b'C'), storage, foreign::FAT32_FILES)
        .map_err(|(part, error, _)| (part, error))
}

/// Mount the volume again, so that everything comes from the disk.
pub(super) fn remount(volume: Volume) -> Result<Volume, Error> {
    // SAFETY: this ends the one volume that `mount` returned.
    unsafe { open(volume.into_device()) }.map_err(|(_, error)| error)
}

fn describe(slot: usize, number: u32, volume: Volume) -> Volume {
    let (clusters, free, sectors) = volume.space();
    log!(
        "disk={slot} partition={number} format={:?} files={} clusters={clusters} free={free} cluster_bytes={}",
        volume.layout.format,
        volume.count(),
        sectors as usize * SECTOR
    );
    volume
}
