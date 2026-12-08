//! Four-level AMD64 table construction over exclusively borrowed inactive
//! storage. Physical ownership and CPU activation remain outside this crate.
//! Seal consumes every mutable table loan before hardware page walks begin.
#![no_std]
#![forbid(unsafe_code)]
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;
const PRESENT: u64 = 1;
const USER: u64 = 4;
const NX: u64 = 1 << 63;
// Software bits distinguish an owned no-access leaf from an unused slot,
// and retain the requested execute-only policy on AMD64 (which has no
// separate hardware read bit for an executable user page).
const NO_ACCESS: u64 = 1 << 9;
const EXECUTE_ONLY: u64 = 1 << 10;
/// Fixed NT-compatible system facts page. Ordinary user mappings retain their
/// higher address range; this one read-only OS mapping has a separate API.
pub const SYSTEM_DATA: u64 = 0x7ffe0000;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protection {
    NoAccess,
    Read,
    ReadWrite,
    Execute,
    ExecuteRead,
    ExecuteReadWrite,
}
impl Protection {
    pub const fn readable(self) -> bool {
        !matches!(self, Self::NoAccess)
    }
    pub const fn writable(self) -> bool {
        matches!(self, Self::ReadWrite | Self::ExecuteReadWrite)
    }
    pub const fn executable(self) -> bool {
        matches!(
            self,
            Self::Execute | Self::ExecuteRead | Self::ExecuteReadWrite
        )
    }
    fn flags(self) -> u64 {
        USER | match self {
            Self::NoAccess => NO_ACCESS | NX,
            Self::Read => PRESENT | NX,
            Self::ReadWrite => PRESENT | NX | 2,
            Self::Execute => PRESENT | EXECUTE_ONLY,
            Self::ExecuteRead => PRESENT,
            Self::ExecuteReadWrite => PRESENT | 2,
        }
    }
    pub const fn win32(self) -> u32 {
        match self {
            Self::NoAccess => 1,
            Self::Read => 2,
            Self::ReadWrite => 4,
            Self::Execute => 0x10,
            Self::ExecuteRead => 0x20,
            Self::ExecuteReadWrite => 0x40,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Geometry,
    Address,
    KernelRange,
    TableAlias,
    Storage,
    AlreadyMapped,
    Absent,
    ForeignTable,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Translation {
    pub physical: u64,
    pub protection: Protection,
}
#[derive(Debug)]
pub struct Root {
    physical: u64,
    table_pages: usize,
    pool_pages: usize,
    kernel: [u64; 4],
    system_directory: Option<usize>,
}
impl Root {
    pub fn physical(&self) -> u64 {
        self.physical
    }
    pub fn table_pages(&self) -> usize {
        self.table_pages
    }
    /// Reborrow the same table pool after the architecture has stopped every
    /// CPU's use of this root. The caller grants the pool's physical association
    /// just as for Builder::new; this crate never dereferences physical memory.
    pub fn edit<R>(
        &mut self,
        words: &mut [[u64; 512]],
        physical: u64,
        action: impl FnOnce(&mut Builder<'_>) -> R,
    ) -> Result<R, Error> {
        if physical != self.physical
            || words.len() != self.pool_pages
            || self.table_pages > words.len()
            || words[0][0] & !0x20 != (physical + 4096) | 7
            || self.kernel.iter().enumerate().any(|(i, p)| {
                let expected = if i == 1 {
                    self.system_directory
                        .map_or(*p | 3, |directory| physical + directory as u64 * 4096 | 7)
                } else {
                    *p | 3
                };
                words[1][i] & !0x20 != expected
            })
        {
            return Err(Error::ForeignTable);
        }
        struct Edit<'r, 't> {
            root: &'r mut Root,
            tables: Builder<'t>,
        }
        impl Drop for Edit<'_, '_> {
            fn drop(&mut self) {
                self.root.table_pages = self.tables.used;
                self.root.system_directory = self.tables.system_directory;
            }
        }
        let used = self.table_pages;
        let kernel = self.kernel;
        let system_directory = self.system_directory;
        let mut edit = Edit {
            root: self,
            tables: Builder {
                words,
                physical,
                used,
                kernel,
                system_directory,
            },
        };
        Ok(action(&mut edit.tables))
    }
}
#[derive(Debug)]
pub struct Builder<'a> {
    words: &'a mut [[u64; 512]],
    physical: u64,
    used: usize,
    kernel: [u64; 4],
    system_directory: Option<usize>,
}
impl<'a> Builder<'a> {
    /// The caller retains the four external supervisor directories and grants
    /// this exact pool's physical association. Nothing here dereferences a PFN.
    /// The bootstrap PC profile reserves its first 4 GiB of virtual addresses
    /// for supervisor identity mappings; user images occupy higher low-half VA.
    pub fn new(
        words: &'a mut [[u64; 512]],
        physical: u64,
        kernel: [u64; 4],
    ) -> Result<Self, Error> {
        let length = (words.len() as u64)
            .checked_mul(4096)
            .ok_or(Error::Geometry)?;
        let end = physical.checked_add(length).ok_or(Error::Geometry)?;
        if words.len() < 2
            || physical == 0
            || physical & !ADDRESS != 0
            || end > 1 << 52
            || kernel
                .iter()
                .any(|p| *p == 0 || *p & !ADDRESS != 0 || (physical..end).contains(p))
        {
            return Err(Error::Geometry);
        }
        words.fill([0; 512]);
        words[0][0] = (physical + 4096) | 7;
        for (index, page) in kernel.iter().enumerate() {
            words[1][index] = page | 3;
        }
        Ok(Self {
            words,
            physical,
            used: 2,
            kernel,
            system_directory: None,
        })
    }
    fn indices(virtual_address: u64) -> Result<[usize; 4], Error> {
        if virtual_address < 1 << 32
            && !(SYSTEM_DATA..SYSTEM_DATA + 4096).contains(&virtual_address)
        {
            return Err(Error::KernelRange);
        }
        if virtual_address >= 1 << 47 {
            return Err(Error::Address);
        }
        Ok([
            ((virtual_address >> 39) & 511) as usize,
            ((virtual_address >> 30) & 511) as usize,
            ((virtual_address >> 21) & 511) as usize,
            ((virtual_address >> 12) & 511) as usize,
        ])
    }
    fn child(&self, entry: u64) -> Result<usize, Error> {
        if entry & PRESENT == 0 {
            return Err(Error::Absent);
        }
        if entry & (PRESENT | USER) != (PRESENT | USER) || entry & 0x80 != 0 {
            return Err(Error::KernelRange);
        }
        let address = entry & ADDRESS;
        let offset = address
            .checked_sub(self.physical)
            .ok_or(Error::ForeignTable)?;
        let index = (offset / 4096) as usize;
        if offset & 4095 != 0 || index >= self.used {
            return Err(Error::ForeignTable);
        }
        Ok(index)
    }
    pub fn map(
        &mut self,
        virtual_address: u64,
        physical: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        if virtual_address < 1 << 32 {
            return Err(Error::KernelRange);
        }
        let indices = Self::indices(virtual_address)?;
        if virtual_address & 4095 != 0 || physical == 0 || physical & !ADDRESS != 0 {
            return Err(Error::Address);
        }
        let table_end = self.physical + self.words.len() as u64 * 4096;
        if (self.physical..table_end).contains(&physical) || self.kernel.contains(&physical) {
            return Err(Error::TableAlias);
        }
        // Inspect the entire path and its capacity before publishing any links.
        let mut table = 0;
        let mut missing = None;
        for (level, slot) in indices[..3].iter().enumerate() {
            let entry = self.words[table][*slot];
            if entry == 0 {
                missing = Some((table, level));
                break;
            }
            table = self.child(entry)?;
        }
        if let Some((_, level)) = missing {
            if self
                .used
                .checked_add(3 - level)
                .is_none_or(|end| end > self.words.len())
            {
                return Err(Error::Storage);
            }
        } else if self.words[table][indices[3]] != 0 {
            return Err(Error::AlreadyMapped);
        }
        if let Some((mut parent, level)) = missing {
            for slot in &indices[level..3] {
                let next = self.used;
                self.used += 1;
                self.words[parent][*slot] = (self.physical + next as u64 * 4096) | 7;
                parent = next;
            }
            table = parent;
        }
        self.words[table][indices[3]] = physical | protection.flags();
        Ok(())
    }
    /// Clone the supplied supervisor directory and split only the containing
    /// identity large page. The caller grants the actual immutable boot PD.
    /// No permanent boot table or neighboring supervisor permission changes.
    pub fn map_system_data(&mut self, physical: u64, supervisor: &[u64; 512]) -> Result<(), Error> {
        if physical == 0 || physical & !ADDRESS != 0 {
            return Err(Error::Address);
        }
        if (self.physical..self.physical + self.words.len() as u64 * 4096).contains(&physical)
            || self.kernel.contains(&physical)
        {
            return Err(Error::TableAlias);
        }
        let indices = Self::indices(SYSTEM_DATA)?;
        let old = self.words[1][indices[1]];
        if old != self.kernel[indices[1]] | 3 {
            return Err(Error::AlreadyMapped);
        }
        let leaf = supervisor[indices[2]];
        let large_address = 0x000f_ffff_ffe0_0000u64;
        if supervisor.iter().any(|v| v & USER != 0)
            || leaf & 0x81 != 0x81
            || leaf & large_address != SYSTEM_DATA & !0x1fffff
        {
            return Err(Error::KernelRange);
        }
        if self.used + 2 > self.words.len() {
            return Err(Error::Storage);
        }
        let directory = self.used;
        let table = directory + 1;
        self.words[directory] = *supervisor;
        let mut flags = leaf & !large_address & !(0x80 | 0x1000 | USER);
        if leaf & 0x1000 != 0 {
            flags |= 0x80;
        }
        for at in 0..512 {
            self.words[table][at] = (leaf & large_address) + at as u64 * 4096 | flags;
        }
        self.words[table][indices[3]] = physical | Protection::Read.flags();
        self.words[directory][indices[2]] = (self.physical + table as u64 * 4096) | 7;
        self.words[1][indices[1]] = (self.physical + directory as u64 * 4096) | 7;
        self.used += 2;
        self.system_directory = Some(directory);
        Ok(())
    }
    pub fn translate(&self, virtual_address: u64) -> Result<Translation, Error> {
        let indices = Self::indices(virtual_address)?;
        let mut table = 0;
        for slot in &indices[..3] {
            table = self.child(self.words[table][*slot])?;
        }
        let entry = self.words[table][indices[3]];
        if entry & USER == 0 || entry & (PRESENT | NO_ACCESS) == 0 {
            return Err(Error::Absent);
        }
        Ok(Translation {
            physical: (entry & ADDRESS) + (virtual_address & 4095),
            protection: if entry & PRESENT == 0 {
                Protection::NoAccess
            } else if entry & NX == 0 {
                if entry & 2 != 0 {
                    Protection::ExecuteReadWrite
                } else if entry & EXECUTE_ONLY != 0 {
                    Protection::Execute
                } else {
                    Protection::ExecuteRead
                }
            } else if entry & 2 != 0 {
                Protection::ReadWrite
            } else {
                Protection::Read
            },
        })
    }
    /// Replace only the permissions of a retained leaf in an inactive root.
    pub fn protect(
        &mut self,
        virtual_address: u64,
        protection: Protection,
    ) -> Result<Protection, Error> {
        if virtual_address < 1 << 32 {
            return Err(Error::KernelRange);
        }
        if virtual_address & 4095 != 0 {
            return Err(Error::Address);
        }
        let old = self.translate(virtual_address)?;
        let indices = Self::indices(virtual_address)?;
        let mut table = 0;
        for slot in &indices[..3] {
            table = self.child(self.words[table][*slot])?;
        }
        // Retain the PFN and hardware accessed/dirty information.
        let leaf = &mut self.words[table][indices[3]];
        *leaf = old.physical | protection.flags() | (*leaf & 0x60);
        Ok(old.protection)
    }
    pub fn unmap(&mut self, virtual_address: u64) -> Result<Translation, Error> {
        if virtual_address < 1 << 32 {
            return Err(Error::KernelRange);
        }
        if virtual_address & 4095 != 0 {
            return Err(Error::Address);
        }
        let translated = self.translate(virtual_address)?;
        let indices = Self::indices(virtual_address)?;
        let mut table = 0;
        for slot in &indices[..3] {
            table = self.child(self.words[table][*slot])?;
        }
        self.words[table][indices[3]] = 0;
        Ok(translated)
    }
    pub fn seal(self) -> Root {
        Root {
            physical: self.physical,
            table_pages: self.used,
            pool_pages: self.words.len(),
            kernel: self.kernel,
            system_directory: self.system_directory,
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn protection_replaces_leaf_bits_without_losing_frame_or_exposing_system_data() {
        use super::*;
        let mut words = [[0; 512]; 8];
        let mut tables = Builder::new(
            &mut words,
            0x800000,
            [0x200000, 0x201000, 0x202000, 0x203000],
        )
        .unwrap();
        let address = 0x140000000;
        let frame = 0x900000;
        tables.map(address, frame, Protection::ReadWrite).unwrap();
        let index = Builder::indices(address).unwrap();
        let mut table = 0;
        for slot in &index[..3] {
            table = tables.child(tables.words[table][*slot]).unwrap();
        }
        for (protection, present, write, nx) in [
            (Protection::NoAccess, false, false, true),
            (Protection::Read, true, false, true),
            (Protection::Execute, true, false, false),
            (Protection::ExecuteRead, true, false, false),
            (Protection::ExecuteReadWrite, true, true, false),
            (Protection::ReadWrite, true, true, true),
        ] {
            tables.protect(address, protection).unwrap();
            let leaf = tables.words[table][index[3]];
            assert_eq!(leaf & ADDRESS, frame);
            assert_eq!(leaf & PRESENT != 0, present);
            assert_eq!(leaf & 2 != 0, write);
            assert_eq!(leaf & NX != 0, nx);
            assert_eq!(tables.translate(address).unwrap().protection, protection);
        }
        tables.protect(address, Protection::NoAccess).unwrap();
        assert_eq!(
            tables.map(address, 0x901000, Protection::Read),
            Err(Error::AlreadyMapped)
        );
        assert_eq!(tables.unmap(address).unwrap().physical, frame);
        assert_eq!(tables.translate(address), Err(Error::Absent));
        assert_eq!(
            tables.protect(SYSTEM_DATA, Protection::ReadWrite),
            Err(Error::KernelRange)
        );
    }

    #[test]
    fn system_data_carves_one_readonly_nx_leaf_without_mutating_boot_directory() {
        use super::*;
        let supervisor = core::array::from_fn(|i| 0x40000000 + i as u64 * 0x200000 | 0x83 | NX);
        let before = supervisor;
        let mut words = [[0; 512]; 8];
        let mut builder = Builder::new(
            &mut words,
            0x800000,
            [0x200000, 0x201000, 0x202000, 0x203000],
        )
        .unwrap();
        builder.map_system_data(0x900000, &supervisor).unwrap();
        assert_eq!(
            builder.translate(SYSTEM_DATA + 0x2c8).unwrap(),
            Translation {
                physical: 0x9002c8,
                protection: Protection::Read
            }
        );
        assert_eq!(
            builder.map(SYSTEM_DATA, 0x901000, Protection::ReadWrite),
            Err(Error::KernelRange)
        );
        assert_eq!(
            builder.map_system_data(0x901000, &supervisor),
            Err(Error::AlreadyMapped)
        );
        assert_eq!(supervisor, before);
        assert_eq!(builder.words[2][510], supervisor[510]);
        let special = ((SYSTEM_DATA >> 12) & 511) as usize;
        for i in 0..512 {
            assert_eq!(builder.words[3][i] & USER != 0, i == special);
        }
        assert_eq!(builder.words[3][special] & (NX | 2), NX);
        assert_eq!(builder.words[1][0], 0x200003);
        assert_eq!(builder.words[1][2], 0x202003);
    }
    #[test]
    fn system_data_capacity_and_invalid_supervisor_fail_before_publishing_tables() {
        use super::*;
        let mut supervisor = core::array::from_fn(|i| 0x40000000 + i as u64 * 0x200000 | 0x83);
        let mut words = [[0; 512]; 3];
        let mut builder = Builder::new(
            &mut words,
            0x800000,
            [0x200000, 0x201000, 0x202000, 0x203000],
        )
        .unwrap();
        let before = builder.words.to_vec();
        assert_eq!(
            builder.map_system_data(0x900000, &supervisor),
            Err(Error::Storage)
        );
        assert_eq!(builder.words, &before[..]);
        assert_eq!(builder.used, 2);
        supervisor[0] |= USER;
        assert_eq!(
            builder.map_system_data(0x900000, &supervisor),
            Err(Error::KernelRange)
        );
        assert_eq!(builder.words, &before[..]);
    }
    use super::*;
    const KERNEL: [u64; 4] = [0x200000, 0x201000, 0x202000, 0x203000];
    #[test]
    fn sealed_root_edits_retain_table_frontier_and_refuse_foreign_storage() {
        let mut storage = [[0; 512]; 8];
        let mut tables = Builder::new(&mut storage, 0x100000, KERNEL).unwrap();
        tables
            .map(0x140000000, 0x800000, Protection::ExecuteRead)
            .unwrap();
        let mut root = tables.seal();
        // Hardware page walks set Accessed even while software has no loan.
        storage[0][0] |= 0x20;
        storage[1][0] |= 0x20;
        root.edit(&mut storage, 0x100000, |tables| {
            tables
                .map(0x1000000000, 0x801000, Protection::ReadWrite)
                .unwrap();
        })
        .unwrap();
        let frontier = root.table_pages();
        assert!(frontier > 4);
        root.edit(&mut storage, 0x100000, |tables| {
            assert_eq!(tables.translate(0x140000000).unwrap().physical, 0x800000);
            assert_eq!(tables.unmap(0x1000000000).unwrap().physical, 0x801000);
            tables
                .map(0x1000000000, 0x802000, Protection::ReadWrite)
                .unwrap();
        })
        .unwrap();
        assert_eq!(root.table_pages(), frontier);
        assert_eq!(
            root.edit(&mut storage, 0x101000, |_| ()),
            Err(Error::ForeignTable)
        );
        let mut foreign = [[0; 512]; 8];
        assert_eq!(
            root.edit(&mut foreign, 0x100000, |_| ()),
            Err(Error::ForeignTable)
        );
    }
    #[test]
    fn user_permissions_do_not_expose_kernel_or_table_storage() {
        let mut storage = [[0; 512]; 8];
        let mut tables = Builder::new(&mut storage, 0x100000, KERNEL).unwrap();
        tables
            .map(0x140000000, 0x800000, Protection::ExecuteRead)
            .unwrap();
        tables
            .map(0x140001000, 0x801000, Protection::ReadWrite)
            .unwrap();
        assert_eq!(
            tables.translate(0x140000023),
            Ok(Translation {
                physical: 0x800023,
                protection: Protection::ExecuteRead
            })
        );
        assert_eq!(
            tables.translate(0x140001000).unwrap().protection,
            Protection::ReadWrite
        );
        assert_eq!(
            tables.map(0x100000, 0x900000, Protection::Read),
            Err(Error::KernelRange)
        );
        assert_eq!(
            tables.map(0x140002000, 0x100000, Protection::ReadWrite),
            Err(Error::TableAlias)
        );
        let root = tables.seal();
        assert_eq!(root.physical(), 0x100000);
        assert_eq!(root.table_pages(), 4);
        assert_eq!(storage[1][0] & USER, 0);
        assert_eq!(storage[1][3] & USER, 0);
    }
    #[test]
    fn insufficient_capacity_changes_neither_words_nor_frontier() {
        let mut storage = [[0; 512]; 3];
        let mut tables = Builder::new(&mut storage, 0x100000, KERNEL).unwrap();
        let mut before = [[0; 512]; 3];
        before.copy_from_slice(tables.words);
        assert_eq!(
            tables.map(0x140000000, 0x800000, Protection::Read),
            Err(Error::Storage)
        );
        assert_eq!(*tables.words, before);
        assert_eq!(tables.seal().table_pages(), 2);
    }
    #[test]
    fn detached_unmap_reuses_existing_tables_without_aliasing_pages() {
        let mut storage = [[0; 512]; 4];
        let mut tables = Builder::new(&mut storage, 0x100000, KERNEL).unwrap();
        tables.map(0x140000000, 0x800000, Protection::Read).unwrap();
        assert_eq!(
            tables.map(0x140000000, 0x801000, Protection::Read),
            Err(Error::AlreadyMapped)
        );
        assert_eq!(tables.unmap(0x140000000).unwrap().physical, 0x800000);
        tables
            .map(0x140000000, 0x801000, Protection::ReadWrite)
            .unwrap();
        assert_eq!(tables.seal().table_pages(), 4);
    }
}
