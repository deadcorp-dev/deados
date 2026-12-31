//! Live-media installation and identification of the installed DOSFS extent.
//! The caller holds an exclusive fixed disk for the entire operation.
use super::{
    fs,
    partition::{Kind, Partition, Scheme, Table},
    storage::{Block, Error, SECTOR},
};
use deados_abi::{INSTALL_STORE_START, INSTALL_STORES, InstallStore, install_store};

const START: usize = 2048;
const VOLUME: usize = 64 * 2048;
const END: usize = (START + VOLUME) * SECTOR;

const DATA_START: u64 = (START + VOLUME) as u64;
const DATA_TYPE: u8 = 0xda;
const _: () = {
    assert!(DATA_START == INSTALL_STORE_START);
    // Setup offers every layout except the smallest, largest first.
    let mut i = 0;
    while i < INSTALL_STORES.len() {
        let layout = fs::LAYOUTS[fs::LAYOUTS.len() - 1 - i];
        let store = INSTALL_STORES[i];
        assert!(store.sectors == layout.sectors());
        assert!(store.files as usize == layout.files);
        assert!((store.file_mib as usize) << 20 == layout.file_bytes);
        i += 1;
    }
};
const fn data_partition(store: InstallStore) -> Partition {
    Partition {
        number: 2,
        start: DATA_START,
        sectors: store.sectors,
        kind: Kind::Mbr {
            type_id: DATA_TYPE,
            bootable: false,
        },
    }
}
const PREFIX: &[u8] = b"verbose-boot dosfs=";
const ID: usize = 24 + PREFIX.len();

/// The tag selects an installation, even with multiple internal drives.
/// It is not a secret. Zero is reserved for system-only installations.
pub fn store_tag(command: &str) -> Option<&[u8]> {
    let tag = command
        .as_bytes()
        .strip_prefix(PREFIX)?
        .split(|&b| b == b' ')
        .next()?;
    (tag.len() == 16 && tag != b"0000000000000000" && tag.iter().all(u8::is_ascii_hexdigit))
        .then_some(tag)
}

/// Require a validated partition table, our exact layout, and the same
/// installed package tag the loader handed to this kernel. Never infer
/// ownership from a private partition type or DOSFS magic alone.
pub fn installed_store(disk: &mut impl Block, table: &Table, tag: &[u8]) -> Option<Partition> {
    let system = table.entries().next()?;
    let data = table.entries().nth(1)?;
    if !matches!(table.scheme, Scheme::Mbr { .. })
        || table.count() != 2
        || system.number != 1
        || system.start != START as u64
        || system.sectors != VOLUME as u64
        || !matches!(
            system.kind,
            Kind::Mbr {
                type_id: 0x0e | 0xef,
                bootable: true
            }
        )
        || !INSTALL_STORES
            .into_iter()
            .any(|store| data == data_partition(store))
        || disk.sectors() < data.start + data.sectors
    {
        return None;
    }
    let mut sector = [0; SECTOR];
    disk.read(0, &mut sector).ok()?;
    if sector[424..432] != 4u64.to_le_bytes() {
        return None;
    }
    disk.read(4, &mut sector).ok()?;
    let package = number(&sector, 76) * 4;
    let size = number(&sector, 80);
    if &sector[64..72] != b"DBBIOS01"
        || number(&sector, 72) != 1
        || package < START
        || size < SECTOR
        || package * SECTOR + size > END
    {
        return None;
    }
    disk.read(package as u64, &mut sector).ok()?;
    (&sector[..8] == b"DBPK0001"
        && number(&sector, 8) == size
        && &sector[24..ID] == PREFIX
        && &sector[ID..ID + 16] == tag
        && matches!(sector[ID + 16], 0 | b' '))
    .then_some(data)
}

/// Remember the exact boot record and both GPT header locations. The fixed
/// transport remains owned by this slot for the lifetime of the live boot.
pub struct Snapshot {
    sectors: u64,
    records: [[u8; SECTOR]; 3],
}

impl Snapshot {
    pub fn read(disk: &mut impl Block) -> Result<Self, Error> {
        let sectors = disk.sectors();
        if sectors < (START + VOLUME) as u64 || disk.media_offset() != 0 {
            return Err(Error::Unsupported);
        }
        let mut records = [[0; SECTOR]; 3];
        for (lba, record) in [0, 1, sectors - 1].into_iter().zip(&mut records) {
            disk.read(lba, record)?;
        }
        Ok(Self { sectors, records })
    }
}

#[derive(Clone, Copy)]
pub struct Image<'a> {
    parts: [&'a [u8]; 3],
    size: usize,
}

fn number(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8], bits: u32) -> Option<Self> {
        let header = bytes.get(..SECTOR)?;
        if &header[..8] != b"DBINST01" {
            return None;
        }
        let mut rest = &bytes[SECTOR..];
        let mut segments = [&[][..]; 5];
        for (i, segment) in segments.iter_mut().enumerate() {
            let len = number(header, 8 + 4 * i);
            if len == 0 || !len.is_multiple_of(SECTOR) {
                return None;
            }
            (*segment, rest) = rest.split_at_checked(len)?;
        }
        let (index, kind) = match bits {
            32 => (1, 0xef),
            16 => (3, 0x0e),
            _ => return None,
        };
        let (system, head, tail) = (segments[0], segments[index], segments[index + 1]);
        let size = head.len() + system.len() + tail.len();
        let bpb = head.get(START * SECTOR..(START + 1) * SECTOR)?;
        if !rest.is_empty()
            || size > END
            || &system[..8] != b"DBPK0001"
            || number(system, 8) != system.len()
            || &system[24..ID] != PREFIX
            || &system[ID..ID + 16] != b"0000000000000000"
            || !matches!(system[ID + 16], 0 | b' ')
            || head[424..432] != 4u64.to_le_bytes()
            || head[446] != 0x80
            || head[450] != kind
            || number(head, 454) != START
            || number(head, 458) != VOLUME
            || head[462..510] != [0; 48]
            || head[510..512] != [0x55, 0xaa]
            || bpb[510..] != [0x55, 0xaa]
            || number(bpb, 28) != START
            || number(bpb, 32) != VOLUME
            || bpb[11..13] != [0, 2]
            || (bpb[17..19] == [0, 0]) != (bits == 32)
            || &head[2048 + 64..2048 + 72] != b"DBBIOS01"
            || number(head, 2048 + 72) != 1
            || number(head, 2048 + 76) * 2048 != head.len()
            || number(head, 2048 + 80) != system.len()
        {
            return None;
        }
        Some(Self {
            parts: [head, system, tail],
            size,
        })
    }
}

/// Bytes copied or verified in one step.
const STEP: usize = 512 * 1024;
struct Persistent {
    tag: [u8; 16],
    partition: Partition,
    roots: fs::EmptyRoots,
}

pub struct CopyJob<'a> {
    image: Image<'a>,
    /// Bytes done: first the image, then the empty data volume.
    position: usize,
    verifying: bool,
    data: Option<Persistent>,
    clear_mbr: bool,
    clear_backup: Option<u64>,
}

impl<'a> CopyJob<'a> {
    pub fn begin(
        image: Image<'a>,
        disk: &mut impl Block,
        saved: &Snapshot,
        stamp: u64,
    ) -> Result<Self, Error> {
        let now = Snapshot::read(disk)?;
        if now.sectors != saved.sectors || now.records != saved.records {
            return Err(Error::Unsupported);
        }
        // The image replaces LBA 1. Invalidate the backup GPT header too,
        // unless the verified image itself reaches the last sector.
        let last = now.sectors - 1;
        let backup = last >= (image.size / SECTOR) as u64 && &now.records[2][..8] == b"EFI PART";
        let data = install_store(now.sectors).map(|store| {
            let stamp = stamp.max(1);
            let partition = data_partition(store);
            Persistent {
                tag: core::array::from_fn(|i| {
                    b"0123456789abcdef"[((stamp >> (60 - 4 * i)) & 15) as usize]
                }),
                partition,
                roots: fs::EmptyRoots::new(fs::geometry(partition.sectors).unwrap()),
            }
        });
        Ok(Self {
            image,
            position: SECTOR,
            verifying: false,
            data,
            clear_mbr: now.records[0] != [0; SECTOR],
            clear_backup: backup.then_some(last),
        })
    }

    /// Bound work per dispatch. Discard the job on error or completion.
    pub fn advance(&mut self, disk: &mut impl Block) -> Result<u32, Error> {
        if !self.verifying && self.position == SECTOR {
            // Retire the old layout before overwriting its contents. Only
            // publish the new MBR after the entire copy passes readback.
            if let Some(last) = self.clear_backup {
                disk.write(last, &[0; SECTOR])?;
            }
            if self.clear_mbr {
                disk.write(0, &[0; SECTOR])?;
            }
            if self.clear_mbr || self.clear_backup.is_some() {
                disk.flush()?;
                verify(disk, 0, &[0; SECTOR])?;
                if let Some(last) = self.clear_backup {
                    verify(disk, last, &[0; SECTOR])?;
                }
            }
        }
        let total = self.image.size + self.data.as_ref().map_or(0, |data| data.roots.bytes());
        if let Some(data) = &self.data
            && self.position >= self.image.size
        {
            let first = self.position - self.image.size;
            for at in (first..data.roots.bytes().min(first + STEP)).step_by(fs::EmptyRoots::PIECE) {
                let sector = data.partition.start + (at / SECTOR) as u64;
                let piece = data.roots.piece(at);
                if self.verifying {
                    verify(disk, sector, &piece)?;
                } else {
                    disk.write_sectors(sector, &piece)?;
                }
                self.position += piece.len();
            }
        }
        let mut offset = self.position;
        for (index, part) in self.image.parts.into_iter().enumerate() {
            if offset >= part.len() {
                offset -= part.len();
                continue;
            }
            let mut header = [0; SECTOR];
            let bytes = if index == 1
                && offset == 0
                && let Some(data) = &self.data
            {
                header.copy_from_slice(&part[..SECTOR]);
                header[ID..ID + 16].copy_from_slice(&data.tag);
                &header[..]
            } else {
                &part[offset..part.len().min(offset + STEP)]
            };
            let sector = (self.position / SECTOR) as u64;
            if self.verifying {
                verify(disk, sector, bytes)?;
            } else {
                disk.write_sectors(sector, bytes)?;
            }
            self.position += bytes.len();
            break;
        }
        if self.position == total {
            if self.verifying {
                let mut mbr = [0; SECTOR];
                mbr.copy_from_slice(&self.image.parts[0][..SECTOR]);
                if let Some(Persistent { partition, .. }) = &self.data {
                    mbr[462..470]
                        .copy_from_slice(&[0, 0xfe, 0xff, 0xff, DATA_TYPE, 0xfe, 0xff, 0xff]);
                    mbr[470..474].copy_from_slice(&(partition.start as u32).to_le_bytes());
                    mbr[474..478].copy_from_slice(&(partition.sectors as u32).to_le_bytes());
                }
                disk.write(0, &mbr)?;
                disk.flush()?;
                verify(disk, 0, &mbr)?;
                return Ok(100);
            }
            disk.flush()?;
            self.position = SECTOR;
            self.verifying = true;
        }
        Ok(if self.verifying { 50 } else { 0 } + (50 * self.position / total) as u32)
    }
}

fn verify(disk: &mut impl Block, mut sector: u64, bytes: &[u8]) -> Result<(), Error> {
    let mut buffer = [0; 4096];
    for expected in bytes.chunks(buffer.len()) {
        let data = &mut buffer[..expected.len()];
        disk.read_sectors(sector, data)?;
        if data != expected {
            return Err(Error::Corrupt);
        }
        sector += (data.len() / SECTOR) as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};
    const DATA: Partition = data_partition(INSTALL_STORES[INSTALL_STORES.len() - 1]);

    struct Disk {
        capacity: u64,
        data: Vec<[u8; SECTOR]>,
        flushes: u32,
        fault: Option<u64>,
    }

    impl Disk {
        fn new() -> Self {
            Self {
                capacity: (START + VOLUME) as u64,
                data: vec![[0; SECTOR]; 5],
                flushes: 0,
                fault: None,
            }
        }

        // Keep the 65 MiB gap before the two roots sparse.
        fn index(&self, sector: u64) -> usize {
            assert!(sector < self.capacity);
            if sector == self.capacity - 1 {
                4
            } else if sector >= DATA.start {
                5 + (sector - DATA.start) as usize
            } else {
                sector as usize
            }
        }
        fn persistent(data: Partition) -> Self {
            let mut disk = Self::new();
            disk.capacity = data.start + data.sectors;
            let roots = 2 * fs::geometry(data.sectors).unwrap().root_bytes();
            disk.data.resize(5 + roots / SECTOR, [0xa5; SECTOR]);
            disk
        }
    }

    impl Block for Disk {
        fn sectors(&self) -> u64 {
            self.capacity
        }
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            let stored = self.data.get(self.index(sector));
            *out = stored.copied().unwrap_or([0; SECTOR]);
            Ok(())
        }
        fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
            if self.fault == Some(sector) {
                return Err(Error::Device);
            }
            let index = self.index(sector);
            if index >= self.data.len() {
                self.data.resize(index + 1, [0; SECTOR]);
            }
            self.data[index] = *input;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            self.flushes += 1;
            Ok(())
        }
    }

    const IMAGE: Image<'static> = Image {
        parts: [&[1; 2 * SECTOR], &[2; SECTOR], &[3; SECTOR]],
        size: 4 * SECTOR,
    };

    #[test]
    fn rejects_short_disk_and_changed_metadata_before_writing() {
        let mut disk = Disk::new();
        disk.capacity -= 1;
        assert!(Snapshot::read(&mut disk).is_err());
        for index in [0, 1, 4] {
            let mut disk = Disk::new();
            let saved = Snapshot::read(&mut disk).unwrap();
            disk.data[index][27] = 9;
            assert!(CopyJob::begin(IMAGE, &mut disk, &saved, 7).is_err());
            assert_eq!(disk.data[index][27], 9);
            assert_eq!(disk.flushes, 0);
        }
    }

    #[test]
    fn replaces_used_disks_and_invalidates_backup_gpt_before_publication() {
        for gpt in [false, true] {
            let mut disk = Disk::new();
            disk.data[0][450] = if gpt { 0xee } else { 7 };
            disk.data[0][510..].copy_from_slice(&[0x55, 0xaa]);
            disk.data[4] = [42; SECTOR];
            if gpt {
                for index in [1, 4] {
                    disk.data[index][..8].copy_from_slice(b"EFI PART");
                }
            }
            let original = disk.data.clone();
            let saved = Snapshot::read(&mut disk).unwrap();
            let mut job = CopyJob::begin(IMAGE, &mut disk, &saved, 7).unwrap();
            assert_eq!(disk.data, original);
            for progress in [25, 37, 62, 75, 87, 100] {
                assert_eq!(job.advance(&mut disk), Ok(progress));
                assert_eq!(disk.data[0], [u8::from(progress == 100); SECTOR]);
                assert_eq!(disk.data[4], [if gpt { 0 } else { 42 }; SECTOR]);
            }
            assert_eq!(disk.data[1], [1; SECTOR]);
            assert_eq!(disk.flushes, 3);
        }
    }

    #[test]
    fn backup_failure_aborts_before_overwriting_the_old_volume() {
        let mut disk = Disk::new();
        disk.data[0][450] = 0xee;
        disk.data[4][..8].copy_from_slice(b"EFI PART");
        let saved = Snapshot::read(&mut disk).unwrap();
        let mut job = CopyJob::begin(IMAGE, &mut disk, &saved, 7).unwrap();
        disk.fault = Some(disk.capacity - 1);
        assert_eq!(job.advance(&mut disk), Err(Error::Device));
        assert_eq!(disk.data[0][450], 0xee);
        assert_eq!(disk.data[1], [0; SECTOR]);
        assert_eq!(disk.flushes, 0);
    }

    #[test]
    fn publishes_boot_sector_only_after_verification() {
        let mut disk = Disk::new();
        let saved = Snapshot::read(&mut disk).unwrap();
        let mut job = CopyJob::begin(IMAGE, &mut disk, &saved, 7).unwrap();
        for progress in [25, 37, 62, 75, 87, 100] {
            assert_eq!(disk.data[0], [0; SECTOR]);
            assert_eq!(job.advance(&mut disk), Ok(progress));
        }
        assert_eq!(disk.flushes, 2);
        for (index, value) in [1, 1, 2, 3, 0].into_iter().enumerate() {
            assert_eq!(disk.data[index], [value; SECTOR]);
        }
    }

    #[test]
    fn failed_write_leaves_mbr_empty_and_protects_changed_metadata() {
        let mut disk = Disk::new();
        let saved = Snapshot::read(&mut disk).unwrap();
        let mut job = CopyJob::begin(IMAGE, &mut disk, &saved, 7).unwrap();
        disk.fault = Some(2);
        job.advance(&mut disk).unwrap();
        assert_eq!(job.advance(&mut disk), Err(Error::Device));
        assert_eq!(disk.data[0], [0; SECTOR]);
        assert!(CopyJob::begin(IMAGE, &mut disk, &saved, 7).is_err());
    }

    #[test]
    fn readback_mismatch_leaves_mbr_empty() {
        let mut disk = Disk::new();
        let saved = Snapshot::read(&mut disk).unwrap();
        let mut copy = CopyJob::begin(IMAGE, &mut disk, &saved, 7).unwrap();
        for _ in 0..3 {
            copy.advance(&mut disk).unwrap();
        }
        disk.data[1][12] ^= 1;
        assert_eq!(copy.advance(&mut disk), Err(Error::Corrupt));
        assert_eq!(disk.data[0], [0; SECTOR]);
    }

    #[test]
    fn exact_fit_formats_both_banks_and_bounds_the_store() {
        use crate::io::{Basic, Kind, partition::SharedWritable};
        use core::cell::RefCell;
        use std::boxed::Box;

        let mut roots: Box<[[u8; fs::MAX_ROOT_BYTES]; 2]> =
            vec![[0; fs::MAX_ROOT_BYTES]; 2].try_into().unwrap();
        for (i, store) in INSTALL_STORES.into_iter().enumerate() {
            let data = data_partition(store);
            let layout = fs::geometry(data.sectors).unwrap();
            let mut disk = Disk::persistent(data);
            // One sector less selects the next smaller store, if any.
            disk.capacity -= 1;
            let saved = Snapshot::read(&mut disk).unwrap();
            let job = CopyJob::begin(IMAGE, &mut disk, &saved, 7).unwrap();
            assert_eq!(
                job.data.map(|data| data.partition),
                INSTALL_STORES.get(i + 1).copied().map(data_partition)
            );
            disk.capacity += 1;
            let saved = Snapshot::read(&mut disk).unwrap();
            let mut job = CopyJob::begin(IMAGE, &mut disk, &saved, 7).unwrap();
            let mut last = 0;
            loop {
                let before = job.position;
                let progress = job.advance(&mut disk).unwrap();
                assert!(progress >= last && job.position <= before + STEP);
                last = progress;
                if progress == 100 {
                    break;
                }
                assert_eq!(disk.data[0], [0; SECTOR]);
            }
            assert_eq!(&disk.data[2][ID..ID + 16], b"0000000000000007");
            assert_eq!(number(&disk.data[0], 470), data.start as usize);
            assert_eq!(number(&disk.data[0], 474), data.sectors as usize);
            assert!(
                disk.data[5 + layout.root_bytes() / SECTOR..]
                    .iter()
                    .all(|b| *b == [0; SECTOR])
            );
            let owner = RefCell::new(Some(disk));
            let mut view = SharedWritable::new(&owner, data).unwrap();
            assert_eq!(view.write(data.sectors, &[9; SECTOR]), Err(Error::Range));
            let mut store = fs::Store::mount(view, &mut roots).unwrap();
            assert_eq!(store.free_slots(), Ok(layout.files));
            assert_eq!(store.file_limit(), layout.file_bytes);
            let basic = Basic {
                times: [0; 4],
                attributes: 0,
            };
            let name = r"\Device\BootVolume\file.txt"
                .encode_utf16()
                .collect::<Vec<_>>();
            let id = store.create(&name, Kind::File, basic).unwrap();
            store.replace_data(id, b"saved", basic).unwrap();
            let view = store.into_device();
            let mut reopened = fs::Store::mount(view, &mut roots).unwrap();
            let mut bytes = [0; 5];
            assert_eq!(reopened.load(id, &mut bytes), Ok(5));
            assert_eq!(&bytes, b"saved");
            assert_eq!(owner.borrow().as_ref().unwrap().data[1], [1; SECTOR]);
        }
    }

    #[test]
    fn boot_accepts_every_installed_store_and_no_other_partition() {
        use crate::io::partition::scan;

        const TAG: &[u8; 16] = b"0123456789abcdef";
        let put = |sector: &mut [u8; SECTOR], at: usize, value: u32| {
            sector[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        for store in INSTALL_STORES {
            for (sectors, capacity, found) in [
                (store.sectors, store.sectors, true),
                (store.sectors - 1, store.sectors, false),
                (fs::LAYOUTS[0].sectors(), store.sectors, false),
            ] {
                let mut disk = Disk::new();
                disk.capacity = DATA_START + capacity + 1;
                disk.data.resize(START + 1, [0; SECTOR]);
                let mbr = &mut disk.data[0];
                mbr[424] = 4;
                mbr[446] = 0x80;
                mbr[450] = 0xef;
                put(mbr, 454, START as u32);
                put(mbr, 458, VOLUME as u32);
                mbr[466] = DATA_TYPE;
                put(mbr, 470, DATA_START as u32);
                put(mbr, 474, sectors as u32);
                mbr[510..].copy_from_slice(&[0x55, 0xaa]);
                let loader = &mut disk.data[4];
                loader[64..72].copy_from_slice(b"DBBIOS01");
                put(loader, 72, 1);
                put(loader, 76, START as u32 / 4);
                put(loader, 80, SECTOR as u32);
                let package = &mut disk.data[START];
                package[..8].copy_from_slice(b"DBPK0001");
                put(package, 8, SECTOR as u32);
                package[24..ID].copy_from_slice(PREFIX);
                package[ID..ID + 16].copy_from_slice(TAG);
                let table = scan(&mut disk).unwrap().unwrap();
                let expected = found.then(|| data_partition(store));
                assert_eq!(installed_store(&mut disk, &table, TAG), expected);
                assert_eq!(
                    installed_store(&mut disk, &table, b"0000000000000001"),
                    None
                );
            }
        }
    }

    #[test]
    fn only_a_complete_nonzero_install_tag_selects_a_disk() {
        for command in [
            "verbose-boot",
            "verbose-boot dosfs=0000000000000000",
            "verbose-boot dosfs=0123456789abcdef0",
            "verbose-boot dosfs=0123456789abcdeg",
            "verbose-boot dosfs=0123456789abcde",
        ] {
            assert_eq!(store_tag(command), None);
        }
        assert_eq!(
            store_tag("verbose-boot dosfs=0123456789abcdef iwl6300-wifi"),
            Some(&b"0123456789abcdef"[..])
        );
    }

    #[test]
    fn metadata_failure_withholds_mbr() {
        for fault in [true, false] {
            let mut disk = Disk::persistent(DATA);
            let saved = Snapshot::read(&mut disk).unwrap();
            let mut job = CopyJob::begin(IMAGE, &mut disk, &saved, 9).unwrap();
            if fault {
                disk.fault = Some(DATA.start + 128);
            }
            loop {
                match job.advance(&mut disk) {
                    Ok(100) => panic!("published damaged data store"),
                    Ok(_) if job.verifying => disk.data[5][0] = 0,
                    Ok(_) => {}
                    Err(error) => {
                        assert_eq!(error, if fault { Error::Device } else { Error::Corrupt });
                        break;
                    }
                }
            }
            assert_eq!(disk.data[0], [0; SECTOR]);
        }
    }

    #[test]
    fn malformed_segments_do_not_expose_an_image() {
        let mut data = [0; SECTOR * 6];
        data[..8].copy_from_slice(b"DBINST01");
        for i in 0..5 {
            data[8 + 4 * i..12 + 4 * i].copy_from_slice(&(SECTOR as u32).to_le_bytes());
        }
        for bits in [16, 32, 64] {
            assert!(Image::parse(&data, bits).is_none());
            assert!(Image::parse(&data[..SECTOR - 1], bits).is_none());
        }
        data[8..12].copy_from_slice(&0xfffffe00u32.to_le_bytes());
        assert!(Image::parse(&data, 32).is_none());
    }
}
