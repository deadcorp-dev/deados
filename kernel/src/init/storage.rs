//! One-time donation, mounting and bootstrap of the owned persistent data disk.
use crate::{
    drivers::storage::{DATA_DISKS as DISKS, Disk},
    io::{BootDisk, Cache, DEVICE_CAPACITY, DataVolume, MountDisk, PartitionDisks, Stores},
};
use deados_kernel::io::{
    Basic, Buffers, Kind, Node,
    fs::{self, Store},
    storage::Error,
};
static mut BANKS: fs::Banks<{ fs::MAX_ROOT_BYTES }, { fs::MAX_FILES }> = fs::Banks::new();
static mut NAMES: [[u16; 1024]; fs::MAX_FILES] = [[0; 1024]; fs::MAX_FILES];
static mut STAGING: [u8; fs::STAGING_BYTES] = [0; fs::STAGING_BYTES];
/// Called once before any user process, on the BSP with exclusive static
/// storage and an already identified DOSFS owner. Every donated region is
/// disjoint and retained; transport discovery belongs to device initialization.
/// If C: cannot be mounted, the desktop starts without it. Boot neither
/// repairs nor formats it. None means that no disk exists or can appear.
pub(crate) unsafe fn mount(
    volume: &mut crate::init::files::SystemVolume,
    device: Option<BootDisk>,
    external: [Option<Disk>; DISKS],
    removable: bool,
    partitions: &mut PartitionDisks,
    manager: &mut deados_kernel::io::pnp::Manager<DEVICE_CAPACITY>,
    memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
) -> Option<DataVolume> {
    let mut slots = [const { None }; deados_kernel::io::foreign::VOLUME_SLOTS];
    for (dst, disk) in slots.iter_mut().zip(external) {
        *dst = disk.map(MountDisk::Whole);
    }
    partitions.candidates(manager, &mut slots);
    if !removable && device.is_none() && slots.iter().all(Option::is_none) {
        return None;
    }
    let scratch = unsafe { &mut *(&raw mut STAGING) };
    let mut cache = unsafe { Cache::new() };
    let child = match &device {
        Some(BootDisk::Installed(id, _)) => Some(*id),
        _ => None,
    };
    let mut imported = [None; fs::MAX_FILES];
    let boot = match unsafe { mount_boot(volume, device, &mut cache, memory, &mut imported) } {
        Ok(store) => {
            if let Some(id) = child {
                manager
                    .describe(id, "DeadOS user data (DOSFS, C:)")
                    .expect("started DOSFS partition");
                crate::drivers::bootlog::line(format_args!(
                    "deados: mounted installed DOSFS on C:"
                ));
            }
            store
        }
        Err(error) => {
            // A valid checksum does not guarantee a usable directory tree.
            // Retire unpublished children before their parents and leave the
            // immutable desktop available without exposing a partial profile.
            for node in imported.into_iter().rev().flatten() {
                volume.discard_import(node).expect("unpublished DOSFS node");
                cache.discard_import(memory, node);
            }
            let kind = if child.is_some() { "installed" } else { "whole-disk" };
            crate::drivers::bootlog::line(format_args!(
                "deados: {kind} DOSFS unavailable ({error:?}); C: persistence disabled"
            ));
            None
        }
    };
    let store = unsafe {
        Stores::mount(
            boot, slots, partitions, manager, volume, &mut cache, memory, scratch,
        )
    };
    Some(DataVolume::new(store, cache, scratch))
}
unsafe fn mount_boot(
    volume: &mut crate::init::files::SystemVolume,
    device: Option<BootDisk>,
    cache: &mut Cache,
    memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
    imported: &mut [Option<Node<'static>>; fs::MAX_FILES],
) -> Result<Option<Store<'static, BootDisk>>, Error> {
    let Some(device) = device else {
        return Ok(None);
    };
    let mut store = Store::mount(device, unsafe { &mut *(&raw mut BANKS) })?;
    let mut pending = imported.iter_mut();
    let names = unsafe { &mut *(&raw mut NAMES) };
    for name in &mut names[..store.slots()] {
        volume
            .donate(Buffers {
                name,
                data: &mut [],
            })
            .map_err(|_| Error::Full)?;
    }
    let mut order = [(usize::MAX, usize::MAX); fs::MAX_FILES];
    for (slot, place) in order[..store.slots()].iter_mut().enumerate() {
        if let Some(record) = store.entry(slot)? {
            *place = (record.units, slot);
        }
    }
    order.sort_unstable();
    for (_, slot) in order {
        if slot == usize::MAX {
            continue;
        }
        let rec = store.entry(slot)?.unwrap();
        volume
            .parent(&rec.name[..rec.units])
            .map_err(|_| Error::Corrupt)?;
        let node = volume
            .install_persistent(
                &rec.name[..rec.units],
                rec.kind,
                rec.basic,
                rec.length,
                store.file_limit(),
                rec.id,
            )
            .map_err(|_| Error::Corrupt)?;
        *pending.next().ok_or(Error::Full)? = Some(node);
        if rec.kind == Kind::File {
            store.load_with(rec.id, |length, read| {
                cache.register_from(memory, node, length, read)
            })?;
        }
    }
    const ROAMING: &str = "\\Device\\BootVolume\\Users\\Default\\AppData\\Roaming";
    for path in [
        "\\Device\\BootVolume\\Users",
        "\\Device\\BootVolume\\Users\\Default",
        "\\Device\\BootVolume\\Users\\Default\\AppData",
        "\\Device\\BootVolume\\Users\\Default\\AppData\\Local",
        ROAMING,
    ] {
        let mut name = [0; 1024];
        for (unit, byte) in name.iter_mut().zip(path.bytes()) {
            *unit = u16::from(byte);
        }
        let name = &name[..path.len()];
        match volume.lookup(None, name, true) {
            Ok(node) if node.kind() == Kind::Directory => {}
            Ok(_) if path == ROAMING => continue,
            Ok(_) => return Err(Error::Corrupt),
            Err(deados_kernel::io::Error::MissingName) => {
                let basic = Basic {
                    times: [0; 4],
                    attributes: 16,
                };
                // Older full disks can lack the roaming folder. Keep their
                // existing contents accessible even without a free record.
                let id = match store.create(name, Kind::Directory, basic) {
                    Err(Error::Full) if path == ROAMING => continue,
                    result => result?,
                };
                let node = volume
                    .install_persistent(name, Kind::Directory, basic, 0, store.file_limit(), id)
                    .map_err(|_| Error::Full)?;
                *pending.next().ok_or(Error::Full)? = Some(node);
            }
            Err(_) => return Err(Error::Corrupt),
        }
    }
    volume.allow_root_creation();
    Ok(Some(store))
}
pub(crate) fn verify(
    volume: &mut crate::init::files::SystemVolume,
    mounted: &mut DataVolume,
    memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
) {
    use core::fmt::Write;
    const TEXT: &str = "\\Device\\BootVolume\\Users\\Default\\AppData\\Local\\storage-probe.bin";
    const PATH: [u16; TEXT.len()] = deados_abi::ascii_wide(TEXT);
    let expected: [u8; 1537] = core::array::from_fn(|i| ((i * 37 + 19) % 251) as u8);
    match volume.lookup(None, &PATH, true) {
        Ok(node) => {
            let written_by_user: [u8; 1537] = core::array::from_fn(|i| ((i * 17 + 31) % 251) as u8);
            let mut actual = [0; 1537];
            mounted
                .copy_published(volume, node, &mut actual)
                .expect("probe cache");
            assert_eq!(actual, written_by_user);
            assert_eq!(&volume.info(node).unwrap().basic.times[..2], &[1, 2]);
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: storage probe recovered bytes=1537"
            );
        }
        Err(deados_kernel::io::Error::MissingName) => {
            volume
                .can_create(&PATH)
                .expect("writable parent and buffer lease");
            let basic = Basic {
                times: [1, 2, 3, 4],
                attributes: 32,
            };
            let store = mounted.store.get_mut();
            let limit = store.file_limit(&PATH).expect("mounted data volume");
            let id = store
                .create(&PATH, Kind::File, basic, memory)
                .expect("persistent file creation");
            let node = volume
                .install_persistent(&PATH, Kind::File, basic, 0, limit, id)
                .expect("persistent node publication");
            mounted.scratch[..expected.len()].copy_from_slice(&expected);
            mounted
                .commit_range(
                    volume,
                    memory,
                    node,
                    expected.len(),
                    basic,
                    0,
                    expected.len(),
                    &|_, _| false,
                )
                .expect("durable data and root commit");
            volume
                .publish_persistent(node, expected.len(), basic)
                .unwrap();
            mounted.store.get_mut().flush_boot().expect("device flush");
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: storage probe created bytes=1537"
            );
        }
        Err(error) => panic!("storage probe lookup: {error:?}"),
    }
}
