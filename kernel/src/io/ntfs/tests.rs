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
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        self.base.read_sectors(sector, output)?;
        for (i, chunk) in output.chunks_exact_mut(SECTOR).enumerate() {
            if let Some(data) = self.sectors.get(&(sector + i as u64)) {
                chunk.copy_from_slice(data);
            }
        }
        Ok(())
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
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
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
fn empty_nonresident_mapping() {
    let mut bytes = [0; 72];
    pq(&mut bytes, 24, u64::MAX);
    pw(&mut bytes, 32, 64);
    fn check(bytes: &[u8]) -> Attr<'_> {
        Attr {
            at: 0,
            bytes,
            kind: DATA,
            nonresident: true,
        }
    }
    assert_eq!(check(&bytes).runs(100).unwrap().count(), 0);
    assert!(check(&bytes).extent(100).is_err());
    pq(&mut bytes, 40, CLUSTER as u64);
    assert!(matches!(check(&bytes).runs(100), Err(Error::Corrupt)));
    pq(&mut bytes, 40, 0);
    bytes[64] = 0x11;
    assert!(matches!(check(&bytes).runs(100), Err(Error::Corrupt)));
}

#[test]
fn unknown_volume_flag_requires_exact_readonly_clean_profile() {
    use journal::JournalState::{Clean, Erased};
    assert_eq!(admit_volume_flags(0, true, Erased), Ok(()));
    assert_eq!(admit_volume_flags(0x80, true, Clean), Ok(()));
    for (flags, readonly, state) in [
        (0x80, true, Erased),
        (0x80, false, Clean),
        (0x81, true, Clean),
        (0x100, true, Clean),
        (1, true, Clean),
    ] {
        assert_eq!(
            admit_volume_flags(flags, readonly, state),
            Err(Error::Unsupported)
        );
    }
}

#[test]
fn allocation_extent_claims_cross_byte_and_old_geometry_boundaries() {
    let mut claims = [0; 8192];
    let range = Extent {
        lcn: 32765,
        clusters: 14,
    };
    claim_extent(&mut claims, range).unwrap();
    assert_eq!(claims[4095..4098], [0xe0, 0xff, 0x07]);
    // The last physical bitmap byte can mark tail padding as allocated.
    let mut padded = claims;
    padded[4097..].fill(0xff);
    assert_eq!(crate::io::foreign::used_clusters(&padded, 32779), 14);
    assert_eq!(crate::io::foreign::used_clusters(&padded, 32776), 11);
    assert_eq!(
        claim_extent(
            &mut claims,
            Extent {
                lcn: 32778,
                clusters: 1
            }
        ),
        Err(Error::Corrupt)
    );
    assert!(
        claim_extent(
            &mut claims,
            Extent {
                lcn: 65536,
                clusters: 1
            }
        )
        .is_err()
    );
    claim_extent(
        &mut claims,
        Extent {
            lcn: 32779,
            clusters: 1,
        },
    )
    .unwrap();
    assert_eq!(claims[4097], 0x0f);
}

#[test]
#[ignore = "requires an independently authored NTFS hard link image (DEADOS_NTFS_LINKS_IMAGE)"]
fn readonly_hardlink_image() {
    let file = HostFile::open(std::env::var_os("DEADOS_NTFS_LINKS_IMAGE").unwrap()).unwrap();
    let sectors = file.metadata().unwrap().len() / SECTOR as u64;
    let mut device = Image(file, sectors);
    let layout = super::super::foreign::probe(&mut device).unwrap();
    let mut claims = std::vec![0; ReadOnlyNtfs::claim_bytes(&mut device, layout).unwrap()];
    let mut storage = NtfsReadStorage::new();
    let mut volume = ReadOnlyNtfs::mount(device, layout, 70, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    assert_eq!(volume.count(), 30);
    let wide = |s: &str| s.encode_utf16().collect::<std::vec::Vec<_>>();
    let mut path = [0; 512];
    let (directory, _, _) = volume.lookup(&wide("Components"), true, &mut path).unwrap();
    let (a, _, _) = volume
        .lookup(&wide(r"Components\Shared.bin"), false, &mut path)
        .unwrap();
    assert_eq!(a.links, 3);
    for (query, actual) in [
        (r"components\second.BIN", r"Components\Second.bin"),
        (r"system\shared.BIN", r"System\Shared.bin"),
    ] {
        let (entry, len, _) = volume.lookup(&wide(query), true, &mut path).unwrap();
        assert_eq!(a.id, entry.id);
        assert_eq!(entry.links, 3);
        assert!(path[..len].ends_with(&wide(actual)));
        let mut data = [0; 8193];
        assert_eq!(volume.read_at(entry.id, 0, &mut data), Ok(data.len()));
        assert!(
            data.iter()
                .enumerate()
                .all(|(i, &b)| b == (i * 17 + 3) as u8)
        );
    }
    let (other, _, _) = volume
        .lookup(&wide(r"System\Other.bin"), true, &mut path)
        .unwrap();
    assert_ne!(other.id, a.id);
    assert_eq!(other.links, 1);
    let (second, cursor, _) = volume
        .directory_next(Some(directory.id), 0)
        .unwrap()
        .unwrap();
    assert_eq!(second.name.as_str(), "Second.bin");
    let (shared, cursor, _) = volume
        .directory_next(Some(directory.id), cursor)
        .unwrap()
        .unwrap();
    assert_eq!(shared.name.as_str(), "Shared.bin");
    assert_eq!(second.id, shared.id);
    assert!(
        volume
            .directory_next(Some(directory.id), cursor)
            .unwrap()
            .is_none()
    );
    // Remove a valid resident index entry while leaving its FILE_NAME
    // attribute and link count intact, in a read-only overlay. The
    // mount must not silently publish a file with one missing link.
    let mut device = volume.into_device();
    let (clusters, lcn, _) = geometry(&mut device, layout, true).unwrap();
    let first = read_record(&mut device, Extent { lcn, clusters: 1 }, 0).unwrap();
    let mft = RunMap::admit(find(&first, DATA, "").unwrap(), clusters).unwrap();
    let number = directory.id as u32;
    let mut record = read_record(&mut device, &mft, number).unwrap();
    let root = find(&record, INDEX_ROOT, "$I30").unwrap();
    let value = root.resident().unwrap();
    assert_eq!(value[28], 0);
    let at = root.value_at().unwrap();
    let start = 16 + d(value, 16) as usize;
    let end = 16 + d(value, 20) as usize;
    let removed = w(value, start + 8) as usize;
    let used = d(value, 20);
    record.copy_within(at + start + removed..at + end, at + start);
    record[at + end - removed..at + end].fill(0);
    pd(&mut record, at + 20, used - removed as u32);
    let changed = protect(&mut record).unwrap();
    let offset = mft
        .physical_offset(u64::from(number) * RECORD as u64, RECORD)
        .unwrap();
    let mut overlay = FaultImage {
        base: device,
        sectors: BTreeMap::new(),
        writes_left: 0,
    };
    for (i, sector) in changed.chunks_exact(SECTOR).enumerate() {
        overlay.sectors.insert(
            offset / SECTOR as u64 + i as u64,
            sector.try_into().unwrap(),
        );
    }
    assert!(matches!(
        ReadOnlyNtfs::mount(overlay, layout, 70, &mut storage, &mut claims),
        Err((_, Error::Corrupt))
    ));
}

#[test]
#[ignore = "requires an independently authored NTFS DOS alias image (DEADOS_NTFS_ALIAS_IMAGE)"]
fn readonly_dos_alias_image() {
    let file = HostFile::open(std::env::var_os("DEADOS_NTFS_ALIAS_IMAGE").unwrap()).unwrap();
    let sectors = file.metadata().unwrap().len() / SECTOR as u64;
    let mut device = Image(file, sectors);
    let layout = super::super::foreign::probe(&mut device).unwrap();
    let mut claims = std::vec![0; ReadOnlyNtfs::claim_bytes(&mut device, layout).unwrap()];
    let mut storage = NtfsReadStorage::new();
    let mut volume = ReadOnlyNtfs::mount(device, layout, 70, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    assert_eq!(volume.count(), 28);
    let wide = |s: &str| s.encode_utf16().collect::<std::vec::Vec<_>>();
    let mut path = [0; 512];
    let (folder, _, _) = volume.lookup(&wide("projec~1"), true, &mut path).unwrap();
    assert_eq!(folder.name.as_str(), "Project Documents");
    assert_eq!(
        folder.id,
        volume
            .lookup(&wide("Project Documents"), false, &mut path)
            .unwrap()
            .0
            .id
    );
    let (file, len, _) = volume
        .lookup(&wide(r"projec~1\quarte~1.txt"), true, &mut path)
        .unwrap();
    assert!(path[..len].ends_with(&wide(r"Project Documents\Quarterly report.txt")));
    let (long, _, _) = volume
        .lookup(
            &wide(r"Project Documents\Quarterly report.txt"),
            false,
            &mut path,
        )
        .unwrap();
    assert_eq!(file.id, long.id);
    let mut data = [0; 64];
    let expected = b"Native NTFS DOS alias contents\r\n";
    assert_eq!(volume.read_at(file.id, 0, &mut data), Ok(expected.len()));
    assert_eq!(&data[..expected.len()], expected);
    assert!(matches!(
        volume.lookup(&wide(r"PROJEC~1\quarte~1.txt"), false, &mut path),
        Err(super::super::foreign::LookupError::MissingName)
    ));
    let mut cursor = 0;
    let mut names = std::vec::Vec::new();
    while let Some((entry, next, _, short)) = volume
        .directory_next_with_short(Some(folder.id), cursor)
        .unwrap()
    {
        let expected = match entry.name.as_str() {
            "Quarterly report.txt" => "QUARTE~1.TXT",
            "Different report.txt" => "DIFFER~1.TXT",
            _ => "",
        };
        assert!(
            short
                .iter()
                .copied()
                .take_while(|&u| u != 0)
                .eq(expected.encode_utf16())
        );
        assert!(next > cursor);
        assert!(!entry.name.as_str().contains('~'));
        names.push(std::string::String::from(entry.name.as_str()));
        cursor = next;
    }
    assert_eq!(names.len(), 27);
    assert!(names.iter().any(|s| s == "Quarterly report.txt"));
    assert!(names.iter().any(|s| s == "Different report.txt"));
    // Preserve the source image: break the FILE_NAME/index pairing only in
    // an in-memory overlay, with valid multisector fixups.
    let mut device = volume.into_device();
    let (clusters, lcn, _) = geometry(&mut device, layout, true).unwrap();
    let first = read_record(&mut device, Extent { lcn, clusters: 1 }, 0).unwrap();
    let mft = RunMap::admit(find(&first, DATA, "").unwrap(), clusters).unwrap();
    let number = file.id as u32;
    let record = read_record(&mut device, &mft, number).unwrap();
    let alias = attributes(&record)
        .unwrap()
        .map(Result::unwrap)
        .find(|a| a.kind == FILE_NAME && a.resident().unwrap()[65] == 2)
        .unwrap();
    let at = alias.value_at().unwrap() + 66;
    let mut changed = record;
    // Modify one code unit without changing length or DOS grammar.
    pw(&mut changed, at, u16::from(b'R'));
    let changed = protect(&mut changed).unwrap();
    let offset = mft
        .physical_offset(u64::from(number) * RECORD as u64, RECORD)
        .unwrap();
    let mut overlay = FaultImage {
        base: device,
        sectors: BTreeMap::new(),
        writes_left: 0,
    };
    for (i, sector) in changed.chunks_exact(SECTOR).enumerate() {
        overlay.sectors.insert(
            offset / SECTOR as u64 + i as u64,
            sector.try_into().unwrap(),
        );
    }
    assert!(matches!(
        ReadOnlyNtfs::mount(overlay, layout, 70, &mut storage, &mut claims),
        Err((_, Error::Corrupt))
    ));
}

#[test]
#[ignore = "requires an independently authored NTFS Unicode image (DEADOS_NTFS_UNICODE_IMAGE)"]
fn readonly_unicode_image() {
    let file = HostFile::open(std::env::var_os("DEADOS_NTFS_UNICODE_IMAGE").unwrap()).unwrap();
    let sectors = file.metadata().unwrap().len() / SECTOR as u64;
    let mut device = Image(file, sectors);
    let layout = super::super::foreign::probe(&mut device).unwrap();
    let mut claims = std::vec![0; ReadOnlyNtfs::claim_bytes(&mut device, layout).unwrap()];
    let mut storage = NtfsReadStorage::new();
    let mut volume = ReadOnlyNtfs::mount(device, layout, 70, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    assert_eq!(volume.count(), 33);
    let wide = |s: &str| s.encode_utf16().collect::<std::vec::Vec<_>>();
    let mut path = [0; 512];
    let (folder, _, _) = volume.lookup(&wide("CAF\u{c9}"), true, &mut path).unwrap();
    let mut dir = std::vec::Vec::new();
    let mut cursor = 0;
    while let Some((entry, next, _)) = volume.directory_next(Some(folder.id), cursor).unwrap() {
        assert!(next > cursor);
        dir.push((std::string::String::from(entry.name.as_str()), entry.id));
        cursor = next;
    }
    assert_eq!(dir.len(), 31);
    for (query, actual, expected) in [
        (
            "\u{e5}NGSTR\u{d6}M.TXT",
            "\u{c5}ngstr\u{f6}m.txt",
            "Nordic names\r\n",
        ),
        ("\u{3c9}MEGA.TXT", "\u{3a9}mega.txt", "Greek names\r\n"),
        (
            "\u{43f}\u{420}\u{418}\u{412}\u{415}\u{422}.TXT",
            "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}.txt",
            "Cyrillic names\r\n",
        ),
        (
            "\u{6587}\u{4ef6}.txt",
            "\u{6587}\u{4ef6}.txt",
            "CJK names\r\n",
        ),
        (
            "SMILE\u{1f642}.TXT",
            "Smile\u{1f642}.txt",
            "Supplementary names\r\n",
        ),
        ("E\u{301}.TXT", "e\u{301}.txt", "Decomposed\r\n"),
        ("\u{c9}.TXT", "\u{e9}.txt", "Composed\r\n"),
    ] {
        let (file, len, _) = volume
            .lookup(&wide(&std::format!("CAF\u{c9}\\{query}")), true, &mut path)
            .unwrap();
        assert_eq!(file.name.as_str(), actual);
        assert!(path[..len].ends_with(&wide(&std::format!("Caf\u{e9}\\{actual}"))));
        assert!(
            dir.iter()
                .any(|(name, id)| name == actual && *id == file.id)
        );
        let mut data = [0; 64];
        assert_eq!(volume.read_at(file.id, 0, &mut data), Ok(expected.len()));
        assert_eq!(&data[..expected.len()], expected.as_bytes());
        let exact = volume
            .lookup(
                &wide(&std::format!("Caf\u{e9}\\{actual}")),
                false,
                &mut path,
            )
            .unwrap()
            .0;
        assert_eq!(file.id, exact.id);
    }
    assert!(matches!(
        volume.lookup(&wide("Caf\u{e9}\\\u{e5}NGSTR\u{d6}M.TXT"), false, &mut path),
        Err(super::super::foreign::LookupError::MissingName)
    ));
    let long = std::format!("{}.txt", "\u{754c}".repeat(70));
    let (entry, _, _) = volume.lookup(&wide(&long), true, &mut path).unwrap();
    assert_eq!(entry.name.as_str(), long);
    let mut output = [0; 64];
    assert_eq!(volume.read_at(entry.id, 0, &mut output), Ok(19));
    assert_eq!(&output[..19], b"Long unicode name\r\n");
}

#[test]
#[ignore = "requires the public Windows 10 NTFS partition (DEADOS_NTFS_WINDOWS_IMAGE)"]
fn readonly_windows_image() {
    let file = HostFile::open(std::env::var_os("DEADOS_NTFS_WINDOWS_IMAGE").unwrap()).unwrap();
    let sectors = file.metadata().unwrap().len() / SECTOR as u64;
    let mut disk = Image(file, sectors);
    let layout = super::super::foreign::probe(&mut disk).unwrap();
    let mut claims = std::vec![0; ReadOnlyNtfs::claim_bytes(&mut disk, layout).unwrap()];
    let mut storage = NtfsReadStorage::new();
    let mut volume = ReadOnlyNtfs::mount(disk, layout, 70, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    assert_eq!(volume.count(), 8);
    let (file, _, _) = volume
        .lookup(
            &r"TEST\1.TXT".encode_utf16().collect::<std::vec::Vec<_>>(),
            true,
            &mut [0; 512],
        )
        .unwrap();
    let expected = b"test test 123 456 test test 123 456 test test 123 456 test test 123 456 test test 123 456 test test 123 456 test test 123 456 test test 123 456";
    let mut data = [0; 256];
    assert_eq!(volume.read_at(file.id, 0, &mut data), Ok(expected.len()));
    assert_eq!(&data[..expected.len()], expected);
    let (folder, _, _) = volume
        .lookup(
            &"System Volume Information"
                .encode_utf16()
                .collect::<std::vec::Vec<_>>(),
            true,
            &mut [0; 512],
        )
        .unwrap();
    assert_eq!(folder.basic.attributes & 0x16, 0x16);
    let mut disk = volume.into_device();
    let (clusters, lcn, _) = geometry(&mut disk, layout, true).unwrap();
    let r = read_record(&mut disk, Extent { lcn, clusters: 1 }, 0).unwrap();
    let mft = RunMap::admit(find(&r, DATA, "").unwrap(), clusters).unwrap();
    let secure = read_record(&mut disk, &mft, 9).unwrap();
    let sds = find(&secure, DATA, "$SDS").unwrap();
    let map = RunMap::admit(sds, clusters).unwrap();
    let sector = map.physical_offset(0x40000, SECTOR).unwrap() / SECTOR as u64;
    let mut bytes = [0; SECTOR];
    disk.read(sector, &mut bytes).unwrap();
    bytes[40] ^= 1; // descriptor body, not just header
    let bad = FaultImage {
        base: disk,
        sectors: BTreeMap::from([(sector, bytes)]),
        writes_left: 0,
    };
    assert!(matches!(
        ReadOnlyNtfs::mount(bad, layout, 70, &mut storage, &mut claims),
        Err((_, Error::Corrupt))
    ));
}

#[test]
#[ignore = "requires independently authored journal fixtures (DEADOS_NTFS_JOURNAL_IMAGES)"]
fn readonly_clean_journal_image() {
    let root = std::path::PathBuf::from(std::env::var_os("DEADOS_NTFS_JOURNAL_IMAGES").unwrap());
    let mut storage = NtfsReadStorage::new();
    for (name, expected) in [
        ("clean.raw", None),
        ("dirty.raw", Some(Error::Unsupported)),
        ("pending.raw", Some(Error::Unsupported)),
        ("torn.raw", Some(Error::Corrupt)),
        ("dirty-volume.raw", Some(Error::Unsupported)),
    ] {
        let file = HostFile::open(root.join(name)).unwrap();
        let sectors = file.metadata().unwrap().len() / SECTOR as u64;
        let mut disk = Image(file, sectors);
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let mut claims = std::vec![0; ReadOnlyNtfs::claim_bytes(&mut disk, layout).unwrap()];
        let result = ReadOnlyNtfs::mount(disk, layout, 70, &mut storage, &mut claims);
        if let Some(expected) = expected {
            assert!(matches!(result, Err((_, e)) if e == expected), "{name}");
            continue;
        }
        let mut volume = result.map_err(|(_, e)| e).unwrap();
        assert_eq!(volume.count(), 1);
        let (file, _, _) = volume
            .lookup(
                &"voltest.txt".encode_utf16().collect::<std::vec::Vec<_>>(),
                true,
                &mut [0; 512],
            )
            .unwrap();
        let expected = b"DeadOS clean checkpoint verification.\r\n";
        let mut data = [0; 64];
        assert_eq!(volume.read_at(file.id, 0, &mut data), Ok(expected.len()));
        assert_eq!(&data[..expected.len()], expected);
        let disk = volume.into_device();
        assert!(matches!(
            NtfsVolume::mount(disk, layout, 70),
            Err((_, Error::Unsupported))
        ));
    }
}

#[test]
#[ignore = "requires an independently verified large NTFS directory image (DEADOS_NTFS_INDEX_IMAGE)"]
fn readonly_large_index_image() {
    let f = HostFile::open(std::env::var_os("DEADOS_NTFS_INDEX_IMAGE").unwrap()).unwrap();
    let sectors = f.metadata().unwrap().len() / SECTOR as u64;
    let mut disk = Image(f, sectors);
    let layout = super::super::foreign::probe(&mut disk).unwrap();
    let mut claims = std::vec![0; ReadOnlyNtfs::claim_bytes(&mut disk, layout).unwrap()];
    let mut storage = NtfsReadStorage::new();
    let mut volume = ReadOnlyNtfs::mount(disk, layout, 70, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    assert_eq!(volume.count(), 3206);
    let mut path = [0; 512];
    let (bulk, _, _) = volume
        .lookup(
            &"Bulk".encode_utf16().collect::<std::vec::Vec<_>>(),
            true,
            &mut path,
        )
        .unwrap();
    let (other, _, _) = volume
        .lookup(
            &"Other".encode_utf16().collect::<std::vec::Vec<_>>(),
            true,
            &mut path,
        )
        .unwrap();
    let mut cursor = 0;
    for n in 0..3200 {
        let (entry, next, _) = volume
            .directory_next(Some(bulk.id), cursor)
            .unwrap()
            .unwrap();
        assert_eq!(entry.name.as_str(), std::format!("FILE{n:04}.TXT"));
        assert!(next > cursor);
        cursor = next;
        if n % 257 == 0 || n == 3199 {
            let expected = std::format!("DeadOS index file {n:04}.\r\n");
            let mut data = [0; 64];
            assert_eq!(volume.read_at(entry.id, 0, &mut data), Ok(expected.len()));
            assert_eq!(&data[..expected.len()], expected.as_bytes());
            let (marker, _, _) = volume.directory_next(Some(other.id), 0).unwrap().unwrap();
            assert_eq!(marker.name.as_str(), "MARKER.TXT");
            let (found, _, _) = volume
                .lookup(
                    &std::format!(r"bulk\file{n:04}.txt")
                        .encode_utf16()
                        .collect::<std::vec::Vec<_>>(),
                    true,
                    &mut path,
                )
                .unwrap();
            assert_eq!(entry.id, found.id);
        }
    }
    let (sub, next, _) = volume
        .directory_next(Some(bulk.id), cursor)
        .unwrap()
        .unwrap();
    assert_eq!(sub.name.as_str(), "ZSub");
    assert!(
        volume
            .directory_next(Some(bulk.id), next)
            .unwrap()
            .is_none()
    );
    let (tail, _, _) = volume
        .lookup(
            &r"bulk\zsub\tail.txt"
                .encode_utf16()
                .collect::<std::vec::Vec<_>>(),
            true,
            &mut path,
        )
        .unwrap();
    let mut data = [0; 64];
    let expected = b"DeadOS nested high-index entry.\r\n";
    assert_eq!(volume.read_at(tail.id, 0, &mut data), Ok(expected.len()));
    assert_eq!(&data[..expected.len()], expected);
    let mut disk = volume.into_device();
    let (clusters, lcn, _) = geometry(&mut disk, layout, true).unwrap();
    let record = read_record(&mut disk, Extent { lcn, clusters: 1 }, 0).unwrap();
    let mft = RunMap::admit(find(&record, DATA, "").unwrap(), clusters).unwrap();
    let record = read_record(&mut disk, &mft, bulk.id as u32).unwrap();
    let attr = find(&record, INDEX_ALLOCATION, "$I30").unwrap();
    let map = RunMap::admit(attr, clusters).unwrap();
    assert!(attr.size() / INDEX as u64 > 128);
    assert!(map.count >= 3);
    let bitmap = find(&record, BITMAP, "$I30").unwrap().resident().unwrap();
    let vcn = (64..attr.size() / INDEX as u64)
        .rev()
        .find(|&n| bit(bitmap, n as u32))
        .unwrap();
    let offset = map.physical_offset(vcn * INDEX as u64, INDEX).unwrap();
    let sector = offset / SECTOR as u64;
    let mut data = [0; SECTOR];
    disk.read(sector, &mut data).unwrap();
    data[510] ^= 1;
    let bad = FaultImage {
        base: disk,
        sectors: BTreeMap::from([(sector, data)]),
        writes_left: 0,
    };
    assert!(matches!(
        ReadOnlyNtfs::mount(bad, layout, 70, &mut storage, &mut claims),
        Err((_, Error::Corrupt))
    ));
}

#[test]
#[ignore = "requires an independently verified fragmented MFT image (DEADOS_NTFS_MFT_IMAGE)"]
fn readonly_fragmented_mft_image() {
    let f = HostFile::open(std::env::var_os("DEADOS_NTFS_MFT_IMAGE").unwrap()).unwrap();
    let sectors = f.metadata().unwrap().len() / SECTOR as u64;
    let mut disk = Image(f, sectors);
    let layout = super::super::foreign::probe(&mut disk).unwrap();
    let (clusters, lcn, _) = geometry(&mut disk, layout, true).unwrap();
    let record = read_record(&mut disk, Extent { lcn, clusters: 1 }, 0).unwrap();
    let data = find(&record, DATA, "").unwrap();
    let mft = RunMap::admit(data, clusters).unwrap();
    assert!(mft.count >= 3);
    assert!(data.size() / RECORD as u64 > 32_768);
    assert!(data.extent(clusters).is_err());
    let bitmap = find(&record, BITMAP, "").unwrap();
    assert!(bitmap.size() > CLUSTER as u64);
    assert!(bitmap.runs(clusters).unwrap().count() >= 2);
    let bytes = ReadOnlyNtfs::claim_bytes(&mut disk, layout).unwrap();
    let mut storage = NtfsReadStorage::new();
    let mut claims = std::vec![0; bytes];
    let mut volume = ReadOnlyNtfs::mount(disk, layout, 70, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    assert_eq!(volume.count(), 3);
    let mut path = [0; 512];
    let (entry, _, allocation) = volume
        .lookup(
            &r"Docs\Large.bin"
                .encode_utf16()
                .collect::<std::vec::Vec<_>>(),
            true,
            &mut path,
        )
        .unwrap();
    let number = entry.id as u32;
    assert!(number > 32_768);
    assert_eq!(allocation, 12288);
    let mut actual = [0; 8193];
    assert_eq!(volume.read_at(entry.id, 0, &mut actual), Ok(actual.len()));
    assert!(
        actual
            .iter()
            .enumerate()
            .all(|(i, &b)| b == (i % 251) as u8)
    );
    let mut disk = volume.into_device();
    // Bad fixup in a record that lives in the last, relocated MFT run.
    let offset = (&mft).record_offset(number).unwrap();
    let sector = offset / SECTOR as u64;
    let mut bytes = [0; SECTOR];
    disk.read(sector, &mut bytes).unwrap();
    bytes[510] ^= 1;
    let bad = FaultImage {
        base: disk,
        sectors: BTreeMap::from([(sector, bytes)]),
        writes_left: 0,
    };
    assert!(matches!(
        ReadOnlyNtfs::mount(bad, layout, 70, &mut storage, &mut claims),
        Err((_, Error::Corrupt))
    ));
}

#[test]
#[ignore = "requires a clean independently formatted large NTFS image (DEADOS_NTFS_LARGE_IMAGE)"]
fn readonly_large_geometry_image() {
    let f = HostFile::open(std::env::var_os("DEADOS_NTFS_LARGE_IMAGE").unwrap()).unwrap();
    let sectors = f.metadata().unwrap().len() / SECTOR as u64;
    let mut disk = Image(f, sectors);
    let layout = super::super::foreign::probe(&mut disk).unwrap();
    let bytes = ReadOnlyNtfs::claim_bytes(&mut disk, layout).unwrap();
    assert!(bytes > CLUSTER);
    assert!(matches!(
        geometry(&mut disk, layout, false),
        Err(Error::Unsupported)
    ));
    let mut claims = std::vec![0xa5; bytes];
    let mut storage = NtfsReadStorage::new();
    let mut volume = ReadOnlyNtfs::mount(disk, layout, 70, &mut storage, &mut claims)
        .map_err(|(_, e)| e)
        .unwrap();
    assert_eq!(volume.count(), 3);
    drop(claims);
    let mut path = [0; 512];
    let (entry, _, allocation) = volume
        .lookup(
            &r"docs\large.bin"
                .encode_utf16()
                .collect::<std::vec::Vec<_>>(),
            true,
            &mut path,
        )
        .unwrap();
    assert_eq!(allocation, 12288);
    let mut data = [0; 8193];
    assert_eq!(volume.read_at(entry.id, 0, &mut data), Ok(data.len()));
    assert!(data.iter().enumerate().all(|(i, &b)| b == (i % 251) as u8));
    // $MFTMirr is on a distant LCN in the independently formatted large
    // image. Remove its bit beyond the first bitmap cluster in an overlay.
    let mut disk = volume.into_device();
    let (count, mft_lcn, mirror_lcn) = geometry(&mut disk, layout, true).unwrap();
    assert!(mirror_lcn as usize / 8 >= CLUSTER);
    let rec = read_record(
        &mut disk,
        Extent {
            lcn: mft_lcn,
            clusters: 1,
        },
        0,
    )
    .unwrap();
    let mft = find(&rec, DATA, "").unwrap().extent(count).unwrap();
    let rec = read_record(&mut disk, mft, 6).unwrap();
    let bitmap = find(&rec, DATA, "").unwrap();
    let mut logical = u64::from(mirror_lcn / 8);
    let mut sector = None;
    for run in bitmap.runs(count).unwrap() {
        let run = run.unwrap().unwrap();
        if logical < run.bytes() {
            sector = Some((run.offset() + logical) / SECTOR as u64);
            break;
        }
        logical -= run.bytes();
    }
    let at = sector.unwrap();
    let mut data = [0; SECTOR];
    disk.read(at, &mut data).unwrap();
    let byte = (logical % SECTOR as u64) as usize;
    let mask = 1 << (mirror_lcn % 8);
    assert_ne!(data[byte] & mask, 0);
    data[byte] &= !mask;
    let bad = FaultImage {
        base: disk,
        sectors: BTreeMap::from([(at, data)]),
        writes_left: 0,
    };
    let mut claims = std::vec![0; bytes];
    assert!(matches!(
        ReadOnlyNtfs::mount(bad, layout, 70, &mut storage, &mut claims),
        Err((_, Error::Corrupt))
    ));
}

#[test]
#[ignore = "requires an independently authored read-only NTFS hierarchy (DEADOS_NTFS_TREE_IMAGE)"]
fn readonly_hierarchy_image() {
    let path = std::env::var_os("DEADOS_NTFS_TREE_IMAGE").expect("explicit hierarchy image");
    let f = HostFile::open(path).unwrap();
    let sectors = f.metadata().unwrap().len() / SECTOR as u64;
    let mut device = Image(f, sectors);
    let layout = super::super::foreign::probe(&mut device).unwrap();
    let mut storage = NtfsReadStorage::new();
    let mut claims = std::vec![0; ReadOnlyNtfs::claim_bytes(&mut device, layout).unwrap()];
    let mut volume = ReadOnlyNtfs::mount(device, layout, b'F' as u16, &mut storage, &mut claims)
        .map_err(|(_, error)| error)
        .unwrap();
    let expected_count = std::env::var("DEADOS_NTFS_TREE_COUNT")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(30);
    assert_eq!(volume.count(), expected_count);
    let mut path = [0; 512];
    let lookup = |volume: &mut ReadOnlyNtfs<'_, Image>, name: &str, path: &mut [u16; 512]| {
        volume
            .lookup(
                &name.encode_utf16().collect::<std::vec::Vec<_>>(),
                true,
                path,
            )
            .unwrap()
    };
    let (file, _, allocation) = lookup(
        &mut volume,
        "project notes\\reports 2026\\read me.txt",
        &mut path,
    );
    assert_eq!(allocation, 12288);
    let (small, _, _) = lookup(
        &mut volume,
        "Project notes\\Reports 2026\\Small.txt",
        &mut path,
    );
    let (tail, _, _) = lookup(
        &mut volume,
        "Project notes\\Reports 2026\\Tail.bin",
        &mut path,
    );
    assert_eq!(file.length, 8193);
    let mut bytes = [0; 8193];
    assert_eq!(volume.read_at(file.id, 0, &mut bytes), Ok(8193));
    let header = b"DeadOS read-only partition verification. Source volume: 5\n";
    for (i, &v) in bytes.iter().enumerate() {
        let expected = if i < header.len() {
            header[i]
        } else if i % 64 == 63 {
            b'\n'
        } else {
            b'A' + ((i + b'5' as usize) % 26) as u8
        };
        assert_eq!(v, expected, "byte {i}");
    }
    assert_eq!(volume.read_at(small.id, 0, &mut bytes), Ok(24));
    assert_eq!(&bytes[..24], b"Resident NTFS contents\r\n");
    assert_eq!(tail.basic.attributes, 0x27);
    let mut data = [0xa5; 8196];
    assert_eq!(volume.read_at(tail.id, 0, &mut data), Ok(8195));
    assert_eq!(&data[..4096], &[b'A'; 4096]);
    assert_eq!(&data[4096..4101], &[b'B'; 5]);
    assert!(data[4101..8195].iter().all(|&b| b == 0));
    assert_eq!(data[8195], 0xa5);
    if expected_count > 32 {
        let (bulk, _, _) = lookup(&mut volume, "Bulk", &mut path);
        let (reports, _, _) = lookup(&mut volume, "Project notes\\Reports 2026", &mut path);
        let mut cursor = 0;
        let mut count = 0;
        let mut seen = [false; 120];
        while let Some((entry, next, allocation)) =
            volume.directory_next(Some(bulk.id), cursor).unwrap()
        {
            assert!(next > cursor);
            if entry.basic.attributes & 16 == 0 {
                let n: usize = entry.name.as_str()[4..8].parse().unwrap();
                assert!(!seen[n]);
                seen[n] = true;
                let (again, _, bytes) = lookup(
                    &mut volume,
                    &std::format!("Bulk\\FILE{n:04}.TXT"),
                    &mut path,
                );
                assert_eq!(again.id, entry.id);
                assert_eq!(allocation, bytes as u64);
                let expected = std::format!("NTFS lazy file {n:03}\r\n");
                let mut data = [0; 64];
                assert_eq!(volume.read_at(again.id, 0, &mut data), Ok(expected.len()));
                assert_eq!(&data[..expected.len()], expected.as_bytes());
            }
            assert!(
                volume
                    .directory_next(Some(reports.id), 0)
                    .unwrap()
                    .is_some()
            );
            cursor = next;
            count += 1;
        }
        assert_eq!(count, 132);
        assert!(seen.iter().all(|&v| v));
    }
    if let Some(bad) = std::env::var_os("DEADOS_NTFS_TREE_BAD_IMAGE") {
        drop(volume);
        let f = HostFile::open(bad).unwrap();
        let sectors = f.metadata().unwrap().len() / SECTOR as u64;
        let mut disk = Image(f, sectors);
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        assert!(matches!(
            ReadOnlyNtfs::mount(disk, layout, b'F' as u16, &mut storage, &mut claims),
            Err((_, Error::Corrupt))
        ));
    }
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
