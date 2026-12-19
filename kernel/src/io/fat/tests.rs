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
            assert_eq!(
                reader.entry(cluster).unwrap(),
                chain.get(i + 1).copied().unwrap_or(g.mask())
            );
        }
        assert_eq!(reader.entry(3).unwrap(), 0xa5);
        if width == 4 {
            assert_eq!(
                d(&disk.inner.0[g.reserved as usize], 2 * width) & 0xf000_0000,
                0xa000_0000
            );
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

// A FAT12 hierarchy with a fragmented file and two equal leaf names in
// different directories. Neither the writable root owner nor a serializer
// under test generates these directory records.
fn tree_fixture() -> (Memory, Layout, Geometry) {
    fn record(out: &mut [u8], slot: usize, name: &[u8; 11], attr: u8, first: u16, length: u32) {
        let r = &mut out[slot * 32..(slot + 1) * 32];
        r[..11].copy_from_slice(name);
        r[11] = attr;
        pw(r, 26, first);
        pd(r, 28, length);
    }
    let mut disk = floppy();
    let layout = super::super::foreign::probe(&mut disk).unwrap();
    let g = Geometry::read(&mut disk, layout).unwrap();
    for (first, next) in [(2, 0xfff), (3, 0xfff), (4, 7), (7, 0xfff), (5, 0xfff)] {
        g.write_fat(&mut disk, first, next).unwrap();
    }
    record(
        &mut disk.0[g.root_start as usize],
        0,
        b"DOCS       ",
        16,
        2,
        0,
    );
    record(
        &mut disk.0[g.root_start as usize],
        1,
        b"EMPTY      ",
        16,
        5,
        0,
    );
    let dir = &mut disk.0[g.sector(2).unwrap() as usize];
    record(dir, 0, b".          ", 16, 2, 0);
    record(dir, 1, b"..         ", 16, 0, 0);
    record(dir, 2, b"INNER      ", 16, 3, 0);
    record(dir, 3, b"NOTE    TXT", 0, 0, 0);
    let dir = &mut disk.0[g.sector(3).unwrap() as usize];
    record(dir, 0, b".          ", 16, 3, 0);
    record(dir, 1, b"..         ", 16, 2, 0);
    record(dir, 2, b"NOTE    TXT", 0x27, 4, 700);
    let dir = &mut disk.0[g.sector(5).unwrap() as usize];
    record(dir, 0, b".          ", 16, 5, 0);
    record(dir, 1, b"..         ", 16, 0, 0);
    disk.0[g.sector(4).unwrap() as usize].fill(0x41);
    disk.0[g.sector(7).unwrap() as usize].fill(0x42);
    (disk, layout, g)
}

#[derive(Clone)]
struct Sparse {
    capacity: u64,
    sectors: BTreeMap<u64, [u8; SECTOR]>,
    grouped: usize,
    payload_at: u64,
    payload_reads: usize,
}
impl Block for Sparse {
    fn sectors(&self) -> u64 {
        self.capacity
    }
    fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
        if n >= self.capacity {
            return Err(Error::Range);
        }
        if n >= self.payload_at {
            self.payload_reads += 1;
        }
        *out = self.sectors.get(&n).copied().unwrap_or([0; SECTOR]);
        Ok(())
    }
    fn read_sectors(&mut self, n: u64, out: &mut [u8]) -> Result<(), Error> {
        super::super::storage::check_sectors(self.capacity, n, out.len())?;
        if out.len() > SECTOR {
            self.grouped += 1;
        }
        for (i, sector) in out.chunks_exact_mut(SECTOR).enumerate() {
            self.read(n + i as u64, sector.try_into().unwrap())?;
        }
        Ok(())
    }
    fn write(&mut self, n: u64, bytes: &[u8; SECTOR]) -> Result<(), Error> {
        if n >= self.capacity {
            return Err(Error::Range);
        }
        self.sectors.insert(n, *bytes);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

fn large_sparse_fat32() -> (Sparse, Layout, Geometry, u32, u32) {
    sparse_fat32(INLINE_CLUSTERS + 4096)
}

fn sparse_fat32(clusters: u32) -> (Sparse, Layout, Geometry, u32, u32) {
    let fat = (u64::from(clusters + 2) * 4).div_ceil(SECTOR as u64);
    let heap = 32 + 2 * fat;
    let root = clusters - 8;
    let first = clusters - 4;
    let tail = clusters - 1;
    let mut disk = Sparse {
        capacity: heap + u64::from(clusters),
        sectors: BTreeMap::new(),
        grouped: 0,
        payload_at: heap + u64::from(first - 2),
        payload_reads: 0,
    };
    let mut boot = [0; SECTOR];
    boot[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
    pw(&mut boot, 11, 512);
    boot[13] = 1;
    pw(&mut boot, 14, 32);
    boot[16] = 2;
    boot[21] = 0xf8;
    pd(&mut boot, 32, disk.capacity as u32);
    pd(&mut boot, 36, fat as u32);
    pd(&mut boot, 44, root);
    boot[71..82].copy_from_slice(b"LARGE FAT32");
    boot[510..].copy_from_slice(&[0x55, 0xaa]);
    disk.write(0, &boot).unwrap();
    let layout = super::super::foreign::probe(&mut disk).unwrap();
    assert_eq!(layout.format, Format::Fat32);
    let g = Geometry::read_only(&mut disk, layout).unwrap();
    for (n, value) in [
        (0, 0x0fff_fff8),
        (1, g.mask()),
        (root, g.mask()),
        (first, tail),
        (tail, g.mask()),
    ] {
        g.write_fat(&mut disk, n, value).unwrap();
    }
    let mut dir = [0; SECTOR];
    dir[..11].copy_from_slice(b"NOTE    TXT");
    dir[11] = 32;
    pw(&mut dir, 20, (first >> 16) as u16);
    pw(&mut dir, 26, first as u16);
    pd(&mut dir, 28, 700);
    disk.write(g.sector(root).unwrap(), &dir).unwrap();
    disk.write(g.sector(first).unwrap(), &[b'A'; SECTOR])
        .unwrap();
    disk.write(g.sector(tail).unwrap(), &[b'B'; SECTOR])
        .unwrap();
    disk.payload_reads = 0;
    (disk, layout, g, first, tail)
}

fn relative(path: &str) -> Vec<u16> {
    path.encode_utf16().collect()
}

const DIRECTORY: Basic = Basic {
    attributes: 16,
    ..BASIC
};

#[test]
fn fat32_space_and_file_attributes_follow_durable_directory_entries() {
    let (disk, _, g, _, _) = sparse_fat32(70003);
    let mut storage = FatStorage::new();
    let mut vol = mount(disk, &mut storage);
    let initial = (g.count, g.count - 3, 1);
    assert_eq!(vol.space(), initial);
    let file = lookup(&vol, "NOTE.TXT");
    let basic = vol.entries().find(|e| e.id == file).unwrap().basic;
    let flags = |attributes| Basic {
        attributes,
        ..basic
    };
    for bad in [0, 0x10, 0x81, 0x100] {
        assert_eq!(vol.set_basic(file, flags(bad)), Err(Error::Unsupported));
    }
    vol.set_basic(file, flags(3)).unwrap();
    assert_eq!(vol.space(), initial);
    assert_eq!(vol.device_mut().payload_reads, 0);
    let mut vol = mount(vol.into_device(), &mut storage);
    let file = lookup(&vol, "NOTE.TXT");
    assert_eq!(vol.entries().next().unwrap().basic, flags(3));
    let mut data = [0; 700];
    assert_eq!(vol.read_at(file, 0, &mut data), Ok(700));
    assert_eq!(&data[..512], &[b'A'; 512]);
    assert_eq!(&data[512..], &[b'B'; 188]);
    vol.set_basic(file, flags(0x80)).unwrap();
    let mut vol = mount(vol.into_device(), &mut storage);
    assert_eq!(vol.entries().next().unwrap().basic, flags(0x80));
    let file = lookup(&vol, "NOTE.TXT");
    vol.replace_data(file, &[9; 1025], flags(0x22)).unwrap();
    assert_eq!(vol.space(), (g.count, g.count - 4, 1));
    let mut vol = mount(vol.into_device(), &mut storage);
    assert_eq!(vol.entries().next().unwrap().basic, flags(0x22));
    vol.remove(lookup(&vol, "NOTE.TXT")).unwrap();
    assert_eq!(vol.space(), (g.count, g.count - 1, 1));
}

#[test]
fn fat32_metadata_failure_never_publishes_attributes() {
    let (base, _, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let disk = Overlay {
        base,
        sectors: BTreeMap::new(),
        writes_left: 2,
    };
    let mut vol = mount(disk, &mut storage);
    let file = lookup(&vol, "NOTE.TXT");
    assert_eq!(
        vol.set_basic(
            file,
            Basic {
                attributes: 3,
                ..BASIC
            }
        ),
        Err(Error::Device)
    );
    assert!(!vol.healthy());
    assert_eq!(vol.entries().next().unwrap().basic.attributes, 32);
}

#[test]
fn fat32_maximum_file_survives_failed_replacement_and_shrink() {
    use crate::io::foreign::{CAPACITY, Format, MAX_FILE_BYTES};
    assert_eq!(Format::Fat16.file_limit(), CAPACITY);
    let (disk, _, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut vol = mount(disk, &mut storage);
    let id = vol.create(name("large.bin"), BASIC).unwrap();
    let mut data = std::vec![0x37; MAX_FILE_BYTES];
    for edge in [CAPACITY, 2 * CAPACITY, MAX_FILE_BYTES] {
        data[edge - 1] = (edge / CAPACITY) as u8;
    }
    vol.replace_data(id, &data, BASIC).unwrap();
    // There is room for the original but not a second full chain.
    data.fill(0x99);
    assert_eq!(vol.replace_data(id, &data, BASIC), Err(Error::Full));
    data.push(0);
    assert_eq!(vol.replace_data(id, &data, BASIC), Err(Error::Unsupported));
    assert!(vol.healthy());

    let mut vol = mount(vol.into_device(), &mut storage);
    let id = lookup(&vol, "large.bin");
    for edge in [CAPACITY, 2 * CAPACITY, MAX_FILE_BYTES] {
        let mut out = [0; 3];
        let last = edge == MAX_FILE_BYTES;
        assert_eq!(
            vol.read_at(id, edge - 2, &mut out),
            Ok(if last { 2 } else { 3 })
        );
        assert_eq!(
            out,
            [0x37, (edge / CAPACITY) as u8, if last { 0 } else { 0x37 }]
        );
    }
    assert_eq!(vol.read_at(id, MAX_FILE_BYTES, &mut [0]), Ok(0));
    vol.replace_data(id, b"tiny", BASIC).unwrap();
    let mut vol = mount(vol.into_device(), &mut storage);
    let id = lookup(&vol, "large.bin");
    let mut out = [0; 4];
    assert_eq!(vol.read_at(id, 0, &mut out), Ok(4));
    assert_eq!(&out, b"tiny");
    vol.remove(id).unwrap();
    let vol = mount(vol.into_device(), &mut storage);
    assert_eq!(vol.count(), 1);
}

#[test]
fn fat32_directory_capacity_does_not_widen_cluster_geometry() {
    let (mut disk, _, g, _, _) = sparse_fat32(70000);
    for spc in [64u8, 128] {
        disk.capacity = g.heap + u64::from(g.count) * u64::from(spc);
        let boot = disk.sectors.get_mut(&0).unwrap();
        boot[13] = spc;
        pd(boot, 32, disk.capacity as u32);
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        assert_eq!(layout.format, Format::Fat32);
        for geometry in [
            Geometry::read(&mut disk, layout),
            Geometry::read_only(&mut disk, layout),
        ] {
            if spc == 64 {
                assert_eq!(geometry.unwrap().bytes(), 32 * 1024);
            } else {
                assert!(matches!(geometry, Err(Error::Unsupported)));
            }
        }
    }
}

#[test]
fn fat32_directory_growth_rollback_and_last_slot_identity() {
    let (disk, layout, g, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    // NOTE.TXT occupies the first slot. Fill 194 sets of 21 slots,
    // one set of 20, and a final short name at the end of 128 KiB.
    for i in 0..194 {
        let long = std::format!("{i:03}{}", "x".repeat(252));
        v.create(name(&long), BASIC).unwrap();
    }
    v.create(name(&"y".repeat(247)), BASIC).unwrap();
    let last = v.create(name("LAST.TXT"), BASIC).unwrap();
    assert_eq!(v.files[v.slot(last).unwrap()].unwrap().start, 4095);
    assert_eq!(v.root.sectors, 256);
    let tail = v.root.clusters[v.root.cluster_len - 1];
    let before = v.device.sectors.clone();
    assert_eq!(v.create(name("NEW.TXT"), BASIC), Err(Error::Full));
    // The failed rename erased LAST.TXT only in the unpublished plan.
    assert_eq!(v.rename(last, name("a longer name.txt")), Err(Error::Full));
    assert_eq!(v.device.sectors, before);
    v.replace_data(last, b"tail", BASIC).unwrap();
    let mut ro = ReadOnlyFat::mount(
        v.into_device(),
        layout,
        68,
        &mut storage,
        &mut [0; BITMAP_BYTES],
    )
    .map_err(|(_, e)| e)
    .unwrap();
    let (entry, next, _) = ro.directory_next(None, 4095).unwrap().unwrap();
    assert_eq!(entry.name.as_str(), "LAST.TXT");
    assert_eq!(entry.id as u16, 4096);
    assert_eq!(next, 4096);
    assert!(ro.directory_next(None, next).unwrap().is_none());
    let mut out = [0; 4];
    assert_eq!(ro.read_at(entry.id, 0, &mut out), Ok(4));
    assert_eq!(&out, b"tail");
    let mut v = mount(ro.into_device(), &mut storage);
    v.remove(lookup(&v, "LAST.TXT")).unwrap();
    let new = v.create(name("NEW.TXT"), BASIC).unwrap();
    assert_eq!(v.files[v.slot(new).unwrap()].unwrap().start, 4095);
    let mut disk = v.into_device();
    // Damage the last long-name checksum in the final sector.
    let mut bad = disk.clone();
    let sector = bad.sectors.get_mut(&g.sector(tail).unwrap()).unwrap();
    assert_eq!(sector[13 * 32 + 11], 0x0f);
    sector[13 * 32 + 13] ^= 1;
    assert!(matches!(
        FatVolume::mount(bad.clone(), layout, 68, &mut storage),
        Err((_, Error::Corrupt))
    ));
    assert!(matches!(
        ReadOnlyFat::mount(bad, layout, 68, &mut storage, &mut [0; BITMAP_BYTES]),
        Err((_, Error::Corrupt))
    ));
    // Extend the chain one more sector without adding any live entries.
    // The bound is on the physical directory, even with an empty tail.
    g.write_fat(&mut disk, tail, 4000).unwrap();
    g.write_fat(&mut disk, 4000, g.mask()).unwrap();
    let before = disk.sectors.clone();
    let Err((disk, Error::Unsupported)) = FatVolume::mount(disk, layout, 68, &mut storage) else {
        panic!("oversized directory admitted")
    };
    assert_eq!(disk.sectors, before);
    assert!(matches!(
        ReadOnlyFat::mount(disk, layout, 68, &mut storage, &mut [0; BITMAP_BYTES]),
        Err((_, Error::Unsupported))
    ));
}

#[test]
fn fat32_catalog_capacity_aliases_and_reuse() {
    let (disk, layout, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    // All long names compete for the same short prefix. Cross the
    // two-digit suffix boundary and fill the catalog exactly.
    let mut last = 0;
    for n in 1..BLOCK_FILES {
        last = v
            .create(name(&std::format!("collision {n:03}.txt")), BASIC)
            .unwrap();
    }
    assert_eq!(v.count(), 256);
    let alias = v.files[v.slot(last).unwrap()].unwrap().alias;
    assert_eq!(&alias, b"COLL~255TXT");
    let before = v.device.sectors.clone();
    assert_eq!(v.create(name("no room"), DIRECTORY), Err(Error::Full));
    assert_eq!(v.device.sectors, before);
    v.replace_data(last, b"tail", BASIC).unwrap();
    v.rename(last, name("last.txt")).unwrap();
    let old = lookup(&v, "collision 100.txt");
    v.remove(old).unwrap();
    assert_eq!(v.count(), 255);
    let new = v.create(name("replacement.txt"), BASIC).unwrap();
    assert_ne!(old, new);
    assert_eq!(v.slot(old), Err(Error::Missing));
    assert_eq!(v.count(), BLOCK_FILES);
    let disk = v.into_device();
    let before = disk.sectors.clone();
    let Err((disk, Error::Full, storage)) =
        FatVolume::try_mount(disk, layout, 68, &mut storage, BLOCK_FILES - 1)
    else {
        panic!("oversized catalog admitted")
    };
    assert_eq!(before, disk.sectors);
    let mut v = mount(disk, storage);
    assert_eq!(v.entries().count(), BLOCK_FILES);
    let mut bytes = [0; 4];
    assert_eq!(v.load(lookup(&v, "last.txt"), &mut bytes), Ok(4));
    assert_eq!(&bytes, b"tail");
    let (small, _, _, _, _) = sparse_fat32(70000);
    let _ = v.into_device();
    let fresh = mount(small, storage);
    assert_eq!(fresh.entries().count(), 1);
    assert_eq!(fresh.count(), 1);
}

impl<'a> Workspace<'a> for core::slice::IterMut<'a, CatalogBlock> {
    fn block(&mut self) -> Result<&'a mut CatalogBlock, Error> {
        self.next().ok_or(Error::Full)
    }
}

#[test]
fn fat32_grows_on_create_and_reuses_borrowed_catalog_after_failed_import() {
    let (disk, layout, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut blocks = [CatalogBlock::new()];
    let mut v = mount(disk, &mut storage);
    let first = lookup(&v, "NOTE.TXT");
    for i in 1..BLOCK_FILES {
        v.create(name(&std::format!("F{i:03}.TXT")), BASIC).unwrap();
    }
    let before = v.device.sectors.clone();
    assert_eq!(v.reserve_create(&mut ()), Err(Error::Full));
    assert_eq!(v.create(name("EXTRA.TXT"), BASIC), Err(Error::Full));
    assert_eq!(v.device.sectors, before);
    v.reserve_create(&mut blocks.iter_mut()).unwrap();
    let extra = v.create(name("EXTRA.TXT"), BASIC).unwrap();
    assert_eq!(v.slot(first), Ok(0));
    assert_eq!(v.slot(extra), Ok(BLOCK_FILES));
    v.remove(first).unwrap();
    v.reserve_create(&mut ()).unwrap();
    let new = v.create(name("NEW.TXT"), BASIC).unwrap();
    assert_eq!(v.slot(new), Ok(0));
    assert_ne!(new, first);
    assert_eq!(v.slot(extra), Ok(BLOCK_FILES));
    v.replace_data(extra, b"saved", BASIC).unwrap();
    v.create(name("DELETE.TXT"), BASIC).unwrap();
    let disk = v.into_device();
    let before = disk.sectors.clone();
    let Err((disk, Error::Full, _)) = FatVolume::try_mount_with_workspace(
        disk,
        layout,
        68,
        &mut storage,
        BLOCK_FILES + 1,
        &mut blocks.iter_mut(),
    ) else {
        panic!("shared budget exceeded")
    };
    assert_eq!(disk.sectors, before);
    let mut v = FatVolume::try_mount_with_workspace(
        disk,
        layout,
        68,
        &mut storage,
        FILES,
        &mut blocks.iter_mut(),
    )
    .map_err(|(_, e, _)| e)
    .unwrap();
    let mut data = [0; 5];
    assert_eq!(v.load(lookup(&v, "EXTRA.TXT"), &mut data), Ok(5));
    assert_eq!(&data, b"saved");
    v.remove(lookup(&v, "DELETE.TXT")).unwrap();
    let v = FatVolume::try_mount_with_workspace(
        v.into_device(),
        layout,
        68,
        &mut storage,
        FILES,
        &mut blocks.iter_mut(),
    )
    .map_err(|(_, e, _)| e)
    .unwrap();
    assert_eq!(v.count(), BLOCK_FILES + 1);
    assert_eq!(v.entries().count(), v.count());
}

#[test]
fn full_fat32_tree_refuses_new_entries_but_still_saves_and_remounts() {
    let (disk, layout, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut blocks: Vec<_> = (0..EXTRA_BLOCKS).map(|_| CatalogBlock::new()).collect();
    let mut donor = blocks.iter_mut();
    let mut v = mount(disk, &mut storage);
    for i in 0..4 {
        v.create(name(&std::format!("SET{i}")), DIRECTORY).unwrap();
    }
    let mut last = 0;
    for i in 0..FILES - 5 {
        v.reserve_create(&mut donor).unwrap();
        let path = relative(&std::format!(r"SET{}\F{i:04}.TXT", i % 4));
        last = v.create_path(&path, BASIC).unwrap();
    }
    assert_eq!(v.count(), FILES);
    assert_eq!(donor.len(), 0);
    let before = v.device.sectors.clone();
    assert_eq!(v.reserve_create(&mut donor), Err(Error::Full));
    assert_eq!(v.create(name("EXTRA.TXT"), BASIC), Err(Error::Full));
    assert_eq!(v.device.sectors, before);
    v.replace_data(last, b"full", BASIC).unwrap();
    let disk = v.into_device();
    let mut v = FatVolume::try_mount_with_workspace(
        disk,
        layout,
        68,
        &mut storage,
        FILES,
        &mut blocks.iter_mut(),
    )
    .map_err(|(_, e, _)| e)
    .unwrap();
    assert_eq!(v.entries().count(), FILES);
    let last = lookup(&v, &std::format!("F{:04}.TXT", FILES - 6));
    let mut bytes = [0; 4];
    assert_eq!(v.load(last, &mut bytes), Ok(4));
    assert_eq!(&bytes, b"full");
    v.remove(last).unwrap();
    v.reserve_create(&mut ()).unwrap();
    v.create(name("EXTRA.TXT"), BASIC).unwrap();
    assert_eq!(v.count(), FILES);
}

#[test]
fn fat32_extra_capacity_preserves_each_volume_reservation() {
    assert_eq!(foreign::fat32_limit([].into_iter()), FILES);
    assert_eq!(foreign::fat32_limit([FILES, 8, 0].into_iter()), 16);
    assert_eq!(foreign::fat32_limit([FILES, 16].into_iter()), 8);
    assert_eq!(foreign::fat32_limit([FILES - 1, 16].into_iter()), 9);
    assert_eq!(foreign::fat32_limit([16].into_iter()), FILES);
}

#[test]
fn fat32_import_uses_the_stored_alias_without_regenerating_it() {
    let (disk, layout, g, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let long = "travel report.pdf";
    let id = v.create(name(long), BASIC).unwrap();
    let file = v.files[v.slot(id).unwrap()].unwrap();
    let mut disk = v.into_device();
    // Model an external writer that chose a different, non-tilde alias.
    let alias = b"TRIP    PDF";
    let check = alias
        .iter()
        .fold(0u8, |sum, &b| sum.rotate_right(1).wrapping_add(b));
    let root = disk
        .sectors
        .get_mut(&g.sector(g.root_cluster).unwrap())
        .unwrap();
    let short = file.start + file.slots - 1;
    root[short * 32..short * 32 + 11].copy_from_slice(alias);
    for slot in file.start..short {
        root[slot * 32 + 13] = check;
    }
    let v = mount(disk, &mut storage);
    let mut out = [0; 512];
    let len = v
        .expand_aliases(&relative("trip.pdf"), true, &mut out)
        .unwrap()
        .unwrap();
    assert_eq!(&out[..len], relative(long));
    assert_eq!(
        v.expand_aliases(&relative("TRAVEL~1.PDF"), true, &mut out),
        Ok(None)
    );
    let mut ro = ReadOnlyFat::mount(
        v.into_device(),
        layout,
        68,
        &mut storage,
        &mut [0; BITMAP_BYTES],
    )
    .map_err(|(_, e)| e)
    .unwrap();
    assert_eq!(
        ro.lookup(&relative("TRIP.PDF"), false, &mut out)
            .unwrap()
            .0
            .name
            .as_str(),
        long
    );
    assert!(matches!(
        ro.lookup(&relative("trip.pdf"), false, &mut out),
        Err(foreign::LookupError::MissingName)
    ));
}

#[test]
fn fat32_aliases_follow_the_catalog_and_resolve_to_one_record() {
    let (disk, layout, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    assert_eq!(v.short_name(lookup(&v, "NOTE.TXT")).unwrap(), [0; 12]);
    let dir = v.create(name("Project files"), DIRECTORY).unwrap();
    let first = v
        .create_path(&relative(r"Project files\report one.txt"), BASIC)
        .unwrap();
    let second = v
        .create_path(&relative(r"Project files\report two.txt"), BASIC)
        .unwrap();
    assert!(
        v.short_name(dir)
            .unwrap()
            .starts_with(&relative("PROJEC~1"))
    );
    assert_eq!(
        v.short_name(first).unwrap().as_slice(),
        relative("REPORT~1.TXT")
    );
    assert_eq!(
        v.short_name(second).unwrap().as_slice(),
        relative("REPORT~2.TXT")
    );
    let mut out = [0; 512];
    let alias = relative(r"projec~1\report~2.txt");
    let full = relative(r"Project files\report two.txt");
    let len = v.expand_aliases(&alias, true, &mut out).unwrap().unwrap();
    assert_eq!(&out[..len], full);
    assert_eq!(v.expand_aliases(&alias, false, &mut out), Ok(None));
    assert_eq!(
        v.expand_aliases(&alias, true, &mut out[..len - 1]),
        Err(Error::Range)
    );
    assert_eq!(v.expand_aliases(&full, true, &mut out), Ok(None));
    let len = v
        .expand_aliases(&relative(r"PROJEC~1\New.txt"), false, &mut out)
        .unwrap()
        .unwrap();
    assert_eq!(&out[..len], relative(r"Project files\New.txt"));
    v.remove(first).unwrap();
    assert_eq!(v.short_name(first), Err(Error::Missing));
    assert_eq!(
        v.expand_aliases(&relative(r"Project files\REPORT~1.TXT"), true, &mut out),
        Ok(None)
    );
    v.replace_data(second, b"saved", BASIC).unwrap();
    let mut ro = ReadOnlyFat::mount(
        v.into_device(),
        layout,
        68,
        &mut storage,
        &mut [0; BITMAP_BYTES],
    )
    .map_err(|(_, e)| e)
    .unwrap();
    let (by_long, _) = ro.lookup(&full, false, &mut out).unwrap();
    assert!(matches!(
        ro.lookup(&alias, false, &mut out),
        Err(foreign::LookupError::MissingPath)
    ));
    let (by_short, len) = ro.lookup(&alias, true, &mut out).unwrap();
    assert_eq!(by_long.id, by_short.id);
    assert!(out[..len].ends_with(&full));
    let (parent, _) = ro.lookup(&relative("PROJEC~1"), false, &mut out).unwrap();
    let (child, next, _, short) = ro
        .directory_next_with_short(Some(parent.id), 0)
        .unwrap()
        .unwrap();
    assert_eq!(child.id, by_long.id);
    assert_eq!(short.as_slice(), relative("REPORT~2.TXT"));
    assert!(
        ro.directory_next_with_short(Some(parent.id), next)
            .unwrap()
            .is_none()
    );
    let mut bytes = [0; 5];
    assert_eq!(ro.read_at(by_short.id, 0, &mut bytes), Ok(5));
    assert_eq!(&bytes, b"saved");
}

#[test]
fn fat32_unicode_names_round_trip_in_utf16_units() {
    let (disk, layout, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let parent = "Caf\u{e9}";
    let alternate = "CAF\u{c9}";
    v.create_path(&relative(parent), DIRECTORY).unwrap();
    // Exactly 13 units, then 26 units with a pair straddling a record.
    let old = std::format!("{parent}\\{}", "\u{6771}".repeat(13));
    let file = v.create_path(&relative(&old), BASIC).unwrap();
    assert_eq!(v.files[v.slot(file).unwrap()].unwrap().slots, 2);
    v.replace_data(file, b"hello", BASIC).unwrap();
    let leaf = "abcdefghijkl\u{1f600}\u{394}elta123.txt";
    let dest = std::format!("{alternate}\\{leaf}");
    let other = relative(&std::format!("{alternate}\\{}", leaf.to_lowercase()));
    v.rename_path(file, &relative(&dest)).unwrap();
    assert_eq!(v.files[v.slot(file).unwrap()].unwrap().slots, 3);
    let large = "\u{6771}".repeat(255);
    v.create_path(&relative(&large), BASIC).unwrap();
    let mut v = mount(v.into_device(), &mut storage);
    let before = v.device.sectors.clone();
    assert_eq!(v.create_path(&other, BASIC), Err(Error::Duplicate));
    for path in [
        std::vec![0xd800],
        std::vec![0xdc00],
        std::vec![0xffff],
        relative(&"\u{1f600}".repeat(128)),
    ] {
        assert_eq!(v.create_path(&path, BASIC), Err(Error::Unsupported));
    }
    assert_eq!(v.device.sectors, before);
    let mut ro = ReadOnlyFat::mount(
        v.into_device(),
        layout,
        68,
        &mut storage,
        &mut [0; BITMAP_BYTES],
    )
    .map_err(|(_, e)| e)
    .unwrap();
    let mut canonical = [0; 512];
    assert!(matches!(
        ro.lookup(&other, false, &mut canonical),
        Err(foreign::LookupError::MissingPath)
    ));
    let (entry, n) = ro.lookup(&other, true, &mut canonical).unwrap();
    assert_eq!(entry.name.as_str(), leaf);
    assert!(canonical[..n].ends_with(&relative(&std::format!("\\{parent}\\{leaf}"))));
    let mut bytes = [0; 5];
    assert_eq!(ro.read_at(entry.id, 0, &mut bytes), Ok(5));
    assert_eq!(&bytes, b"hello");
    assert_eq!(
        ro.lookup(&relative(&large), false, &mut canonical)
            .unwrap()
            .0
            .name
            .as_str(),
        large
    );
}

#[test]
fn fat32_rejects_malformed_or_colliding_unicode_records() {
    let (disk, layout, g, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    v.create_path(&[0xe9], BASIC).unwrap();
    v.create_path(&[0xea], BASIC).unwrap();
    let original = v.into_device();
    for (unit, error) in [
        (0xc9, Error::Corrupt),
        (0xd800, Error::Unsupported),
        (0xffff, Error::Corrupt),
    ] {
        let mut disk = original.clone();
        let sector = disk
            .sectors
            .get_mut(&g.sector(g.root_cluster).unwrap())
            .unwrap();
        assert_eq!(sector[3 * 32 + 11], 0x0f);
        pw(sector, 3 * 32 + 1, unit);
        assert!(
            matches!(FatVolume::mount(disk.clone(),layout,68,&mut storage),Err((_, e)) if e == error)
        );
        assert!(
            matches!(ReadOnlyFat::mount(disk,layout,68,&mut storage,&mut [0;BITMAP_BYTES]),Err((_, e)) if e == error)
        );
    }
    for format in [Format::Fat12, Format::Fat16] {
        assert!(matches!(
            component(format, &[0xe9]),
            Err(Error::Unsupported)
        ));
    }
}

#[test]
fn fat32_moves_preserve_identity_across_fragmented_parent_directories() {
    let (disk, _, g, first, tail) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let file = lookup(&v, "NOTE.TXT");
    let slot = v.slot(file).unwrap();
    let source = v.create(name("SRC"), DIRECTORY).unwrap();
    v.create(name("DST"), DIRECTORY).unwrap();
    for i in 0..13 {
        v.create_path(&relative(&std::format!(r"SRC\F{i:02}.TXT")), BASIC)
            .unwrap();
    }
    v.create_path(&relative(r"DST\occupied name.txt"), BASIC)
        .unwrap();
    let count = v.count();
    let long = std::format!(r"SRC\{}", "x".repeat(255));
    v.rename_path(file, &relative(&long)).unwrap();
    let old = v.files[slot].unwrap();
    assert_eq!((old.start, old.slots), (15, 21));
    assert_ne!(v.root.clusters[0] + 1, v.root.clusters[1]);
    let before = v.device.sectors.clone();
    for (path, error) in [
        (r"dst\OCCUPIED NAME.TXT", Error::Duplicate),
        (r"DST\OCCUPI~1.TXT", Error::Duplicate),
        (r"missing\other.txt", Error::Missing),
    ] {
        assert_eq!(v.rename_path(file, &relative(path)), Err(error));
    }
    assert_eq!(
        v.rename_path(source, &relative(r"SRC\folder")),
        Err(Error::Unsupported)
    );
    assert_eq!(v.device.sectors, before);
    v.rename_path(file, &relative(r"dst\moved note.txt"))
        .unwrap();
    assert_eq!(v.slot(file), Ok(slot));
    let moved = v.files[slot].unwrap();
    assert_eq!(moved.first, first);
    assert_eq!(moved.entry.basic, old.entry.basic);
    assert_eq!(v.count(), count);
    let mut path = [0; 512];
    let (_, n) = v.record(slot, &mut path).unwrap();
    assert_eq!(
        &path[..n],
        relative(r"\Device\BootVolume\Volumes\D\DST\moved note.txt")
    );
    let mut out = [0; 2];
    assert_eq!(v.read_at(file, 511, &mut out), Ok(2));
    assert_eq!(&out, b"AB");
    assert_eq!(Reader::new(&mut v.device, g).entry(first), Ok(tail));
    // Reload the old parent and reuse the three-sector gap.
    v.create_path(&relative(&long), BASIC).unwrap();
    let mut v = mount(v.into_device(), &mut storage);
    let file = lookup(&v, "moved note.txt");
    v.rename(file, name("BACK.TXT")).unwrap();
    let mut v = mount(v.into_device(), &mut storage);
    let file = lookup(&v, "BACK.TXT");
    assert_eq!(v.read_at(file, 511, &mut out), Ok(2));
    assert_eq!(&out, b"AB");
    assert_eq!(v.count(), count + 1);
}

#[test]
fn fat32_move_into_full_directory_keeps_source_until_retry() {
    let (disk, _, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let file = lookup(&v, "NOTE.TXT");
    v.create(name("DST"), DIRECTORY).unwrap();
    // Two dot slots plus 194 * 21 and 20 long-name slots fill 128 KiB.
    for i in 0..194 {
        let path = std::format!(r"DST\{i:03}{}", "x".repeat(252));
        v.create_path(&relative(&path), BASIC).unwrap();
    }
    let path = std::format!(r"DST\{}", "y".repeat(247));
    let filler = v.create_path(&relative(&path), BASIC).unwrap();
    let before = v.device.sectors.clone();
    let target = relative(r"DST\moved.txt");
    assert_eq!(v.rename_path(file, &target), Err(Error::Full));
    assert_eq!(v.device.sectors, before);
    assert_eq!(lookup(&v, "NOTE.TXT"), file);
    let mut data = [0; 2];
    assert_eq!(v.read_at(file, 511, &mut data), Ok(2));
    assert_eq!(&data, b"AB");
    v.remove(filler).unwrap();
    v.rename_path(file, &target).unwrap();
    let v = mount(v.into_device(), &mut storage);
    assert!(!v.entries().any(|entry| entry.name.as_str() == "NOTE.TXT"));
    assert!(v.entries().any(|entry| entry.name.as_str() == "moved.txt"));
}

#[test]
fn fat32_failure_retiring_source_keeps_data_and_rejects_dirty_remount() {
    let (disk, layout, g, first, tail) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let dir = v.create(name("DST"), DIRECTORY).unwrap();
    let destination = g
        .sector(v.files[v.slot(dir).unwrap()].unwrap().first)
        .unwrap();
    let source = g.sector(g.root_cluster).unwrap();
    // Allow the dirty flag in both FATs and the destination directory
    // write, then fail when deleting the old root entry.
    let disk = Overlay {
        base: v.into_device(),
        sectors: BTreeMap::new(),
        writes_left: g.copies as usize + 1,
    };
    let mut v = mount(disk, &mut storage);
    let file = lookup(&v, "NOTE.TXT");
    assert_eq!(
        v.rename_path(file, &relative(r"DST\NEW.TXT")),
        Err(Error::Device)
    );
    assert!(!v.healthy());
    assert_eq!(v.remove(file), Err(Error::Poisoned));
    let mut disk = v.into_device();
    assert_eq!(&disk.sectors[&destination][64..75], b"NEW     TXT");
    assert!(!disk.sectors.contains_key(&source));
    assert_eq!(Reader::new(&mut disk, g).entry(first), Ok(tail));
    assert_eq!(
        Reader::new(&mut disk, g).validate_header(),
        Err(Error::Corrupt)
    );
    assert!(matches!(
        FatVolume::mount(disk, layout, 68, &mut storage),
        Err((_, Error::Corrupt))
    ));
}

#[test]
fn fat32_overwrite_reuses_a_full_directory_and_releases_the_target_chain() {
    let (disk, _, g, first, tail) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let target = lookup(&v, "NOTE.TXT");
    let source = v.create(name("EMPTY.TXT"), BASIC).unwrap();
    // Fill the other 4,094 slots, leaving the two names in one sector.
    for i in 0..194 {
        v.create(name(&std::format!("{i:03}{}", "x".repeat(252))), BASIC)
            .unwrap();
    }
    v.create(name(&"y".repeat(247)), BASIC).unwrap();
    assert_eq!(v.create(name("MORE.TXT"), BASIC), Err(Error::Full));
    let before = v.count();
    v.rename_over_path(source, &relative("NOTE.TXT"), target)
        .unwrap();
    assert_eq!(v.count(), before - 1);
    assert_eq!(v.slot(target), Err(Error::Missing));
    assert_eq!(lookup(&v, "NOTE.TXT"), source);
    assert_eq!(v.load(source, &mut []), Ok(0));
    for n in [first, tail] {
        assert!(!bit(v.occupied, n));
        assert_eq!(Reader::new(&mut v.device, g).entry(n), Ok(0));
    }
    let fresh = v.create(name("EMPTY.TXT"), BASIC).unwrap();
    assert_ne!(fresh, source);
    assert_ne!(fresh, target);
    let mut v = mount(v.into_device(), &mut storage);
    assert_eq!(v.count(), before);
    assert_eq!(v.load(lookup(&v, "NOTE.TXT"), &mut []), Ok(0));
}

#[test]
fn fat32_overwrite_checks_target_identity_case_and_disjoint_chains() {
    let (disk, _, g, first, tail) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let source = lookup(&v, "NOTE.TXT");
    let dir = v.create(name("DST"), DIRECTORY).unwrap();
    let target = v
        .create_path(&relative(r"DST\old report.txt"), BASIC)
        .unwrap();
    v.replace_data(target, &[7; 700], BASIC).unwrap();
    let old = v.files[v.slot(target).unwrap()].unwrap();
    let path = relative(r"DST\OLD Report.txt");
    let before = v.device.sectors.clone();
    for wrong in [r"old report.txt", r"DST\other.txt", r"DST\OLDREP~1.TXT"] {
        assert_eq!(
            v.rename_over_path(source, &relative(wrong), target),
            Err(Error::Missing)
        );
    }
    assert_eq!(
        v.rename_over_path(source, &path, source),
        Err(Error::Unsupported)
    );
    assert_eq!(
        v.rename_over_path(dir, &path, target),
        Err(Error::Unsupported)
    );
    assert_eq!(
        v.rename_over_path(source, &relative("DST"), dir),
        Err(Error::Unsupported)
    );
    assert_eq!(v.device.sectors, before);

    // A changed FAT can leave two valid-length chains sharing a tail.
    let old_tail = Reader::new(&mut v.device, g).entry(old.first).unwrap();
    g.write_fat(&mut v.device, old.first, tail).unwrap();
    let corrupt = v.device.sectors.clone();
    assert_eq!(
        v.rename_over_path(source, &path, target),
        Err(Error::Corrupt)
    );
    assert_eq!(v.device.sectors, corrupt);
    g.write_fat(&mut v.device, old.first, old_tail).unwrap();
    v.rename_over_path(source, &path, target).unwrap();
    assert_eq!(lookup(&v, "OLD Report.txt"), source);
    assert_eq!(v.slot(target), Err(Error::Missing));
    assert_eq!(v.files[v.slot(source).unwrap()].unwrap().first, first);
    for n in [old.first, old_tail] {
        assert!(!bit(v.occupied, n));
        assert_eq!(Reader::new(&mut v.device, g).entry(n), Ok(0));
    }
    let mut v = mount(v.into_device(), &mut storage);
    let mut data = [0; 2];
    assert_eq!(
        v.read_at(lookup(&v, "OLD Report.txt"), 511, &mut data),
        Ok(2)
    );
    assert_eq!(&data, b"AB");
    assert_eq!(v.count(), 2);
}

#[test]
fn fat32_interrupted_overwrite_preserves_source_data_and_refuses_remount() {
    let (disk, layout, g, first, tail) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let dir = v.create(name("DST"), DIRECTORY).unwrap();
    let dest_sector = g
        .sector(v.files[v.slot(dir).unwrap()].unwrap().first)
        .unwrap();
    let root_sector = g.sector(g.root_cluster).unwrap();
    let path = relative(r"DST\OLD.TXT");
    let target = v.create_path(&path, BASIC).unwrap();
    v.replace_data(target, b"old", BASIC).unwrap();
    let old = v.files[v.slot(target).unwrap()].unwrap().first;
    let base = v.into_device();
    // After marking both FATs dirty, fail at destination publication,
    // source removal, or the first write releasing the old target.
    for extra in 0..=2 {
        let disk = Overlay {
            base: base.clone(),
            sectors: BTreeMap::new(),
            writes_left: g.copies as usize + extra,
        };
        let mut v = mount(disk, &mut storage);
        let source = lookup(&v, "NOTE.TXT");
        let target = lookup(&v, "OLD.TXT");
        assert_eq!(
            v.rename_over_path(source, &path, target),
            Err(Error::Device)
        );
        assert_eq!(v.remove(source), Err(Error::Poisoned));
        let mut disk = v.into_device();
        assert_eq!(disk.sectors.contains_key(&dest_sector), extra >= 1);
        assert_eq!(disk.sectors.contains_key(&root_sector), extra >= 2);
        let mut reader = Reader::new(&mut disk, g);
        assert_eq!(reader.entry(first), Ok(tail));
        assert!(g.end(reader.entry(old).unwrap()));
        assert!(matches!(
            FatVolume::mount(disk, layout, 68, &mut storage),
            Err((_, Error::Corrupt))
        ));
    }
}

#[test]
fn fat32_folder_move_checks_new_ancestry_and_preserves_descendants() {
    let (disk, _, g, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let folder = v.create(name("A"), DIRECTORY).unwrap();
    let child = v.create_path(&relative(r"A\B"), DIRECTORY).unwrap();
    let leaf = "x".repeat(255);
    let file = v
        .create_path(&relative(&std::format!(r"A\B\{leaf}")), BASIC)
        .unwrap();
    v.replace_data(file, b"nested", BASIC).unwrap();
    let cluster = |v: &FatVolume<'_, Sparse>, id| v.files[v.slot(id).unwrap()].unwrap().first;
    let first = cluster(&v, folder);
    let child_first = cluster(&v, child);
    let payload = cluster(&v, file);
    let sector = g.sector(first).unwrap();
    let child_sector = g.sector(child_first).unwrap();
    // Exactly 512 native units with A under this parent. A longer name
    // would fit the folder itself, but would strand its grandchild.
    let prefix = foreign::MOUNT_PREFIX.len() + 3;
    let parent = "y".repeat(512 - prefix - 5 - leaf.len());
    let destination = v.create(name(&parent), DIRECTORY).unwrap();
    let parent_first = cluster(&v, destination);
    let before = v.device.sectors.clone();
    for invalid in [r"a\inside", r"a\b\cycle", &std::format!(r"{parent}\AA")] {
        assert_eq!(
            v.rename_path(folder, &relative(invalid)),
            Err(Error::Unsupported)
        );
    }
    assert_eq!(v.device.sectors, before);
    v.rename_path(folder, &relative(&std::format!(r"{parent}\A")))
        .unwrap();
    let mut expected = before[&sector];
    pw(&mut expected, 32 + 20, (parent_first >> 16) as u16);
    pw(&mut expected, 32 + 26, parent_first as u16);
    assert_eq!(v.device.sectors[&sector], expected);
    assert_eq!(v.device.sectors[&child_sector], before[&child_sector]);
    assert_eq!(cluster(&v, folder), first);
    assert_eq!(cluster(&v, child), child_first);
    assert_eq!(cluster(&v, file), payload);
    let mut path = [0; 512];
    let (entry, n) = v.record(v.slot(file).unwrap(), &mut path).unwrap();
    assert_eq!((entry.id, n), (file, 512));
    assert_eq!(
        path.as_slice(),
        relative(&std::format!(
            r"\Device\BootVolume\Volumes\D\{parent}\A\B\{leaf}"
        ))
    );
    let mut v = mount(v.into_device(), &mut storage);
    let folder = lookup(&v, "A");
    v.rename(folder, name("Returned")).unwrap();
    assert_eq!(v.device.sectors[&sector], before[&sector]);
    let mut v = mount(v.into_device(), &mut storage);
    let mut out = [0; 6];
    assert_eq!(v.load(lookup(&v, &leaf), &mut out), Ok(6));
    assert_eq!(&out, b"nested");
    v.create_path(&relative(r"Returned\B\after.txt"), BASIC)
        .unwrap();
}

#[test]
fn fat32_folder_move_validates_dotdot_and_fails_closed_before_source_removal() {
    let (disk, layout, g, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let folder = v.create(name("SRC"), DIRECTORY).unwrap();
    let destination = v.create(name("DST"), DIRECTORY).unwrap();
    let moved = g
        .sector(v.files[v.slot(folder).unwrap()].unwrap().first)
        .unwrap();
    let target = g
        .sector(v.files[v.slot(destination).unwrap()].unwrap().first)
        .unwrap();
    let path = relative(r"DST\SRC");
    let good = v.device.sectors[&moved];
    pw(v.device.sectors.get_mut(&moved).unwrap(), 32 + 26, 42);
    let before = v.device.sectors.clone();
    assert_eq!(v.rename_path(folder, &path), Err(Error::Corrupt));
    assert_eq!(v.device.sectors, before);
    v.device.sectors.insert(moved, good);
    let base = v.into_device();
    // Fail writing ".." and then, in a separate run, fail erasing SRC.
    for extra in [0, 1] {
        let disk = Overlay {
            base: base.clone(),
            sectors: BTreeMap::new(),
            writes_left: g.copies as usize + 1 + extra,
        };
        let mut v = mount(disk, &mut storage);
        let folder = lookup(&v, "SRC");
        assert_eq!(v.rename_path(folder, &path), Err(Error::Device));
        assert_eq!(v.remove(folder), Err(Error::Poisoned));
        let disk = v.into_device();
        assert!(disk.sectors.contains_key(&target));
        assert_eq!(disk.sectors.contains_key(&moved), extra == 1);
        assert!(
            !disk
                .sectors
                .contains_key(&g.sector(g.root_cluster).unwrap())
        );
        assert!(matches!(
            FatVolume::mount(disk, layout, 68, &mut storage),
            Err((_, Error::Corrupt))
        ));
    }
}

#[test]
fn writable_fat32_nested_names_remount_and_release() {
    let (disk, _, _, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    let folder = v.create(name("Project Notes"), DIRECTORY).unwrap();
    let dir = v
        .create_path(&relative(r"project notes\Draft Documents"), DIRECTORY)
        .unwrap();
    let file = v
        .create_path(&relative(r"Project Notes\Draft Documents\NOTE.TXT"), BASIC)
        .unwrap();
    v.replace_data(file, b"nested", BASIC).unwrap();
    assert_eq!(
        v.create_path(&relative(r"Project Notes\Draft Documents\note.txt"), BASIC),
        Err(Error::Duplicate)
    );
    assert_eq!(v.create(name("PROJEC~1"), BASIC), Err(Error::Duplicate));
    assert_eq!(v.remove(dir), Err(Error::Unsupported));
    assert_eq!(v.replace_data(dir, b"x", BASIC), Err(Error::Unsupported));
    assert_eq!(
        v.rename_path(folder, &relative(r"project notes\Draft Documents\loop")),
        Err(Error::Unsupported)
    );
    v.rename_path(
        file,
        &relative(r"Project Notes\Draft Documents\long file name.txt"),
    )
    .unwrap();
    v.rename(folder, name("Renamed Project")).unwrap();
    let mut v = mount(v.into_device(), &mut storage);
    let mut path = [0; 512];
    let (entry, n) = v.record(3, &mut path).unwrap();
    assert_eq!(
        &path[..n],
        relative(
            r"\Device\BootVolume\Volumes\D\Renamed Project\Draft Documents\long file name.txt"
        )
    );
    let mut out = [0; 6];
    assert_eq!(v.load(entry.id, &mut out), Ok(6));
    assert_eq!(&out, b"nested");
    let root = lookup(&v, "NOTE.TXT");
    assert_eq!(v.read_at(root, 0, &mut out), Ok(6));
    assert_eq!(&out, b"AAAAAA");
    let other = v
        .create_path(&relative(r"Renamed Project\Draft Documents\new.tmp"), BASIC)
        .unwrap();
    v.replace_data(other, b"other", BASIC).unwrap();
    v.replace_path(
        other,
        entry.id,
        &relative(r"Renamed Project\Draft Documents\prior version.txt"),
    )
    .unwrap();
    let mut v = mount(v.into_device(), &mut storage);
    assert_eq!(v.load(lookup(&v, "long file name.txt"), &mut out), Ok(5));
    assert_eq!(&out[..5], b"other");
    assert_eq!(v.load(lookup(&v, "prior version.txt"), &mut out), Ok(6));
    assert_eq!(&out, b"nested");
    for name in [
        "long file name.txt",
        "prior version.txt",
        "Draft Documents",
        "Renamed Project",
    ] {
        v.remove(lookup(&v, name)).unwrap();
    }
    let v = mount(v.into_device(), &mut storage);
    assert_eq!(v.entries().count(), 1);
}

#[test]
fn writable_fat32_reserves_child_before_parent_growth_and_checks_dotdot() {
    let (disk, layout, g, _, _) = sparse_fat32(70000);
    let mut storage = FatStorage::new();
    let mut v = mount(disk, &mut storage);
    v.create(name("A"), DIRECTORY).unwrap();
    let long = "x".repeat(255);
    let id = v
        .create_path(&relative(&std::format!("A\\{long}")), DIRECTORY)
        .unwrap();
    let first = v.files[v.slot(id).unwrap()].unwrap().first;
    // 21 slots exceed one cluster. Both clusters must remain distinct
    // from the cluster reserved for the new directory's dot records.
    let mut v = mount(v.into_device(), &mut storage);
    assert_eq!(v.entries().count(), 3);
    let before = v.device.sectors.clone();
    assert_eq!(
        v.create_path(&relative(&std::format!("A\\{long}x")), BASIC),
        Err(Error::Unsupported)
    );
    assert_eq!(
        v.create_path(
            &relative(&std::format!("A\\{long}\\{}", "y".repeat(230))),
            BASIC
        ),
        Err(Error::Unsupported)
    );
    assert_eq!(before, v.device.sectors);
    let mut disk = v.into_device();
    let dir = disk.sectors.get_mut(&g.sector(first).unwrap()).unwrap();
    pw(dir, 32 + 26, 0);
    assert!(matches!(
        FatVolume::mount(disk, layout, 68, &mut storage),
        Err((_, Error::Corrupt))
    ));
}

impl<'a> Workspace<'a> for &'a mut [u8] {
    fn bitmap(&mut self, _bytes: usize) -> Result<&'a mut [u8], Error> {
        Ok(core::mem::take(self))
    }
}

#[test]
fn writable_fat32_borrows_one_map_and_releases_high_clusters() {
    let (disk, layout, g, first, tail) = large_sparse_fat32();
    let mut storage = FatStorage::new();
    let mut map = std::vec![0xa5; g.claim_bytes() + 1];
    let bytes = g.claim_bytes();
    assert!(matches!(
        FatVolume::try_mount_with_workspace(
            disk.clone(),
            layout,
            68,
            &mut storage,
            FILES,
            &mut &mut map[..bytes - 1]
        ),
        Err((_, Error::Full, _))
    ));
    let mut vol = FatVolume::try_mount_with_workspace(
        disk.clone(),
        layout,
        68,
        &mut storage,
        FILES,
        &mut &mut map[..],
    )
    .map_err(|(_, e, _)| e)
    .unwrap();
    assert_eq!(vol.device.payload_reads, 0);
    assert!(vol.device.grouped > 0);
    assert_eq!(vol.device.sectors, disk.sectors);
    let id = vol.entries().next().unwrap().id;
    let mut out = [0; 8];
    assert_eq!(vol.read_at(id, 508, &mut out), Ok(8));
    assert_eq!(&out, b"AAAABBBB");
    vol.replace_data(id, b"replaced", BASIC).unwrap();
    assert!(!bit(vol.occupied, first) && !bit(vol.occupied, tail));
    assert!(bit(vol.occupied, g.root_cluster));
    let disk = vol.into_device();
    assert_eq!(map[bytes], 0xa5);
    map.fill(0xff);
    let mut vol = FatVolume::try_mount_with_workspace(
        disk,
        layout,
        68,
        &mut storage,
        FILES,
        &mut &mut map[..],
    )
    .map_err(|(_, e, _)| e)
    .unwrap();
    let id = vol.entries().next().unwrap().id;
    assert_eq!(vol.read_at(id, 0, &mut out), Ok(8));
    assert_eq!(&out, b"replaced");
    let mut disk = vol.into_device();
    // An unreferenced allocation at the far end of either mirror must
    // prevent writable admission. Rejected mounts leave the media alone.
    g.write_fat(&mut disk, tail, g.mask()).unwrap();
    let before = disk.sectors.clone();
    let mut disk = match FatVolume::try_mount_with_workspace(
        disk,
        layout,
        68,
        &mut storage,
        FILES,
        &mut &mut map[..],
    ) {
        Err((disk, Error::Unsupported, _)) => disk,
        _ => panic!("orphan admitted"),
    };
    assert_eq!(disk.sectors, before);
    let (at, _) = g.entry_at(tail);
    let sector = g.reserved + g.fat_sectors + at / SECTOR as u64;
    disk.sectors.get_mut(&sector).unwrap()[at as usize % SECTOR] ^= 1;
    assert!(matches!(
        FatVolume::try_mount_with_workspace(
            disk,
            layout,
            68,
            &mut storage,
            FILES,
            &mut &mut map[..]
        ),
        Err((_, Error::Corrupt, _))
    ));
}

#[test]
fn large_readonly_geometry_reconciles_mirrors_without_retaining_bitmap_or_reading_payload() {
    let (disk, layout, g, first, tail) = large_sparse_fat32();
    let mut storage = FatStorage::new();
    let mut claims = std::vec![0xa5; g.claim_bytes()];
    // Insufficient scratch fails without publishing a mount.
    let short = claims.len() - 1;
    assert!(matches!(
        ReadOnlyFat::mount(disk.clone(), layout, 68, &mut storage, &mut claims[..short]),
        Err((_, Error::Full))
    ));
    let mut volume = ReadOnlyFat::mount(disk.clone(), layout, 68, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    // The temporary claim buffer has no outstanding borrow after mount.
    claims.fill(0);
    assert_eq!(volume.space(), (g.count, g.count - 3, g.spc as u32));
    assert_eq!(volume.count(), 1);
    let (entry, _) = volume
        .lookup(
            &"note.txt".encode_utf16().collect::<Vec<_>>(),
            true,
            &mut [0; 512],
        )
        .unwrap();
    assert_eq!(entry.length, 700);
    assert_eq!(volume.allocation(entry), 1024);
    assert_eq!((entry.id >> 16) as u32, g.root_cluster);
    let (same, _, _) = volume.directory_next(None, 0).unwrap().unwrap();
    assert_eq!(same.id, entry.id);
    // No data sector of the high fragmented stream was read at mount or lookup.
    let mounted_disk = volume.into_device();
    assert_eq!(mounted_disk.payload_reads, 0);
    assert!(mounted_disk.grouped > 0);
    let mut volume = ReadOnlyFat::mount(mounted_disk, layout, 68, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    claims.fill(0);
    let mut out = [0; 220];
    assert_eq!(volume.read_at(entry.id, 500, &mut out), Ok(200));
    assert_eq!(&out[..12], &[b'A'; 12]);
    assert_eq!(&out[12..200], &[b'B'; 188]);
    assert_eq!(volume.into_device().sectors, disk.sectors);

    for case in 0..3 {
        let mut bad = disk.clone();
        match case {
            0 => {
                // Fault in a late unused mirrored FAT sector, not in
                // any traversed directory or file chain.
                let at = g.reserved + 2 * g.fat_sectors - 3;
                let mut b = [0; SECTOR];
                bad.read(at, &mut b).unwrap();
                b[0] ^= 1;
                bad.write(at, &b).unwrap();
            }
            1 => g.write_fat(&mut bad, g.count - 20, g.mask()).unwrap(),
            _ => g.write_fat(&mut bad, tail, first).unwrap(),
        }
        let before = bad.sectors.clone();
        let (bad, error) = match ReadOnlyFat::mount(bad, layout, 68, &mut storage, &mut claims) {
            Ok(_) => panic!("invalid high-cluster geometry admitted"),
            Err(pair) => pair,
        };
        assert_eq!(
            error,
            if case == 1 {
                Error::Unsupported
            } else {
                Error::Corrupt
            }
        );
        assert_eq!(bad.sectors, before);
    }
}

#[test]
fn readonly_fat32_reads_fragmented_file_beyond_the_writable_limit() {
    use crate::io::foreign::MAX_FILE_BYTES;
    let (mut disk, layout, g, first, tail) = sparse_fat32(90_000);
    g.write_fat(&mut disk, first, 0).unwrap();
    g.write_fat(&mut disk, tail, 0).unwrap();
    // Three runs: two long ones and a single cluster below them.
    let length = MAX_FILE_BYTES + 1000;
    let chain: Vec<u32> = (10..30_010).chain(50_000..85_537).chain([5]).collect();
    assert_eq!(chain.len(), length.div_ceil(SECTOR));
    for pair in chain.windows(2) {
        g.write_fat(&mut disk, pair[0], pair[1]).unwrap();
    }
    g.write_fat(&mut disk, 5, g.mask()).unwrap();
    for (logical, fill) in [(29_999, 1), (30_000, 2), (65_536, 3), (65_537, 4)] {
        let at = g.sector(chain[logical]).unwrap();
        disk.write(at, &[fill; SECTOR]).unwrap();
    }
    let mut dir = [0; SECTOR];
    disk.read(g.sector(g.root_cluster).unwrap(), &mut dir)
        .unwrap();
    pw(&mut dir, 20, 0);
    pw(&mut dir, 26, 10);
    pd(&mut dir, 28, length as u32);
    disk.write(g.sector(g.root_cluster).unwrap(), &dir).unwrap();

    let mut storage = FatStorage::new();
    let mut claims = std::vec![0; g.claim_bytes()];
    let mut volume = ReadOnlyFat::mount(disk, layout, 68, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    let (entry, _) = volume
        .lookup(
            &"note.txt".encode_utf16().collect::<Vec<_>>(),
            true,
            &mut [0; 512],
        )
        .unwrap();
    assert_eq!(entry.length, length);
    let mut out = std::vec![0; 1000];
    assert_eq!(
        volume.read_at(entry.id, 29_999 * SECTOR + 500, &mut out),
        Ok(1000)
    );
    assert_eq!(&out[..12], &[1; 12]);
    assert_eq!(&out[12..524], &[2; 512]);
    assert_eq!(&out[524..], &[0; 476]);
    let end = 65_536 * SECTOR + 10;
    assert_eq!(volume.read_at(entry.id, end, &mut out), Ok(length - end));
    assert_eq!(&out[..502], &[3; 502]);
    assert_eq!(&out[502..990], &[4; 488]);
    assert_eq!(volume.read_at(entry.id, length, &mut out), Ok(0));
}

#[test]
fn readonly_tree_reads_fragmented_nested_file_and_preserves_attributes() {
    let (disk, layout, _) = tree_fixture();
    let before = disk.0.clone();
    let mut storage = FatStorage::new();
    // The original writable admission still refuses this hierarchy.
    let (disk, err) = match FatVolume::mount(disk, layout, b'D' as u16, &mut storage) {
        Ok(_) => panic!("writable hierarchy"),
        Err(pair) => pair,
    };
    assert_eq!(err, Error::Unsupported);
    let mut volume = ReadOnlyFat::mount(
        disk,
        layout,
        b'D' as u16,
        &mut storage,
        &mut [0; BITMAP_BYTES],
    )
    .map_err(|(_, error)| error)
    .unwrap();
    assert_eq!(volume.count(), 5);
    let mut output = [0; 512];
    let lookup = |vol: &mut ReadOnlyFat<'_, Memory>, path: &str, out: &mut [u16; 512]| {
        vol.lookup(&path.encode_utf16().collect::<Vec<_>>(), true, out)
            .unwrap()
    };
    let (entry, len) = lookup(&mut volume, "docs\\inner\\note.txt", &mut output);
    assert_eq!(
        std::string::String::from_utf16(&output[..len]).unwrap(),
        "\\Device\\BootVolume\\Volumes\\D\\DOCS\\INNER\\NOTE.TXT"
    );
    assert_eq!(entry.basic.attributes, 0x27);
    assert_eq!(entry.length, 700);
    let (directory, _) = lookup(&mut volume, "DOCS", &mut output);
    assert_eq!(directory.basic.attributes, 16);
    assert_eq!(
        volume.read_at(directory.id, 0, &mut [0; 1]),
        Err(Error::Unsupported)
    );
    let (empty, _) = lookup(&mut volume, "DOCS\\NOTE.TXT", &mut output);
    assert_eq!(empty.basic.attributes, 0x80);
    assert_ne!(empty.id, entry.id);
    let mut data = [0; 220];
    assert_eq!(volume.read_at(entry.id, 500, &mut data), Ok(200));
    assert_eq!(&data[..12], &[0x41; 12]);
    assert_eq!(&data[12..200], &[0x42; 188]);
    assert_eq!(&data[200..], &[0; 20]);
    assert_eq!(volume.read_at(empty.id, 0, &mut data), Ok(0));
    volume.flush().unwrap();
    assert_eq!(volume.into_device().0, before);
}

#[test]
fn readonly_fat_large_directory_cursors_and_stable_ids() {
    let (mut disk, layout, g) = tree_fixture();
    for n in 0..120 {
        let slot = n + 2;
        let r =
            &mut disk.0[g.root_start as usize + slot / 16][(slot % 16) * 32..(slot % 16 + 1) * 32];
        let name = std::format!("F{n:07}TXT");
        r[..11].copy_from_slice(name.as_bytes());
        r[11] = 0x20;
    }
    let mut storage = FatStorage::new();
    let mut volume = ReadOnlyFat::mount(
        disk,
        layout,
        b'D' as u16,
        &mut storage,
        &mut [0; BITMAP_BYTES],
    )
    .map_err(|(_, e)| e)
    .unwrap();
    assert_eq!(volume.count(), 125);
    let mut path = [0; 512];
    let docs = volume
        .lookup(&[68, 79, 67, 83], false, &mut path)
        .unwrap()
        .0;
    let mut cursor = 0;
    let mut count = 0;
    while let Some((entry, next, allocation)) = volume.directory_next(None, cursor).unwrap() {
        assert!(next > cursor);
        if count >= 2 {
            let name = std::format!("F{:07}.TXT", count - 2);
            assert_eq!(entry.name.as_str(), name);
            let (found, _) = volume
                .lookup(&name.encode_utf16().collect::<Vec<_>>(), true, &mut path)
                .unwrap();
            assert_eq!(found.id, entry.id);
            assert_eq!(allocation, 0);
        }
        assert_eq!(
            volume
                .directory_next(Some(docs.id), 0)
                .unwrap()
                .unwrap()
                .0
                .name
                .as_str(),
            "INNER"
        );
        cursor = next;
        count += 1;
    }
    assert_eq!(count, 122);
    assert!(matches!(
        volume.lookup(&"docs".encode_utf16().collect::<Vec<_>>(), false, &mut path),
        Err(super::super::foreign::LookupError::MissingName)
    ));
    assert!(matches!(
        volume.lookup(
            &"NOPE\\file".encode_utf16().collect::<Vec<_>>(),
            true,
            &mut path
        ),
        Err(super::super::foreign::LookupError::MissingPath)
    ));
}
#[test]
fn readonly_tree_rejects_wrong_parent_crosslinks_cycles_and_orphans() {
    let mut storage = FatStorage::new();
    for case in 0..4 {
        let (mut disk, layout, g) = tree_fixture();
        let dir = g.sector(3).unwrap() as usize;
        match case {
            0 => pw(&mut disk.0[dir], 32 + 26, 5), // wrong dotdot target
            1 => pw(&mut disk.0[dir], 64 + 26, 5), // directory used as file
            2 => g.write_fat(&mut disk, 7, 4).unwrap(), // file chain loops
            _ => g.write_fat(&mut disk, 9, 0xfff).unwrap(), // orphan cluster
        }
        let before = disk.0.clone();
        let (disk, error) = match ReadOnlyFat::mount(
            disk,
            layout,
            b'D' as u16,
            &mut storage,
            &mut [0; BITMAP_BYTES],
        ) {
            Ok(_) => panic!("malformed tree admitted: {case}"),
            Err(pair) => pair,
        };
        assert_eq!(
            error,
            if case == 3 {
                Error::Unsupported
            } else {
                Error::Corrupt
            }
        );
        assert_eq!(disk.0, before);
    }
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
    assert_eq!(vol.file_chain(file).unwrap(), 4);
    let chain = &vol.storage.read_chain;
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
        Counted {
            inner: floppy(),
            reads: Vec::new(),
            fail: None,
        },
        &mut storage,
    );
    let a = vol.create(name("a.bin"), BASIC).unwrap();
    let b = vol.create(name("b.bin"), BASIC).unwrap();
    vol.replace_data(a, &[0x61; 1537], BASIC).unwrap();
    vol.replace_data(b, &[0x62; 1537], BASIC).unwrap();
    let g = vol.geometry;
    let sector_a = g
        .sector(vol.files[vol.slot(a).unwrap()].unwrap().first)
        .unwrap();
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
