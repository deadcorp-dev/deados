//! One-time donation, mounting and bootstrap of the owned persistent data disk.
use crate::{
    drivers::{
        storage::Ata,
        virtblk::{DISKS, Disk},
    },
    io::{DataVolume, Stores},
};
use deados_kernel::io::{
    Basic, Buffers, Kind,
    fs::{self, Store},
    storage::Error,
};
static mut ROOTS: [[u8; fs::ROOT_BYTES]; 2] = [[0; fs::ROOT_BYTES]; 2];
static mut NAMES: [[u16; 1024]; fs::FILES] = [[0; 1024]; fs::FILES];
static mut DATA: [[u8; fs::CAPACITY]; fs::FILES] = [[0; fs::CAPACITY]; fs::FILES];
static mut STAGING: [u8; fs::CAPACITY] = [0; fs::CAPACITY];
/// Called once before any user process, on the sole CPU with exclusive static
/// storage and an already matched/probed ATA owner. Every donated region is
/// disjoint and retained; transport discovery belongs to device initialization.
pub(crate) unsafe fn mount(
    volume: &mut crate::init::files::SystemVolume,
    device: Option<Ata>,
    external: [Option<Disk>; DISKS],
) -> Result<Option<DataVolume>, Error> {
    if device.is_none() && external.iter().all(Option::is_none) {
        return Ok(None);
    }
    let scratch = unsafe { &mut *(&raw mut STAGING) };
    let boot = unsafe { mount_boot(volume, device, scratch) }?;
    let store = unsafe { Stores::mount(boot, external, volume, scratch) };
    Ok(Some(DataVolume { store, scratch }))
}
unsafe fn mount_boot(
    volume: &mut crate::init::files::SystemVolume,
    device: Option<Ata>,
    scratch: &mut [u8; fs::CAPACITY],
) -> Result<Option<Store<'static, Ata>>, Error> {
    let Some(device) = device else {
        return Ok(None);
    };
    let mut store = Store::mount(device, unsafe { &mut *(&raw mut ROOTS) })?;
    let names = unsafe { &mut *(&raw mut NAMES) };
    let data = unsafe { &mut *(&raw mut DATA) };
    for (name, data) in names.iter_mut().zip(data.iter_mut()) {
        volume
            .donate(Buffers { name, data })
            .map_err(|_| Error::Full)?;
    }
    let mut order = [(usize::MAX, usize::MAX); fs::FILES];
    for (slot, place) in order.iter_mut().enumerate() {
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
        store.load(rec.id, scratch)?;
        volume
            .install_owned(
                &rec.name[..rec.units],
                rec.kind,
                rec.basic,
                &scratch[..rec.length],
                Some(rec.id),
            )
            .map_err(|_| Error::Corrupt)?;
    }
    for path in [
        "\\Device\\BootVolume\\Users",
        "\\Device\\BootVolume\\Users\\Default",
        "\\Device\\BootVolume\\Users\\Default\\AppData",
        "\\Device\\BootVolume\\Users\\Default\\AppData\\Local",
    ] {
        let mut name = [0; 1024];
        for (unit, byte) in name.iter_mut().zip(path.bytes()) {
            *unit = u16::from(byte);
        }
        let name = &name[..path.len()];
        match volume.lookup(None, name, true) {
            Ok(node) if node.kind() == Kind::Directory => {}
            Ok(_) => return Err(Error::Corrupt),
            Err(deados_kernel::io::Error::MissingName) => {
                let basic = Basic {
                    times: [0; 4],
                    attributes: 16,
                };
                let id = store.create(name, Kind::Directory, basic)?;
                volume
                    .install_owned(name, Kind::Directory, basic, &[], Some(id))
                    .map_err(|_| Error::Full)?;
            }
            Err(_) => return Err(Error::Corrupt),
        }
    }
    volume.allow_root_creation();
    Ok(Some(store))
}
pub(crate) fn verify(volume: &mut crate::init::files::SystemVolume, mounted: &mut DataVolume) {
    use core::fmt::Write;
    const TEXT: &str = "\\Device\\BootVolume\\Users\\Default\\AppData\\Local\\storage-probe.bin";
    const PATH: [u16; TEXT.len()] = deados_abi::ascii_wide(TEXT);
    let expected: [u8; 1537] = core::array::from_fn(|i| ((i * 37 + 19) % 251) as u8);
    match volume.lookup(None, &PATH, true) {
        Ok(node) => {
            let written_by_user: [u8; 1537] = core::array::from_fn(|i| ((i * 17 + 31) % 251) as u8);
            assert_eq!(volume.data(node).unwrap(), written_by_user);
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
            let id = mounted
                .store
                .create(&PATH, Kind::File, basic)
                .expect("persistent file creation");
            let node = volume
                .install_owned(&PATH, Kind::File, basic, &[], Some(id))
                .expect("persistent node publication");
            mounted
                .store
                .replace_data(id, &expected, basic)
                .expect("durable data and root commit");
            volume.write_at(node, 0, &expected, 3).unwrap();
            mounted.store.flush_boot().expect("device flush");
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: storage probe created bytes=1537"
            );
        }
        Err(error) => panic!("storage probe lookup: {error:?}"),
    }
}
