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
