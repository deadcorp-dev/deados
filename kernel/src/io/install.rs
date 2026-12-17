//! Live-media installation. Only the boot module supplies bytes and offsets.
//! The caller holds an exclusive fixed disk for the entire operation.
use super::storage::{Block, Error, SECTOR};

const START: usize = 2048;
const VOLUME: usize = 64 * 2048;
const END: usize = (START + VOLUME) * SECTOR;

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

pub struct CopyJob<'a> {
    image: Image<'a>,
    position: usize,
    verifying: bool,
    clear_mbr: bool,
    clear_backup: Option<u64>,
}

impl<'a> CopyJob<'a> {
    pub fn begin(image: Image<'a>, disk: &mut impl Block, saved: &Snapshot) -> Result<Self, Error> {
        let now = Snapshot::read(disk)?;
        if now.sectors != saved.sectors || now.records != saved.records {
            return Err(Error::Unsupported);
        }
        // The image replaces LBA 1. Invalidate the backup GPT header too,
        // unless the verified image itself reaches the last sector.
        let last = now.sectors - 1;
        let backup = last >= (image.size / SECTOR) as u64 && &now.records[2][..8] == b"EFI PART";
        Ok(Self {
            image,
            position: SECTOR,
            verifying: false,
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
        let mut offset = self.position;
        for part in self.image.parts {
            if offset >= part.len() {
                offset -= part.len();
                continue;
            }
            let bytes = &part[offset..part.len().min(offset + 512 * 1024)];
            let sector = (self.position / SECTOR) as u64;
            if self.verifying {
                verify(disk, sector, bytes)?;
            } else {
                disk.write_sectors(sector, bytes)?;
            }
            self.position += bytes.len();
            break;
        }
        if self.position == self.image.size {
            if self.verifying {
                let mbr = &self.image.parts[0][..SECTOR];
                disk.write(0, mbr.try_into().unwrap())?;
                disk.flush()?;
                verify(disk, 0, mbr)?;
                return Ok(100);
            }
            disk.flush()?;
            self.position = SECTOR;
            self.verifying = true;
        }
        Ok(if self.verifying { 50 } else { 0 } + (50 * self.position / self.image.size) as u32)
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
    }

    impl Block for Disk {
        fn sectors(&self) -> u64 {
            self.capacity
        }
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            *out = if sector == self.capacity - 1 {
                self.data[4]
            } else {
                self.data[sector as usize]
            };
            Ok(())
        }
        fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
            if self.fault == Some(sector) {
                return Err(Error::Device);
            }
            let index = if sector == self.capacity - 1 {
                4
            } else {
                sector as usize
            };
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
            assert!(CopyJob::begin(IMAGE, &mut disk, &saved).is_err());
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
            let mut job = CopyJob::begin(IMAGE, &mut disk, &saved).unwrap();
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
        let mut job = CopyJob::begin(IMAGE, &mut disk, &saved).unwrap();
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
        let mut job = CopyJob::begin(IMAGE, &mut disk, &saved).unwrap();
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
        let mut job = CopyJob::begin(IMAGE, &mut disk, &saved).unwrap();
        disk.fault = Some(2);
        job.advance(&mut disk).unwrap();
        assert_eq!(job.advance(&mut disk), Err(Error::Device));
        assert_eq!(disk.data[0], [0; SECTOR]);
        assert!(CopyJob::begin(IMAGE, &mut disk, &saved).is_err());
    }

    #[test]
    fn readback_mismatch_leaves_mbr_empty() {
        let mut disk = Disk::new();
        let saved = Snapshot::read(&mut disk).unwrap();
        let mut copy = CopyJob::begin(IMAGE, &mut disk, &saved).unwrap();
        for _ in 0..3 {
            copy.advance(&mut disk).unwrap();
        }
        disk.data[1][12] ^= 1;
        assert_eq!(copy.advance(&mut disk), Err(Error::Corrupt));
        assert_eq!(disk.data[0], [0; SECTOR]);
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
