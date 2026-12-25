//! Three-level RISC-V entries (Sv39), and the supervisor's own tables.
//! Follows the RISC-V privileged architecture specification.
use super::{Error, Format, Protection};

const VALID: u64 = 1;
const READ: u64 = 1 << 1;
const WRITE: u64 = 1 << 2;
const EXECUTE: u64 = 1 << 3;
const USER: u64 = 1 << 4;
const GLOBAL: u64 = 1 << 5;
const ACCESSED: u64 = 1 << 6;
const DIRTY: u64 = 1 << 7;
// The two software bits. Their meaning depends on VALID and USER: a readable
// COW alias and a requested execute-only policy, or an owned no-access leaf.
const COPY_ON_WRITE: u64 = 1 << 8;
const EXECUTE_ONLY: u64 = 1 << 9;
const NO_ACCESS: u64 = 1 << 9;
/// Physical addresses have 56 bits.
const ADDRESS: u64 = 0x00ff_ffff_ffff_f000;
/// Address bits 12 and up are stored from bit 10.
const PAGE_SHIFT: u32 = 2;
/// Root slots of the upper, supervisor half.
const UPPER: usize = 256;

fn frame(entry: u64) -> u64 {
    entry << PAGE_SHIFT & ADDRESS
}

/// Supervisor root entries that every user root copies but never owns.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelLinks {
    upper: &'static [u64; UPPER],
    /// Physical range of the supervisor's tables.
    tables: (u64, u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sv39;

impl Format for Sv39 {
    const LEVELS: usize = 3;
    const ADDRESS: u64 = ADDRESS;
    const USER_END: u64 = 0x3f_ffff_0000;
    const ACCESSED: u64 = ACCESSED;
    // `leaf` already sets the bits that the hardware may leave to software.
    const ACTIVITY: u64 = 0;
    // Page walks never change links, where these bits are reserved.
    const WALKED: u64 = 0;
    const DEMAND_ZERO: u64 = 1 << 8;
    const SECTION_PENDING: u64 = 1 << 9;
    type Links = KernelLinks;

    fn link(table: u64) -> u64 {
        table >> PAGE_SHIFT | VALID
    }
    fn child(entry: u64) -> Result<u64, Error> {
        if entry & VALID == 0 {
            return Err(Error::Absent);
        }
        if entry & !(ADDRESS >> PAGE_SHIFT) != VALID {
            return Err(Error::KernelRange);
        }
        Ok(frame(entry))
    }
    /// A processor may fault instead of setting Accessed or Dirty, so new
    /// leaves start with both. An execute-only page stays readable, as it is
    /// on AMD64, because x64 programs can read theirs.
    fn leaf(physical: u64, protection: Protection) -> u64 {
        const LOADED: u64 = VALID | READ | ACCESSED;
        physical >> PAGE_SHIFT
            | USER
            | match protection {
                Protection::NoAccess => NO_ACCESS,
                Protection::Read => LOADED,
                Protection::ReadWrite => LOADED | WRITE | DIRTY,
                Protection::WriteCopy => LOADED | COPY_ON_WRITE,
                Protection::Execute => LOADED | EXECUTE | EXECUTE_ONLY,
                Protection::ExecuteRead => LOADED | EXECUTE,
                Protection::ExecuteReadWrite => LOADED | EXECUTE | WRITE | DIRTY,
            }
    }
    fn decode(entry: u64) -> Option<(u64, Protection)> {
        if entry & USER == 0 || entry & (VALID | NO_ACCESS) == 0 {
            return None;
        }
        let protection = if entry & VALID == 0 {
            Protection::NoAccess
        } else {
            match (entry & EXECUTE != 0, entry & WRITE != 0) {
                (true, true) => Protection::ExecuteReadWrite,
                (true, false) if entry & EXECUTE_ONLY != 0 => Protection::Execute,
                (true, false) => Protection::ExecuteRead,
                (false, true) => Protection::ReadWrite,
                (false, false) if entry & COPY_ON_WRITE != 0 => Protection::WriteCopy,
                (false, false) => Protection::Read,
            }
        };
        Some((frame(entry), protection))
    }
    fn owns(links: &KernelLinks, physical: u64) -> bool {
        (links.tables.0..links.tables.1).contains(&physical)
    }
    fn valid(links: &KernelLinks) -> bool {
        links.upper.iter().any(|&entry| entry != 0)
            && links
                .upper
                .iter()
                .all(|&entry| entry == 0 || entry & (VALID | USER) == VALID)
    }
    fn overlaps(links: &KernelLinks, start: u64, end: u64) -> bool {
        start < links.tables.1 && links.tables.0 < end
    }
    fn supervisor(links: &KernelLinks) -> impl Iterator<Item = (usize, u64)> {
        links
            .upper
            .iter()
            .enumerate()
            .filter(|(_, entry)| **entry != 0)
            .map(|(slot, entry)| (UPPER + slot, *entry))
    }
}

/// What the supervisor may do with a range of its own half.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KernelAccess {
    Read,
    ReadWrite,
    Execute,
}

/// Builds the supervisor's half in contiguous pages; the first is the root.
/// Pages are used in order and never returned. User access is never granted.
#[derive(Debug)]
pub struct KernelTables<'a> {
    pages: &'a mut [[u64; 512]],
    physical: u64,
    used: usize,
}

impl<'a> KernelTables<'a> {
    /// First address of the upper half.
    pub const START: u64 = 0xffff_ffc0_0000_0000;

    pub fn new(pages: &'a mut [[u64; 512]], physical: u64) -> Result<Self, Error> {
        let end = physical.checked_add(pages.len() as u64 * 4096);
        if pages.is_empty()
            || physical == 0
            || physical & !ADDRESS != 0
            || end.is_none_or(|end| end > ADDRESS + 4096)
        {
            return Err(Error::Geometry);
        }
        pages.fill([0; 512]);
        Ok(Self {
            pages,
            physical,
            used: 1,
        })
    }

    /// Physical address of the root.
    pub fn physical(&self) -> u64 {
        self.physical
    }

    pub fn table_pages(&self) -> usize {
        self.used
    }

    /// Bytes that one entry of a level maps, and its slot for an address.
    const fn span(level: usize) -> u64 {
        1 << super::shift::<Sv39>(level)
    }
    const fn slot(virtual_address: u64, level: usize) -> usize {
        (virtual_address >> super::shift::<Sv39>(level) & 511) as usize
    }

    fn child(&self, entry: u64) -> Option<usize> {
        let table = Sv39::child(entry).ok()?;
        Some(((table - self.physical) / 4096) as usize)
    }

    /// Map a range with the largest pages its addresses allow. After an error
    /// the range may be partly mapped, so the tables must not be used.
    pub fn map(
        &mut self,
        virtual_address: u64,
        physical: u64,
        bytes: u64,
        access: KernelAccess,
    ) -> Result<(), Error> {
        if bytes == 0
            || (virtual_address | physical | bytes) & 4095 != 0
            || virtual_address < Self::START
            || virtual_address.checked_add(bytes - 1).is_none()
            || physical
                .checked_add(bytes)
                .is_none_or(|end| end > ADDRESS + 4096)
        {
            return Err(Error::Address);
        }
        let rights = match access {
            KernelAccess::Read => READ,
            KernelAccess::ReadWrite => READ | WRITE,
            KernelAccess::Execute => READ | EXECUTE,
        };
        let mut offset = 0;
        while offset < bytes {
            let at = virtual_address + offset;
            let target = physical + offset;
            let level = (0..Sv39::LEVELS - 1)
                .find(|&level| {
                    (at | target) & (Self::span(level) - 1) == 0
                        && bytes - offset >= Self::span(level)
                })
                .unwrap_or(Sv39::LEVELS - 1);
            let mut table = 0;
            for above in 0..level {
                let slot = Self::slot(at, above);
                let entry = self.pages[table][slot];
                table = if entry == 0 {
                    let next = self.used;
                    if next == self.pages.len() {
                        return Err(Error::Storage);
                    }
                    self.used += 1;
                    self.pages[table][slot] = Sv39::link(self.physical + next as u64 * 4096);
                    next
                } else {
                    self.child(entry).ok_or(Error::AlreadyMapped)?
                };
            }
            let entry = &mut self.pages[table][Self::slot(at, level)];
            if *entry != 0 {
                return Err(Error::AlreadyMapped);
            }
            *entry = target >> PAGE_SHIFT | VALID | rights | GLOBAL | ACCESSED | DIRTY;
            offset += Self::span(level);
        }
        Ok(())
    }

    pub fn translate(&self, virtual_address: u64) -> Option<(u64, KernelAccess)> {
        if virtual_address < Self::START {
            return None;
        }
        let mut table = 0;
        for level in 0..Sv39::LEVELS {
            let entry = self.pages[table][Self::slot(virtual_address, level)];
            if entry & VALID == 0 {
                return None;
            }
            if let Some(child) = self.child(entry) {
                table = child;
                continue;
            }
            let access = match entry & (WRITE | EXECUTE) {
                0 => KernelAccess::Read,
                WRITE => KernelAccess::ReadWrite,
                _ => KernelAccess::Execute,
            };
            return Some((
                frame(entry) + (virtual_address & (Self::span(level) - 1)),
                access,
            ));
        }
        None
    }
}

impl KernelTables<'static> {
    /// End construction and share the supervisor's half with user roots.
    pub fn finish(self) -> KernelLinks {
        let end = self.physical + self.pages.len() as u64 * 4096;
        let pages: &'static [[u64; 512]] = self.pages;
        KernelLinks {
            upper: pages[0].last_chunk().expect("root has an upper half"),
            tables: (self.physical, end),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{
        COMPAT32_END, SYSTEM_DATA, TableBuilder, TableIo, TablePage, Translation, USER_START,
        UserLayout,
    };
    use std::{boxed::Box, vec, vec::Vec};

    type Fixed<'a> = TableBuilder<'a, (), Sv39>;
    const TABLES: u64 = 0x8000_0000;
    const POOL: u64 = 0x9000_0000;
    const GIB: u64 = 1 << 30;
    const WINDOW: u64 = KernelTables::START;
    const IMAGE: u64 = 0xffff_ffff_8000_0000;

    fn pool(pages: usize) -> &'static mut [[u64; 512]] {
        Box::leak(vec![[u64::MAX; 512]; pages].into_boxed_slice())
    }

    fn kernel() -> KernelLinks {
        let mut tables = KernelTables::new(pool(4), POOL).unwrap();
        tables
            .map(WINDOW, 0, 2 * GIB, KernelAccess::ReadWrite)
            .unwrap();
        tables
            .map(IMAGE, 0x8020_0000, 0x20_0000, KernelAccess::Execute)
            .unwrap();
        tables.finish()
    }

    #[test]
    fn leaves_use_the_specified_bits_and_round_trip() {
        for (protection, bits) in [
            (Protection::NoAccess, 0x210),
            (Protection::Read, 0x53),
            (Protection::ReadWrite, 0xd7),
            (Protection::WriteCopy, 0x153),
            (Protection::Execute, 0x25b),
            (Protection::ExecuteRead, 0x5b),
            (Protection::ExecuteReadWrite, 0xdf),
        ] {
            for physical in [0x1000, 0x8765_4000, ADDRESS] {
                let entry = Sv39::leaf(physical, protection);
                assert_eq!(entry, physical >> 12 << 10 | bits);
                assert_eq!(Sv39::decode(entry), Some((physical, protection)));
                // No leaf can be mistaken for a table.
                assert!(Sv39::child(entry).is_err());
            }
        }
        for marker in [Sv39::DEMAND_ZERO, Sv39::SECTION_PENDING, Sv39::PAGED_OUT] {
            assert_eq!(marker & VALID, 0);
            assert_eq!(Sv39::decode(marker), None);
            assert_eq!(Sv39::child(marker), Err(Error::Absent));
        }
        assert_eq!(Sv39::link(0x8765_4000), 0x21d9_5001);
        assert_eq!(Sv39::child(0x21d9_5001), Ok(0x8765_4000));
        assert_eq!(Sv39::child(0), Err(Error::Absent));
        // Supervisor leaves and reserved bits are not user tables.
        for bits in [READ, EXECUTE, USER, GLOBAL, ACCESSED, 1 << 54, 1 << 63] {
            assert_eq!(Sv39::child(0x21d9_5001 | bits), Err(Error::KernelRange));
        }
    }

    #[test]
    fn user_roots_share_the_upper_half_and_stop_at_the_format_limit() {
        let kernel = kernel();
        let mut words = vec![[u64::MAX; 512]; 8];
        let mut tables = Fixed::new(&mut words, TABLES, kernel).unwrap();
        let root = tables.fixed_words()[0];
        assert_eq!(root[0], Sv39::link(TABLES + 4096));
        assert!(root[1..256].iter().all(|&entry| entry == 0));
        assert_eq!(root[256..], kernel.upper[..]);
        assert_eq!(root[256..].iter().filter(|&&entry| entry != 0).count(), 3);

        assert_eq!(
            tables.map(USER_START - 4096, 0x1000, Protection::Read),
            Err(Error::KernelRange)
        );
        tables
            .map(Sv39::USER_END - 4096, 0x1000, Protection::ReadWrite)
            .unwrap();
        for beyond in [Sv39::USER_END, 0x40_0000_0000, 0x7fff_fffe_0000] {
            assert_eq!(
                tables.map(beyond, 0x1000, Protection::Read),
                Err(Error::Address)
            );
            assert_eq!(tables.translate(beyond), Err(Error::Address));
            assert_eq!(
                tables.required_tables(0x10000, beyond + 4096),
                Err(Error::Address)
            );
        }
        // Tables of either half never become user memory.
        for alias in [TABLES, TABLES + 7 * 4096, POOL, POOL + 3 * 4096] {
            assert_eq!(
                tables.map(0x40000, alias, Protection::Read),
                Err(Error::TableAlias)
            );
        }
        tables
            .map(0x40000, POOL + 4 * 4096, Protection::Read)
            .unwrap();

        let mut root = tables.seal();
        root.edit(&mut words, TABLES, |tables| {
            assert_eq!(
                tables.translate(Sv39::USER_END - 1),
                Ok(Translation {
                    physical: 0x1fff,
                    protection: Protection::ReadWrite
                })
            );
        })
        .unwrap();
        words[0][511] = 0;
        words[0][510] ^= DIRTY;
        assert_eq!(
            root.edit(&mut words, TABLES, |_| ()),
            Err(Error::ForeignTable)
        );

        let mut compatible = Fixed::new_compat32(&mut words, TABLES, kernel).unwrap();
        assert_eq!(
            compatible.map(COMPAT32_END, 0x1000, Protection::Read),
            Err(Error::Address)
        );
        // User tables may not lie among the supervisor's.
        for physical in [POOL - 4096, POOL + 4096] {
            assert!(Fixed::new(&mut words, physical, kernel).is_err());
        }
    }

    #[test]
    fn dynamic_tables_grow_and_reclaim_with_one_level_less() {
        type Page = Box<[u64; 512]>;
        fn page(physical: u64) -> TablePage<Page> {
            TablePage::new(physical, Box::new([u64::MAX; 512]))
        }
        let io = TableIo {
            read: |p: &Page, i| p[i],
            write: |p: &mut Page, i, v| p[i] = v,
            zero: |p: &mut Page| p.fill(0),
            empty: |p: &Page| p.iter().all(|&v| v == 0),
        };
        let mut tables = TableBuilder::<Page, Sv39>::new_dynamic_for(
            UserLayout::Native64,
            kernel(),
            io,
            [page(TABLES), page(TABLES + 4096)],
        )
        .unwrap();
        assert!(tables.provide(page(POOL)).is_err());
        assert!(tables.provide(page(1 << 56)).is_err());
        // The facts page is in the second gigabyte, unlike the first table.
        assert_eq!(
            tables.required_tables(SYSTEM_DATA, SYSTEM_DATA + 4096),
            Ok(2)
        );
        assert_eq!(tables.required_tables(USER_START, 0x20000), Ok(1));
        // Two leaf tables on each side of a gigabyte boundary.
        let start = 5 * GIB - 0x40_0000;
        let end = 5 * GIB + 0x40_0000;
        assert_eq!(tables.required_tables(start, end), Ok(6));
        assert_eq!(tables.reserve_demand(start), Err(Error::Storage));
        for index in 0..8 {
            tables.provide(page(TABLES + (index + 2) * 4096)).unwrap();
        }
        tables.map_system_data(0x1000).unwrap();
        for address in (start..end).step_by(0x20_0000) {
            tables.reserve_demand(address).unwrap();
            tables.reserve_section(address + 4096).unwrap();
            assert!(tables.is_demand(address) && !tables.is_section_pending(address));
        }
        assert_eq!((tables.used, tables.available_tables()), (10, 0));
        tables
            .materialize(start, 0x5000, Protection::ReadWrite)
            .unwrap();
        tables
            .page_out_private(start, 0x5000, Protection::ReadWrite)
            .unwrap();
        assert!(tables.is_paged_out(start));
        tables
            .page_in_private(start, 0x6000, Protection::Read)
            .unwrap();
        let mut root = tables.seal();
        let mut released = 0;
        root.edit_dynamic(|tables| {
            tables.unmap(start).unwrap();
            for address in (start + 0x20_0000..end).step_by(0x20_0000) {
                tables.clear_demand(address).unwrap();
            }
            assert_eq!(tables.used, 10);
            for address in (start..end).step_by(0x20_0000) {
                tables.clear_section(address + 4096).unwrap();
            }
            assert_eq!(tables.used, 4);
            tables.release_unused(|_| released += 1);
            assert_eq!(tables.translate(SYSTEM_DATA + 5).unwrap().physical, 0x1005);
        })
        .unwrap();
        assert_eq!((released, root.table_pages()), (6, 4));
    }

    #[test]
    fn protection_changes_and_sampling_keep_the_frame() {
        let mut words = vec![[0; 512]; 8];
        let mut tables = Fixed::new(&mut words, TABLES, kernel()).unwrap();
        let address = 0x1_4000_0000;
        tables.map(address, 0x5000, Protection::ReadWrite).unwrap();
        for protection in [
            Protection::NoAccess,
            Protection::Execute,
            Protection::WriteCopy,
            Protection::ExecuteReadWrite,
            Protection::Read,
        ] {
            tables.protect(address, protection).unwrap();
            assert_eq!(
                tables.translate(address + 9),
                Ok(Translation {
                    physical: 0x5009,
                    protection
                })
            );
        }
        for accessed in [true, false] {
            assert_eq!(
                tables.sample_private_accessed(address, 0x5000, Protection::Read),
                Ok(accessed)
            );
        }
        let (table, slot) = tables.leaf_index(address).unwrap();
        let sampled = tables.read(table, slot);
        for cleared in [true, false] {
            assert_eq!(tables.restore_accessed(address), Ok(cleared));
        }
        assert_eq!(tables.read(table, slot), sampled | ACCESSED);
        tables.protect(address, Protection::NoAccess).unwrap();
        assert_eq!(tables.restore_accessed(address), Ok(false));
        assert_eq!(tables.restore_accessed(address + 4096), Err(Error::Absent));
        tables.protect(address, Protection::WriteCopy).unwrap();
        tables.privatize(address, 0x5000, 0x6000).unwrap();
        assert_eq!(
            tables.unmap(address),
            Ok(Translation {
                physical: 0x6000,
                protection: Protection::ReadWrite
            })
        );
    }

    #[test]
    fn supervisor_ranges_use_the_largest_pages_that_fit() {
        let mut tables = KernelTables::new(pool(16), POOL).unwrap();
        // From 4 KiB below 1 GiB to 2 MiB + 4 KiB above 3 GiB.
        let (start, end) = (GIB - 4096, 3 * GIB + 0x20_1000);
        tables
            .map(WINDOW + start, start, end - start, KernelAccess::ReadWrite)
            .unwrap();
        // The two gigabytes in the middle need no table.
        assert_eq!(tables.table_pages(), 5);
        let root = &tables.pages[0];
        assert_eq!(root[257], GIB >> 2 | 0xe7);
        assert_eq!(root[258], (2 * GIB) >> 2 | 0xe7);
        assert_eq!(tables.translate(WINDOW + start - 1), None);
        assert_eq!(tables.translate(WINDOW + end), None);
        for address in [start, GIB, 2 * GIB + 123, 3 * GIB + 0x1f_ffff, end - 1] {
            assert_eq!(
                tables.translate(WINDOW + address),
                Some((address, KernelAccess::ReadWrite))
            );
        }
        // A shifted range cannot use large pages.
        tables
            .map(IMAGE, 0x1000, 0x20_0000, KernelAccess::Execute)
            .unwrap();
        tables
            .map(IMAGE + 0x20_0000, 0x40_0000, 0x1000, KernelAccess::Read)
            .unwrap();
        assert_eq!(tables.table_pages(), 8);
        assert_eq!(
            tables.translate(IMAGE + 0x1f_f123),
            Some((0x20_0123, KernelAccess::Execute))
        );
        assert_eq!(
            tables.translate(IMAGE + 0x20_0123),
            Some((0x40_0123, KernelAccess::Read))
        );
        // Nothing here is a user mapping or can be written and executed.
        for entry in tables.pages[..8].iter().flatten().filter(|e| **e != 0) {
            assert_eq!(entry & USER, 0);
            assert_ne!(entry & (WRITE | EXECUTE), WRITE | EXECUTE);
        }
    }

    #[test]
    fn supervisor_mapping_refuses_overlaps_bad_ranges_and_exhaustion() {
        let mut tables = KernelTables::new(pool(3), POOL).unwrap();
        let map = |tables: &mut KernelTables, at, bytes| {
            tables.map(at, 0x4000_0000, bytes, KernelAccess::Read)
        };
        for (at, bytes) in [
            (WINDOW, 0),
            (WINDOW, 4095),
            (WINDOW + 1, 4096),
            (WINDOW - 4096, 8192),
            (0, 4096),
            (0xffff_ffff_ffff_f000, 8192),
        ] {
            assert_eq!(map(&mut tables, at, bytes), Err(Error::Address));
        }
        assert_eq!(
            tables.map(WINDOW, ADDRESS, 8192, KernelAccess::Read),
            Err(Error::Address)
        );
        assert_eq!(tables.table_pages(), 1);
        map(&mut tables, WINDOW + 4096, 4096).unwrap();
        assert_eq!(tables.table_pages(), 3);
        for (at, bytes) in [
            (WINDOW + 4096, 4096),
            (WINDOW, 8192),
            (WINDOW, 0x20_0000),
            (WINDOW, GIB),
        ] {
            assert_eq!(map(&mut tables, at, bytes), Err(Error::AlreadyMapped));
        }
        map(&mut tables, WINDOW + GIB, GIB).unwrap();
        assert_eq!(
            map(&mut tables, WINDOW + GIB + 4096, 4096),
            Err(Error::AlreadyMapped)
        );
        assert_eq!(map(&mut tables, IMAGE, 4096), Err(Error::Storage));
        // The last page of the address space is usable.
        let mut tables = KernelTables::new(pool(3), POOL).unwrap();
        map(&mut tables, 0xffff_ffff_ffff_f000, 4096).unwrap();
        assert!(tables.translate(u64::MAX).is_some());

        assert!(KernelTables::new(&mut [], POOL).is_err());
        for physical in [0, POOL + 1, ADDRESS, 1 << 56] {
            assert!(KernelTables::new(pool(2), physical).is_err());
        }
        let empty = KernelTables::new(pool(1), POOL).unwrap().finish();
        assert!(!Sv39::valid(&empty));
        let slots: Vec<_> = Sv39::supervisor(&kernel()).map(|(slot, _)| slot).collect();
        assert_eq!(slots, [256, 257, 510]);
    }
}
