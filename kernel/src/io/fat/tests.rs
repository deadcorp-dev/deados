extern crate std;
use super::*;
use std::{
    collections::BTreeMap,
    fs::{File as HostFile, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    vec::Vec,
};

struct Memory(Vec<[u8; SECTOR]>);
impl Block for Memory {
    fn sectors(&self) -> u64 {
        self.0.len() as u64
    }
    fn read(&mut self, n: u64, b: &mut [u8; SECTOR]) -> Result<(), Error> {
        *b = *self.0.get(n as usize).ok_or(Error::Range)?;
        Ok(())
    }
    fn write(&mut self, n: u64, b: &[u8; SECTOR]) -> Result<(), Error> {
        *self.0.get_mut(n as usize).ok_or(Error::Range)? = *b;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
#[test]
fn grouped_chain_reads_stop_at_fragment_boundaries() {
    struct Counted {
        inner: Memory,
        calls: Vec<(u64, usize)>,
    }
    impl Block for Counted {
        fn sectors(&self) -> u64 {
            self.inner.sectors()
        }
        fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            self.inner.read(n, out)
        }
        fn read_sectors(&mut self, n: u64, out: &mut [u8]) -> Result<(), Error> {
            self.calls.push((n, out.len()));
            self.inner.read_sectors(n, out)
        }
        fn write(&mut self, n: u64, data: &[u8; SECTOR]) -> Result<(), Error> {
            self.inner.write(n, data)
        }
        fn flush(&mut self) -> Result<(), Error> {
            self.inner.flush()
        }
    }
    let mut inner = floppy();
    let layout = super::super::foreign::probe(&mut inner).unwrap();
    let g = Geometry::read(&mut inner, layout).unwrap();
    let chain = [2, 3, 7, 8];
    let bytes = g.bytes();
    for (i, &cluster) in chain.iter().enumerate() {
        for sector in 0..g.spc {
            inner
                .write(
                    g.sector(cluster).unwrap() + sector as u64,
                    &[0x21 + i as u8; SECTOR],
                )
                .unwrap();
        }
    }
    let mut disk = Counted {
        inner,
        calls: Vec::new(),
    };
    let mut output = std::vec![0;4*bytes];
    FatVolume::<Counted>::read_chain(&mut disk, g, &chain, output.len(), 0, &mut output).unwrap();
    assert_eq!(
        disk.calls,
        [
            (g.sector(2).unwrap(), 2 * bytes),
            (g.sector(7).unwrap(), 2 * bytes)
        ]
    );
    for (i, chunk) in output.chunks(bytes).enumerate() {
        assert!(chunk.iter().all(|&b| b == 0x21 + i as u8));
    }
}
#[test]
fn grouped_fat_chain_edits_preserve_neighbors_and_mirrors() {
    struct Counted {
        inner: Memory,
        reads: usize,
        writes: usize,
    }
    impl Block for Counted {
        fn sectors(&self) -> u64 {
            self.inner.sectors()
        }
        fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            self.reads += 1;
            self.inner.read(n, out)
        }
        fn write(&mut self, n: u64, data: &[u8; SECTOR]) -> Result<(), Error> {
            self.writes += 1;
            self.inner.write(n, data)
        }
        fn flush(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }
    let mut geometry_disk = floppy();
    let layout = super::super::foreign::probe(&mut geometry_disk).unwrap();
    let mut g = Geometry::read(&mut geometry_disk, layout).unwrap();
    for format in [Format::Fat16, Format::Fat32] {
        g.format = format;
        let width = if format == Format::Fat16 { 2 } else { 4 };
        let per_sector = (SECTOR / width) as u32;
        // Non-monotonic chains can revisit a previously edited sector.
        let chain = [2, 5, per_sector + 2, per_sector + 7, 9];
        let mut disk = Counted {
            inner: Memory(std::vec![[0; SECTOR]; 32]),
            reads: 0,
            writes: 0,
        };
        for copy in 0..g.copies {
            let base = (g.reserved + copy * g.fat_sectors) as usize;
            if width == 4 {
                for bytes in disk.inner.0[base..base + 2].iter_mut() {
                    for entry in bytes.chunks_exact_mut(4) {
                        entry.copy_from_slice(&0xa000_0000u32.to_le_bytes());
                    }
                }
                pd(&mut disk.inner.0[base], 3 * width, 0xa000_00a5);
            } else {
                pw(&mut disk.inner.0[base], 3 * width, 0xa5);
            }
        }
        let before = disk.inner.0.clone();
        g.write_chain(&mut disk, &chain, true).unwrap();
        assert_eq!((disk.reads, disk.writes), (6, 6));
        let mut reader = Reader::new(&mut disk, g);
        for (i, &cluster) in chain.iter().enumerate() {
            assert_eq!(reader.entry(cluster).unwrap(), chain.get(i + 1).copied().unwrap_or(g.mask()));
        }
        assert_eq!(reader.entry(3).unwrap(), 0xa5);
        if width == 4 {
            assert_eq!(d(&disk.inner.0[g.reserved as usize], 2 * width) & 0xf000_0000, 0xa000_0000);
        }
        disk.reads = 0;
        disk.writes = 0;
        g.write_chain(&mut disk, &chain, false).unwrap();
        assert_eq!((disk.reads, disk.writes), (6, 6));
        assert_eq!(disk.inner.0, before);
        // A mismatch in the first affected mirrored sector fails closed.
        disk.inner.0[(g.reserved + g.fat_sectors) as usize][0] ^= 1;
        disk.writes = 0;
        assert_eq!(g.write_chain(&mut disk, &chain, true), Err(Error::Corrupt));
        assert_eq!(disk.writes, 0);
    }
}
struct Image(HostFile, u64);
impl Block for Image {
    fn sectors(&self) -> u64 {
        self.1
    }
    fn read(&mut self, n: u64, b: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.0
            .seek(SeekFrom::Start(n * SECTOR as u64))
            .map_err(|_| Error::Device)?;
        self.0.read_exact(b).map_err(|_| Error::Device)
    }
    fn write(&mut self, n: u64, b: &[u8; SECTOR]) -> Result<(), Error> {
        self.0
            .seek(SeekFrom::Start(n * SECTOR as u64))
            .map_err(|_| Error::Device)?;
        self.0.write_all(b).map_err(|_| Error::Device)
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.0.sync_all().map_err(|_| Error::Device)
    }
}
struct Overlay<D> {
    base: D,
    sectors: BTreeMap<u64, [u8; SECTOR]>,
    writes_left: usize,
}
impl<D: Block> Block for Overlay<D> {
    fn sectors(&self) -> u64 {
        self.base.sectors()
    }
    fn read(&mut self, n: u64, b: &mut [u8; SECTOR]) -> Result<(), Error> {
        if let Some(data) = self.sectors.get(&n) {
            *b = *data;
            Ok(())
        } else {
            self.base.read(n, b)
        }
    }
    fn write(&mut self, n: u64, b: &[u8; SECTOR]) -> Result<(), Error> {
        if self.writes_left == 0 {
            return Err(Error::Device);
        }
        self.writes_left -= 1;
        self.sectors.insert(n, *b);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
fn name(s: &str) -> Name {
    Name::new(&s.encode_utf16().collect::<Vec<_>>()).unwrap()
}
const BASIC: Basic = Basic {
    times: [134363232000000000; 4],
    attributes: 32,
};
fn mount<D: Block>(mut device: D, storage: &mut FatStorage) -> FatVolume<'_, D> {
    let layout = super::super::foreign::probe(&mut device).unwrap();
    FatVolume::mount(device, layout, b'D' as u16, storage)
        .map_err(|(_, e)| e)
        .unwrap()
}
fn lookup<D: Block>(vol: &FatVolume<'_, D>, n: &str) -> u64 {
    vol.entries().find(|e| e.name.as_str() == n).unwrap().id
}

fn roundtrip<D: Block>(device: D, storage: &mut FatStorage) -> FatVolume<'_, D> {
    let mut vol = mount(device, storage);
    let before: Vec<_> = vol.entries().collect();
    let existing: Vec<_> = before
        .iter()
        .map(|e| {
            let mut data = std::vec![0;e.length];
            assert_eq!(vol.load(e.id, &mut data).unwrap(), e.length);
            data
        })
        .collect();
    let dest = vol.create(name("rust test note.txt"), BASIC).unwrap();
    assert_eq!(
        vol.create(name("RUST TEST NOTE.txt"), BASIC),
        Err(Error::Duplicate)
    );
    let alias =
        directory::decode_short(&vol.files[vol.slot(dest).unwrap()].unwrap().alias, 0).unwrap();
    assert_eq!(vol.create(alias, BASIC), Err(Error::Duplicate));
    vol.replace_data(dest, b"old\r\n", BASIC).unwrap();
    // More than one FAT sector's worth of clusters (also crosses a FAT12
    // packed-entry boundary on an independently formatted floppy).
    let data: Vec<u8> = (0..220_000).map(|n| (n % 251) as u8).collect();
    let src = vol
        .create(name("rust test temporary note.txt"), BASIC)
        .unwrap();
    vol.replace_data(src, &data, BASIC).unwrap();
    vol.replace_file(src, dest, name("rust test backup note.txt"))
        .unwrap();
    let mut output = std::vec![0;data.len()];
    assert_eq!(vol.load(dest, &mut output).unwrap(), 5);
    assert_eq!(&output[..5], b"old\r\n");
    vol.remove(dest).unwrap();
    // At 255 characters the LFN set spills over a 512-byte FAT32 root
    // cluster. The root must grow instead of truncating the name.
    let long = std::format!("{}.txt", "Long name ".repeat(25) + "a");
    assert_eq!(long.len(), 255);
    vol.rename(src, name(&long)).unwrap();
    vol.flush().unwrap();
    let mut vol = mount(vol.into_device(), storage);
    let id = lookup(&vol, &long);
    assert_eq!(vol.load(id, &mut output).unwrap(), data.len());
    assert_eq!(output, data);
    vol.replace_data(id, b"Rust FAT\r\n", BASIC).unwrap();
    vol.rename(id, name("rust storage note.txt")).unwrap();
    let zero = vol.create(name("EMPTY.TXT"), BASIC).unwrap();
    assert_eq!(vol.load(zero, &mut []).unwrap(), 0);
    vol.remove(zero).unwrap();
    vol.flush().unwrap();
    let mut vol = mount(vol.into_device(), storage);
    let id = lookup(&vol, "rust storage note.txt");
    let n = vol.load(id, &mut output).unwrap();
    assert_eq!(&output[..n], b"Rust FAT\r\n");
    assert_eq!(vol.entries().count(), before.len() + 1);
    for (entry, data) in before.iter().zip(existing) {
        let id = lookup(&vol, entry.name.as_str());
        let mut read = std::vec![0;data.len()];
        assert_eq!(vol.load(id, &mut read).unwrap(), data.len());
        assert_eq!(read, data);
    }
    vol
}

fn floppy() -> Memory {
    let mut disk = Memory(std::vec![[0;SECTOR];2880]);
    let b = &mut disk.0[0];
    b[..3].copy_from_slice(&[0xeb, 0x3c, 0x90]);
    pw(b, 11, 512);
    b[13] = 1;
    pw(b, 14, 1);
    b[16] = 2;
    pw(b, 17, 224);
    pw(b, 19, 2880);
    b[21] = 0xf0;
    pw(b, 22, 9);
    b[510..].copy_from_slice(&[0x55, 0xaa]);
    for i in [1, 10] {
        disk.0[i][..3].copy_from_slice(&[0xf0, 0xff, 0xff]);
    }
    disk
}
#[test]
fn streamed_ranges_abort_without_changing_fat_ownership() {
    use crate::io::storage::test_source::Patch;
    let mut storage = FatStorage::new();
    let mut vol = mount(floppy(), &mut storage);
    let id = vol.create(name("stream.bin"), BASIC).unwrap();
    let old = [0x39; 8195];
    vol.replace_data(id, &old, BASIC).unwrap();
    let mut source = Patch::new(old.len(), 12295, 4093, b"new bytes");
    source.fail_at = Some(4096);
    assert_eq!(
        vol.replace_from(id, 12295, BASIC, &mut source),
        Err(Error::Device)
    );
    assert!(vol.healthy());
    let mut read = [0; 12295];
    assert_eq!(vol.load(id, &mut read), Ok(old.len()));
    assert_eq!(&read[..old.len()], &old);
    let mut vol = mount(vol.into_device(), &mut storage);
    let id = lookup(&vol, "stream.bin");
    let mut source = Patch::new(old.len(), read.len(), 4093, b"new bytes");
    vol.replace_from(id, read.len(), BASIC, &mut source)
        .unwrap();
    let mut vol = mount(vol.into_device(), &mut storage);
    let id = lookup(&vol, "stream.bin");
    let mut expected = [0; 12295];
    expected[..old.len()].copy_from_slice(&old);
    expected[4093..4102].copy_from_slice(b"new bytes");
    assert_eq!(vol.load(id, &mut read), Ok(read.len()));
    assert_eq!(read, expected);
}
#[test]
fn range_reads_cross_fragmented_clusters_and_follow_replacement() {
    let mut storage = FatStorage::new();
    let mut vol = mount(floppy(), &mut storage);
    let a = vol.create(name("a.bin"), BASIC).unwrap();
    vol.replace_data(a, &[1; 512], BASIC).unwrap();
    let b = vol.create(name("b.bin"), BASIC).unwrap();
    vol.replace_data(b, &[2; 512], BASIC).unwrap();
    vol.remove(a).unwrap();
    let id = vol.create(name("range.bin"), BASIC).unwrap();
    let data: [u8; 1537] = core::array::from_fn(|i| (i % 251) as u8);
    vol.replace_data(id, &data, BASIC).unwrap();
    let file = vol.files[vol.slot(id).unwrap()].unwrap();
    let mut chain = [0; MAX_CHAIN];
    assert_eq!(vol.file_chain(file, &mut chain).unwrap(), 4);
    assert_ne!(chain[1], chain[0] + 1);
    let mut out = [0xa5; 1032];
    assert_eq!(vol.read_at(id, 509, &mut out), Ok(1028));
    assert_eq!(&out[..1028], &data[509..]);
    assert_eq!(&out[1028..], &[0xa5; 4]);
    let changed = [0x69; 1537];
    vol.replace_data(id, &changed, BASIC).unwrap();
    assert_eq!(vol.read_at(id, 512, &mut out), Ok(1025));
    assert_eq!(&out[..1025], &changed[512..]);
    assert_eq!(vol.read_at(id, 1537, &mut out), Ok(0));
    assert_eq!(vol.read_at(u64::MAX, 0, &mut out), Err(Error::Missing));
    // Corrupt the in-memory test device's chain, not a mounted live VM.
    let file = vol.files[vol.slot(id).unwrap()].unwrap();
    let geometry = vol.geometry;
    geometry
        .write_fat(vol.device_mut(), file.first, file.first)
        .unwrap();
    out.fill(0xa5);
    assert_eq!(vol.read_at(id, 0, &mut out), Err(Error::Corrupt));
    assert_eq!(out, [0xa5; 1032]);
}
#[test]
fn hot_chain_reuses_only_validated_geometry_and_rechecks_after_invalidation() {
    struct Counted {
        inner: Memory,
        reads: Vec<u64>,
        fail: Option<u64>,
    }
    impl Block for Counted {
        fn sectors(&self) -> u64 {
            self.inner.sectors()
        }
        fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            self.reads.push(n);
            if self.fail == Some(n) {
                return Err(Error::Device);
            }
            self.inner.read(n, out)
        }
        fn write(&mut self, n: u64, bytes: &[u8; SECTOR]) -> Result<(), Error> {
            self.inner.write(n, bytes)
        }
        fn flush(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }
    let mut storage = FatStorage::new();
    let mut vol = mount(
        Counted { inner: floppy(), reads: Vec::new(), fail: None },
        &mut storage,
    );
    let a = vol.create(name("a.bin"), BASIC).unwrap();
    let b = vol.create(name("b.bin"), BASIC).unwrap();
    vol.replace_data(a, &[0x61; 1537], BASIC).unwrap();
    vol.replace_data(b, &[0x62; 1537], BASIC).unwrap();
    let g = vol.geometry;
    let sector_a = g.sector(vol.files[vol.slot(a).unwrap()].unwrap().first).unwrap();
    let mut out = [0; 17];
    vol.device.reads.clear();
    assert_eq!(vol.read_at(a, 0, &mut out), Ok(17));
    assert_eq!(out, [0x61; 17]);
    assert!(vol.device.reads.iter().any(|&n| n < g.root_start));
    vol.device.reads.clear();
    assert_eq!(vol.read_at(a, 3, &mut out), Ok(17));
    assert_eq!(vol.device.reads, [sector_a]);
    // A hot mapping is not a data cache. An I/O failure still propagates
    // without a false successful read and invalidates the mapping.
    vol.device.fail = Some(sector_a);
    out.fill(0xa5);
    assert_eq!(vol.read_at(a, 0, &mut out), Err(Error::Device));
    assert_eq!(out, [0xa5; 17]);
    vol.device.fail = None;
    vol.device.reads.clear();
    assert_eq!(vol.read_at(a, 0, &mut out), Ok(17));
    assert!(vol.device.reads.iter().any(|&n| n < g.root_start));
    vol.device.reads.clear();
    assert_eq!(vol.read_at(b, 0, &mut out), Ok(17));
    assert_eq!(out, [0x62; 17]);
    assert!(vol.device.reads.iter().any(|&n| n < g.root_start));
    // Same identity and length, new physical allocation.
    vol.read_at(a, 0, &mut out).unwrap();
    vol.replace_data(a, &[0x63; 1537], BASIC).unwrap();
    vol.device.reads.clear();
    assert_eq!(vol.read_at(a, 0, &mut out), Ok(17));
    assert_eq!(out, [0x63; 17]);
    assert!(vol.device.reads.iter().any(|&n| n < g.root_start));
    // A failed mirror check must not republish a partial chain.
    let first = vol.files[vol.slot(a).unwrap()].unwrap().first;
    let (at, _) = g.entry_at(first);
    let sector = g.reserved + g.fat_sectors + at / SECTOR as u64;
    vol.device_mut().inner.0[sector as usize][at as usize % SECTOR] ^= 1;
    assert_eq!(vol.read_at(a, 0, &mut out), Err(Error::Corrupt));
    assert!(vol.storage.read_key.is_none());
    assert_eq!(vol.read_at(a, 0, &mut out), Err(Error::Corrupt));
}
#[test]
fn fat12_file_above_old_megabyte_limit_survives_remount() {
    let mut storage = FatStorage::new();
    let mut vol = mount(floppy(), &mut storage);
    let id = vol.create(name("large.bin"), BASIC).unwrap();
    let length = 1024 * 1024 + 123;
    let data: Vec<u8> = (0..length).map(|n| (n % 251) as u8).collect();
    vol.replace_data(id, &data, BASIC).unwrap();
    vol.flush().unwrap();
    let mut vol = mount(vol.into_device(), &mut storage);
    let id = lookup(&vol, "large.bin");
    vol.with_reader(id, |size, read| {
        assert_eq!(size, length);
        let mut page = [0; 4096];
        for at in (0..length).step_by(page.len()) {
            let count = (length - at).min(page.len());
            read(at, &mut page[..count])?;
            assert_eq!(&page[..count], &data[at..at + count]);
        }
        assert_eq!(read(length, &mut page[..1]), Err(Error::Range));
        Ok(())
    })
    .unwrap();
    vol.remove(id).unwrap();
    assert_eq!(vol.entries().count(), 0);
}
#[test]
fn fat12_packed_entries_and_long_names_survive_remount() {
    let mut storage = FatStorage::new();
    let vol = roundtrip(floppy(), &mut storage);
    assert_eq!(vol.layout.format, Format::Fat12);
    let mut disk = vol.into_device();
    let g = Geometry::read(
        &mut disk,
        super::super::foreign::probe(&mut floppy()).unwrap(),
    )
    .unwrap();
    // Cluster 341 straddles byte 511. Its shared nibble must preserve 340.
    g.write_fat(&mut disk, 340, 0xabc).unwrap();
    g.write_fat(&mut disk, 341, 0xdef).unwrap();
    let mut reader = Reader::new(&mut disk, g);
    assert_eq!(reader.entry(340).unwrap(), 0xabc);
    assert_eq!(reader.entry(341).unwrap(), 0xdef);
}
#[test]
fn asymmetric_fat_copies_are_not_mounted() {
    let mut disk = floppy();
    disk.0[10][3] = 1;
    let layout = super::super::foreign::probe(&mut disk).unwrap();
    assert!(matches!(
        FatVolume::mount(disk, layout, b'D' as u16, &mut FatStorage::new()),
        Err((_, Error::Corrupt))
    ));
}

#[test]
#[ignore = "requires a disposable independently formatted FAT image (DEADOS_FAT_TEST_IMAGE)"]
fn formatted_image_roundtrip() {
    let path = std::env::var_os("DEADOS_FAT_TEST_IMAGE").expect("explicit disposable image path");
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    let sectors = f.metadata().unwrap().len() / SECTOR as u64;
    let mut storage = FatStorage::new();
    let volume = roundtrip(Image(f, sectors), &mut storage);
    std::println!(
        "{:?} roundtrip: {} files",
        volume.layout.format,
        volume.entries().count()
    );
    let format = volume.layout.format;
    let copies = volume.geometry.copies as usize;
    let mut failed = mount(
        Overlay {
            base: volume.into_device(),
            sectors: BTreeMap::new(),
            writes_left: if format == Format::Fat12 { 0 } else { copies },
        },
        &mut storage,
    );
    let id = lookup(&failed, "rust storage note.txt");
    assert_eq!(
        failed.replace_data(id, b"interrupted", BASIC),
        Err(Error::Device)
    );
    assert!(!failed.healthy());
    assert_eq!(failed.load(id, &mut [0; 64]), Err(Error::Poisoned));
    if format != Format::Fat12 {
        let mut device = failed.into_device();
        let layout = super::super::foreign::probe(&mut device).unwrap();
        assert!(matches!(
            FatVolume::mount(device, layout, b'D' as u16, &mut storage),
            Err((_, Error::Corrupt))
        ));
    }
}
