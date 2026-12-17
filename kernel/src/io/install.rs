//! Live-media installation. Only the boot module supplies bytes and offsets.
//! The caller holds an exclusive fixed disk for the entire operation.
use super::storage::{Block, Error, SECTOR};

const START: usize = 2048;
const VOLUME: usize = 64 * 2048;
const END: usize = (START + VOLUME) * SECTOR;

pub fn eligible(disk: &mut impl Block) -> Result<bool, Error> {
    if disk.sectors() < (START + VOLUME) as u64 || disk.media_offset() != 0 {
        return Ok(false);
    }
    let mut buffer = [0; SECTOR];
    for sector in [0, 1, disk.sectors() - 1] {
        disk.read(sector, &mut buffer)?;
        if buffer != [0; SECTOR] {
            return Ok(false);
        }
    }
    Ok(true)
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
}

impl<'a> CopyJob<'a> {
    pub fn begin(image: Image<'a>, disk: &mut impl Block) -> Result<Self, Error> {
        // Only accept a still empty MBR. Leave sector zero alone until commit.
        if !eligible(disk)? {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            image,
            position: SECTOR,
            verifying: false,
        })
    }

    /// Bound work per dispatch. Discard the job on error or completion.
    pub fn advance(&mut self, disk: &mut impl Block) -> Result<u32, Error> {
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
            assert_eq!(self.flushes, u32::from(sector == 0));
            self.data[sector as usize] = *input;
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
        assert!(CopyJob::begin(IMAGE, &mut disk).is_err());
        for index in [0, 1, 4] {
            let mut disk = Disk::new();
            assert_eq!(eligible(&mut disk), Ok(true));
            disk.data[index][27] = 9;
            assert!(CopyJob::begin(IMAGE, &mut disk).is_err());
            assert_eq!(disk.data[index][27], 9);
            assert_eq!(disk.flushes, 0);
        }
    }

    #[test]
    fn publishes_boot_sector_only_after_verification() {
        let mut disk = Disk::new();
        let mut job = CopyJob::begin(IMAGE, &mut disk).unwrap();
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
        let mut job = CopyJob::begin(IMAGE, &mut disk).unwrap();
        disk.fault = Some(2);
        job.advance(&mut disk).unwrap();
        assert_eq!(job.advance(&mut disk), Err(Error::Device));
        assert_eq!(disk.data[0], [0; SECTOR]);
        assert!(CopyJob::begin(IMAGE, &mut disk).is_err());
    }

    #[test]
    fn readback_mismatch_leaves_mbr_empty() {
        let mut disk = Disk::new();
        let mut copy = CopyJob::begin(IMAGE, &mut disk).unwrap();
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
