extern crate std;
use super::*;
use std::{
    collections::BTreeMap,
    fs::{File as HostFile, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
};

// Test a failed write without modifying the independently verified image.
struct FaultImage {
    base: Image,
    sectors: BTreeMap<u64, [u8; SECTOR]>,
    writes_left: usize,
}
impl Block for FaultImage {
    fn sectors(&self) -> u64 {
        self.base.sectors()
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        if let Some(data) = self.sectors.get(&sector) {
            *output = *data;
            Ok(())
        } else {
            self.base.read(sector, output)
        }
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        if self.writes_left == 0 {
            return Err(Error::Device);
        }
        self.writes_left -= 1;
        self.sectors.insert(sector, *input);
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
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.0
            .seek(SeekFrom::Start(sector * SECTOR as u64))
            .map_err(|_| Error::Device)?;
        self.0.read_exact(output).map_err(|_| Error::Device)
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.0
            .seek(SeekFrom::Start(sector * SECTOR as u64))
            .map_err(|_| Error::Device)?;
        self.0.write_all(input).map_err(|_| Error::Device)
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.0.sync_all().map_err(|_| Error::Device)
    }
}
fn name(s: &str) -> Name {
    Name::new(&s.encode_utf16().collect::<std::vec::Vec<_>>()).unwrap()
}
const BASIC: Basic = Basic {
    times: [134363232000000000; 4],
    attributes: 32,
};

#[test]
fn record_fixups_and_stream_sizes() {
    let mut record = file_record(
        0x100000000001b,
        0,
        256,
        0x5000000000005,
        name("note.txt"),
        BASIC,
        DataValue::Resident(b"hello\r\n"),
    )
    .unwrap();
    let disk = protect(&mut record).unwrap();
    let mut restored = disk;
    decode(&mut restored, b"FILE").unwrap();
    assert_eq!(restored, record);
    assert_eq!(
        find(&restored, DATA, "").unwrap().resident().unwrap(),
        b"hello\r\n"
    );
    restored = disk;
    restored[1022] ^= 1;
    assert_eq!(decode(&mut restored, b"FILE"), Err(Error::Corrupt));
    let extent = Extent {
        lcn: 2048,
        clusters: 257,
    };
    let record = file_record(
        0x100000000001b,
        0,
        256,
        0x5000000000005,
        name("note.txt"),
        BASIC,
        DataValue::Nonresident(extent, 1048576),
    )
    .unwrap();
    let stream = find(&record, DATA, "").unwrap();
    assert_eq!(stream.extent(16383).unwrap(), extent);
    assert_eq!(stream.size(), 1048576);
    assert!(stream.extent(2048).is_err());
}

#[test]
#[ignore = "requires a disposable independently formatted NTFS image (DEADOS_NTFS_TEST_IMAGE)"]
fn formatted_image_roundtrip() {
    let path = std::env::var_os("DEADOS_NTFS_TEST_IMAGE").expect("explicit disposable image path");
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    let sectors = f.metadata().unwrap().len() / SECTOR as u64;
    let mut device = Image(f, sectors);
    let layout = super::super::foreign::probe(&mut device).unwrap();
    let mut volume = NtfsVolume::mount(device, layout, b'F' as u16)
        .map_err(|(_, e)| e)
        .expect("mount independently formatted image");
    if let Ok(label) = std::env::var("DEADOS_NTFS_EXPECT_LABEL") {
        let actual = volume.layout.label;
        let end = actual
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(actual.len());
        assert_eq!(
            &actual[..end],
            label.encode_utf16().collect::<std::vec::Vec<_>>()
        );
    }
    for entry in volume.entries() {
        std::println!("existing: {} ({} bytes)", entry.name.as_str(), entry.length);
    }
    let before = volume.entries().count();
    let dest = volume.create(name("rust-note.txt"), BASIC).unwrap();
    assert_eq!(
        volume.create(name("RUST-NOTE.TXT"), BASIC),
        Err(Error::Duplicate)
    );
    volume.replace_data(dest, b"old\r\n", BASIC).unwrap();
    let mut partial = [0xa5; 4096];
    assert_eq!(volume.read_at(dest, 2, &mut partial), Ok(3));
    assert_eq!(&partial[..3], b"d\r\n");
    assert!(partial[3..].iter().all(|&b| b == 0xa5));
    let src = volume.create(name("new-note.tmp"), BASIC).unwrap();
    let mut data: std::vec::Vec<u8> = (0..7000).map(|i| (i % 251) as u8).collect();
    volume.replace_data(src, &data, BASIC).unwrap();
    assert_eq!(volume.read_at(src, 4093, &mut partial), Ok(2907));
    assert_eq!(&partial[..2907], &data[4093..]);
    assert_eq!(volume.read_at(src, 7000, &mut partial), Ok(0));
    use crate::io::storage::test_source::Patch;
    let mut aborted = Patch::new(data.len(), data.len(), 4093, b"range");
    aborted.fail_at = Some(4096);
    assert_eq!(
        volume.replace_from(src, data.len(), BASIC, &mut aborted),
        Err(Error::Device)
    );
    assert!(volume.healthy());
    let mut before_patch = std::vec![0;data.len()];
    assert_eq!(volume.load(src, &mut before_patch), Ok(data.len()));
    assert_eq!(before_patch, data);
    let mut streamed = Patch::new(data.len(), data.len(), 4093, b"range");
    volume
        .replace_from(src, data.len(), BASIC, &mut streamed)
        .unwrap();
    data[4093..4098].copy_from_slice(b"range");
    volume
        .replace_file(src, dest, name("rust-backup.tmp"))
        .unwrap();
    let mut output = std::vec![0; 7000];
    assert_eq!(volume.load(dest, &mut output).unwrap(), 5);
    assert_eq!(&output[..5], b"old\r\n");
    volume.remove(dest).unwrap();
    volume.flush().unwrap();
    let mut volume = NtfsVolume::mount(volume.into_device(), layout, b'F' as u16)
        .map_err(|(_, e)| e)
        .expect("remount after nonresident replacement");
    assert_eq!(volume.entries().count(), before + 1);
    let id = volume
        .entries()
        .find(|e| e.name.as_str() == "rust-note.txt")
        .unwrap()
        .id;
    assert_eq!(volume.load(id, &mut output).unwrap(), data.len());
    assert_eq!(output, data);
    assert_eq!(volume.read_at(id, 511, &mut partial), Ok(4096));
    assert_eq!(&partial, &data[511..4607]);
    let mut truncate = Patch::new(data.len(), 17, 0, &[]);
    volume.replace_from(id, 17, BASIC, &mut truncate).unwrap();
    assert_eq!(volume.load(id, &mut output), Ok(17));
    assert_eq!(&output[..17], &data[..17]);
    let mut grow = Patch::new(17, 4099, 4096, b"end");
    volume.replace_from(id, 4099, BASIC, &mut grow).unwrap();
    assert_eq!(volume.load(id, &mut output), Ok(4099));
    assert_eq!(&output[..17], &data[..17]);
    assert!(output[17..4096].iter().all(|&b| b == 0));
    assert_eq!(&output[4096..4099], b"end");
    volume.replace_data(id, b"Rust NTFS\r\n", BASIC).unwrap();
    volume.rename(id, name("rust storage note.txt")).unwrap();
    volume.flush().unwrap();
    let mut volume = NtfsVolume::mount(volume.into_device(), layout, b'F' as u16)
        .map_err(|(_, e)| e)
        .expect("remount after resident rewrite");
    let entry = volume
        .entries()
        .find(|e| e.name.as_str() == "rust storage note.txt")
        .unwrap();
    let size = volume.load(entry.id, &mut output).unwrap();
    assert_eq!(&output[..size], b"Rust NTFS\r\n");
    std::println!("native NTFS roundtrip passed: {} bytes", size);

    let mut fault = NtfsVolume::mount(
        FaultImage {
            base: volume.into_device(),
            sectors: BTreeMap::new(),
            // Permit the dirty flag in both $MFT and $MFTMirr, then fail.
            writes_left: 4,
        },
        layout,
        b'F' as u16,
    )
    .map_err(|(_, e)| e)
    .unwrap();
    let id = fault
        .entries()
        .find(|e| e.name.as_str() == "rust storage note.txt")
        .unwrap()
        .id;
    assert_eq!(
        fault.replace_data(id, b"interrupted write", BASIC),
        Err(Error::Device)
    );
    assert!(!fault.healthy());
    assert_eq!(fault.load(id, &mut output), Err(Error::Poisoned));
    assert_eq!(fault.read_at(id, 0, &mut partial), Err(Error::Poisoned));
    assert_eq!(fault.flush(), Err(Error::Poisoned));
    assert!(matches!(
        NtfsVolume::mount(fault.into_device(), layout, b'F' as u16),
        Err((_, Error::Unsupported))
    ));
    std::println!("interrupted mutation poisons the mount and leaves the volume dirty");
}

#[test]
#[ignore = "requires a disposable NTFS image from formatted_image_roundtrip updated with ntfscp"]
fn externally_rewritten_image() {
    let path = std::env::var_os("DEADOS_NTFS_TEST_IMAGE").expect("explicit disposable image path");
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    let sectors = f.metadata().unwrap().len() / SECTOR as u64;
    let mut device = Image(f, sectors);
    let layout = super::super::foreign::probe(&mut device).unwrap();
    let mut volume = NtfsVolume::mount(device, layout, b'F' as u16)
        .map_err(|(_, e)| e)
        .expect("mount after independent Linux file update");
    let entry = volume
        .entries()
        .find(|e| e.name.as_str() == "rust storage note.txt")
        .unwrap();
    let expected = b"Linux updated the existing normal file.\r\n";
    assert_eq!(entry.length, expected.len());
    let mut output = [0; 128];
    let size = volume.load(entry.id, &mut output).unwrap();
    assert_eq!(&output[..size], expected);
    volume
        .rename(entry.id, name("linux updated note.txt"))
        .unwrap();
    volume.flush().unwrap();
    let mut volume = NtfsVolume::mount(volume.into_device(), layout, b'F' as u16)
        .map_err(|(_, e)| e)
        .expect("remount after rename");
    let entry = volume
        .entries()
        .find(|e| e.name.as_str() == "linux updated note.txt")
        .unwrap();
    let size = volume.load(entry.id, &mut output).unwrap();
    assert_eq!(&output[..size], expected);
}
