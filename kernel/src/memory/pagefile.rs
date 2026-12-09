//! A dedicated, explicitly initialized paging-device format. Slot ownership
//! is volatile and lives with the physical allocator, never on this disk.
use crate::io::storage::{Block, Error, SECTOR};

pub const PAGE_SIZE: usize = 4096;
// DOSPAGE1 already stores the slot count as a u32. A 256 MiB image
// reserves its first 4 KiB page and admits the remaining 65535 slots.
pub const MAX_SLOTS: usize = 65535;
pub const MAGIC: &[u8; 8] = b"DOSPAGE1";
const SECTORS_PER_PAGE: u64 = (PAGE_SIZE / SECTOR) as u64;

pub struct PageFile<D> {
    device: D,
    slots: usize,
}

impl<D: Block> PageFile<D> {
    /// Never initialize an unknown device. Require an exact, explicitly
    /// provisioned geometry; page zero is reserved for the format header.
    pub fn mount(mut device: D) -> Result<Self, (Error, D)> {
        let mut header = [0; SECTOR];
        if let Err(error) = device.read(0, &mut header) {
            return Err((error, device));
        }
        let slots = u32::from_le_bytes(header[12..16].try_into().unwrap()) as usize;
        if &header[..8] != MAGIC
            || u32::from_le_bytes(header[8..12].try_into().unwrap()) != 1
            || !(1..=MAX_SLOTS).contains(&slots)
            || header[16..].iter().any(|&b| b != 0)
            || device.sectors() != (slots as u64 + 1) * SECTORS_PER_PAGE
        {
            return Err((Error::Unsupported, device));
        }
        Ok(Self { device, slots })
    }

    pub fn slots(&self) -> usize {
        self.slots
    }

    pub fn device_mut(&mut self) -> &mut D {
        &mut self.device
    }

    fn sector(&self, slot: usize) -> Result<u64, Error> {
        if slot >= self.slots {
            return Err(Error::Range);
        }
        Ok((slot as u64 + 1) * SECTORS_PER_PAGE)
    }

    pub fn read(&mut self, slot: usize, page: &mut [u8; PAGE_SIZE]) -> Result<(), Error> {
        let sector = self.sector(slot)?;
        self.device.read_sectors(sector, page)
    }

    /// Read only an admitted contiguous set of complete stored slots.
    /// The output is scratch storage; on error no bytes may be published.
    pub fn read_run(&mut self, first: usize, output: &mut [u8]) -> Result<(), Error> {
        let count = output.len() / PAGE_SIZE;
        if output.len() % PAGE_SIZE != 0
            || !(1..=super::PAGE_IN_BATCH).contains(&count)
            || first.checked_add(count).is_none_or(|end| end > self.slots)
        {
            return Err(Error::Range);
        }
        let sector = self.sector(first)?;
        self.device.read_sectors(sector, output)
    }

    /// Stage an entire slot, without committing its nonresident mapping.
    /// The caller must retain the RAM owner until a successful flush.
    pub fn stage_write(&mut self, slot: usize, page: &[u8; PAGE_SIZE]) -> Result<(), Error> {
        let sector = self.sector(slot)?;
        self.device.stage_write_sectors(sector, page)
    }

    pub fn abort(&mut self) {
        self.device.abort_staged_writes();
    }

    /// Commit the completed slot writes preceding this flush.
    pub fn flush(&mut self) -> Result<(), Error> {
        self.device.flush()
    }

    #[cfg(test)]
    fn write(&mut self, slot: usize, page: &[u8; PAGE_SIZE]) -> Result<(), Error> {
        self.stage_write(slot, page)?;
        self.flush()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    struct Disk {
        bytes: [[u8; SECTOR]; 24],
        fail: Option<u64>,
        flush_fail: bool,
    }
    impl Block for Disk {
        fn sectors(&self) -> u64 {
            24
        }
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            if self.fail == Some(sector) {
                return Err(Error::Device);
            }
            *out = *self.bytes.get(sector as usize).ok_or(Error::Range)?;
            Ok(())
        }
        fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
            if self.fail == Some(sector) {
                return Err(Error::Device);
            }
            *self.bytes.get_mut(sector as usize).ok_or(Error::Range)? = *input;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            if self.flush_fail {
                Err(Error::Device)
            } else {
                Ok(())
            }
        }
    }
    fn disk() -> Disk {
        let mut d = Disk {
            bytes: [[0; SECTOR]; 24],
            fail: None,
            flush_fail: false,
        };
        d.bytes[0][..8].copy_from_slice(MAGIC);
        d.bytes[0][8..12].copy_from_slice(&1u32.to_le_bytes());
        d.bytes[0][12..16].copy_from_slice(&2u32.to_le_bytes());
        d
    }
    /// Sparse host sectors let the maximum on-disk geometry be tested
    /// without allocating a 256 MiB test array.
    struct SparseDisk {
        sectors: u64,
        bytes: std::collections::BTreeMap<u64, [u8; SECTOR]>,
        fail: Option<u64>,
    }
    impl SparseDisk {
        fn new(slots: usize) -> Self {
            let mut header = [0; SECTOR];
            header[..8].copy_from_slice(MAGIC);
            header[8..12].copy_from_slice(&1u32.to_le_bytes());
            header[12..16].copy_from_slice(&(slots as u32).to_le_bytes());
            Self {
                sectors: (slots as u64 + 1) * SECTORS_PER_PAGE,
                bytes: [(0, header)].into_iter().collect(),
                fail: None,
            }
        }
    }
    impl Block for SparseDisk {
        fn sectors(&self) -> u64 {
            self.sectors
        }
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            if sector >= self.sectors {
                return Err(Error::Range);
            }
            if self.fail == Some(sector) {
                return Err(Error::Device);
            }
            *out = self.bytes.get(&sector).copied().unwrap_or([0; SECTOR]);
            Ok(())
        }
        fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
            if sector >= self.sectors {
                return Err(Error::Range);
            }
            if self.fail == Some(sector) {
                return Err(Error::Device);
            }
            self.bytes.insert(sector, *input);
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }

    #[test]
    fn legacy_and_maximum_v1_images_validate_exact_geometry_and_high_offsets() {
        assert_eq!(
            PageFile::mount(SparseDisk::new(1023)).ok().unwrap().slots(),
            1023
        );
        assert!(PageFile::mount(SparseDisk::new(MAX_SLOTS + 1)).is_err());
        let mut bad = SparseDisk::new(MAX_SLOTS);
        bad.sectors -= 1;
        assert!(PageFile::mount(bad).is_err());
        let mut bad = SparseDisk::new(MAX_SLOTS);
        bad.bytes.get_mut(&0).unwrap()[16] = 1;
        assert!(PageFile::mount(bad).is_err());
        let disk = SparseDisk::new(MAX_SLOTS);
        let header = disk.bytes[&0];
        let mut file = PageFile::mount(disk).ok().unwrap();
        assert_eq!(file.slots(), MAX_SLOTS);
        let a = [0x31; PAGE_SIZE];
        let b = core::array::from_fn(|i| (i % 251) as u8);
        let c = [0x97; PAGE_SIZE];
        file.write(0, &a).unwrap();
        file.write(1023, &b).unwrap();
        file.write(MAX_SLOTS - 1, &c).unwrap();
        let mut out = [0; PAGE_SIZE];
        for (index, expected) in [(0, &a), (1023, &b), (MAX_SLOTS - 1, &c)] {
            file.read(index, &mut out).unwrap();
            assert_eq!(&out, expected);
        }
        file.read(1022, &mut out).unwrap();
        assert_eq!(out, [0; PAGE_SIZE]);
        assert_eq!(file.read(MAX_SLOTS, &mut out), Err(Error::Range));
        assert_eq!(file.write(MAX_SLOTS, &a), Err(Error::Range));
        assert_eq!(file.device.bytes[&0], header);
        let last = (MAX_SLOTS as u64 + 1) * SECTORS_PER_PAGE - 1;
        assert_eq!(file.device.bytes[&last], [0x97; SECTOR]);
        file.device.fail = Some(last);
        assert_eq!(file.read(MAX_SLOTS - 1, &mut out), Err(Error::Device));
        assert_eq!(file.write(MAX_SLOTS - 1, &a), Err(Error::Device));
        assert_eq!(file.device.bytes[&0], header);
    }
    #[test]
    fn read_run_checks_complete_slot_geometry_and_propagates_partial_io_failure() {
        let mut file = PageFile::mount(SparseDisk::new(MAX_SLOTS)).ok().unwrap();
        let first = MAX_SLOTS - 3;
        for i in 0..3 {
            let page = core::array::from_fn(|at| ((at + i * 37) % 251) as u8);
            file.write(first + i, &page).unwrap();
        }
        let mut out = [0; 3 * PAGE_SIZE];
        file.read_run(first, &mut out).unwrap();
        for (i, page) in out.chunks_exact(PAGE_SIZE).enumerate() {
            assert!(
                page.iter()
                    .enumerate()
                    .all(|(at, &b)| b == ((at + i * 37) % 251) as u8)
            );
        }
        out.fill(0xa5);
        assert_eq!(file.read_run(first + 1, &mut out), Err(Error::Range));
        assert_eq!(file.read_run(usize::MAX, &mut out), Err(Error::Range));
        assert_eq!(
            file.read_run(first, &mut out[..PAGE_SIZE + 1]),
            Err(Error::Range)
        );
        assert_eq!(file.read_run(first, &mut []), Err(Error::Range));
        assert_eq!(out, [0xa5; 3 * PAGE_SIZE]);
        file.device.fail = Some((first as u64 + 2) * SECTORS_PER_PAGE + 3);
        assert_eq!(file.read_run(first, &mut out), Err(Error::Device));
        file.device.fail = None;
        file.read_run(first, &mut out).unwrap();
        assert_eq!(out[PAGE_SIZE], 37);
        assert_eq!(out[2 * PAGE_SIZE], 74);
    }
    #[test]
    fn rejects_unknown_geometry_and_isolates_exact_slots() {
        let mut bad = disk();
        bad.bytes[0][12] = 3;
        assert!(PageFile::mount(bad).is_err());
        let mut file = PageFile::mount(disk()).ok().unwrap();
        let page = core::array::from_fn(|i| (i % 251) as u8);
        let mut out = [0; PAGE_SIZE];
        assert_eq!(file.write(2, &page), Err(Error::Range));
        file.write(1, &page).unwrap();
        file.read(0, &mut out).unwrap();
        assert_eq!(out, [0; PAGE_SIZE]);
        file.read(1, &mut out).unwrap();
        assert_eq!(out, page);
        assert_eq!(&file.device.bytes[0][..8], MAGIC);
        file.device.fail = Some(17);
        assert_eq!(file.read(1, &mut out), Err(Error::Device));
        assert_eq!(file.write(1, &page), Err(Error::Device));
        file.device.fail = None;
        file.device.flush_fail = true;
        assert_eq!(file.write(1, &page), Err(Error::Device));
    }

    #[test]
    fn slot_io_dispatches_one_complete_range_and_separate_flush() {
        struct Bulk {
            disk: Disk,
            reads: usize,
            writes: usize,
            flushes: usize,
        }
        impl Block for Bulk {
            fn sectors(&self) -> u64 {
                self.disk.sectors()
            }
            fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
                assert_eq!(sector, 0, "only the header needs a single-sector read");
                self.disk.read(sector, out)
            }
            fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
                panic!("page writes must use the bulk transport")
            }
            fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), Error> {
                assert_eq!(out.len(), PAGE_SIZE);
                self.reads += 1;
                self.disk.read_sectors(sector, out)
            }
            fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
                assert_eq!(input.len(), PAGE_SIZE);
                self.writes += 1;
                self.disk.write_sectors(sector, input)
            }
            fn flush(&mut self) -> Result<(), Error> {
                self.flushes += 1;
                self.disk.flush()
            }
        }
        let mut file = PageFile::mount(Bulk {
            disk: disk(),
            reads: 0,
            writes: 0,
            flushes: 0,
        })
        .ok()
        .unwrap();
        let a = core::array::from_fn(|i| (i % 251) as u8);
        let b = [0xab; PAGE_SIZE];
        file.stage_write(0, &a).unwrap();
        file.stage_write(1, &b).unwrap();
        assert_eq!((file.device.writes, file.device.flushes), (2, 0));
        file.flush().unwrap();
        let mut out = [0; PAGE_SIZE];
        file.read(0, &mut out).unwrap();
        assert_eq!(out, a);
        file.read(1, &mut out).unwrap();
        assert_eq!(out, b);
        assert_eq!(
            (file.device.reads, file.device.writes, file.device.flushes),
            (2, 2, 1)
        );
        assert_eq!(file.stage_write(2, &a), Err(Error::Range));
        assert_eq!(file.device.writes, 2);
    }

    #[test]
    fn deferred_slot_writes_copy_input_and_abort_unsubmitted_candidates() {
        struct Deferred {
            disk: Disk,
            pending: std::vec::Vec<(u64, [u8; PAGE_SIZE])>,
        }
        impl Block for Deferred {
            fn sectors(&self) -> u64 {
                self.disk.sectors()
            }
            fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
                self.disk.read(sector, out)
            }
            fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
                panic!("staging must not publish a synchronous write")
            }
            fn stage_write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
                self.pending
                    .push((sector, *<&[u8; PAGE_SIZE]>::try_from(input).unwrap()));
                Ok(())
            }
            fn abort_staged_writes(&mut self) {
                self.pending.clear();
            }
            fn flush(&mut self) -> Result<(), Error> {
                for (sector, page) in self.pending.drain(..) {
                    self.disk.write_sectors(sector, &page)?;
                }
                self.disk.flush()
            }
        }
        let mut file = PageFile::mount(Deferred {
            disk: disk(),
            pending: std::vec::Vec::new(),
        })
        .ok()
        .unwrap();
        let mut a = [0x12; PAGE_SIZE];
        file.stage_write(0, &a).unwrap();
        a.fill(0x34);
        file.stage_write(1, &a).unwrap();
        assert_eq!(file.device.pending.len(), 2);
        assert_eq!(file.device.disk.bytes[8], [0; SECTOR]);
        file.abort();
        file.flush().unwrap();
        assert_eq!(file.device.disk.bytes[8], [0; SECTOR]);
        assert_eq!(file.device.disk.bytes[16], [0; SECTOR]);
        file.stage_write(0, &a).unwrap();
        a.fill(0x56);
        file.stage_write(1, &a).unwrap();
        file.flush().unwrap();
        let mut out = [0; PAGE_SIZE];
        file.read(0, &mut out).unwrap();
        assert_eq!(out, [0x34; PAGE_SIZE]);
        file.read(1, &mut out).unwrap();
        assert_eq!(out, a);
        assert!(file.device.pending.is_empty());
    }
}
