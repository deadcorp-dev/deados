//! Address spaces retain every mapped physical-page capability. Construction
//! is detached; retirement requires the architecture to end CPU translation use.
use super::{Frame, PhysicalMemory, Protection, SharedFrame};
use crate::process::ReadyImage;
use deados_paging::{Builder, Root};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpaceError {
    Paging(deados_paging::Error),
    Physical(super::Error),
    Capacity,
    Initialization,
    ForeignMemory,
    Active,
    NotCommitted,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Write,
    Execute,
}
pub trait PageInitializer {
    /// Initialize the entire owned page, zeroing bytes after the supplied prefix.
    /// The architecture implements the physical-memory association and writes.
    fn initialize(&mut self, physical: u64, prefix: &[u8]) -> Result<(), SpaceError>;
}
pub trait RootRetirement {
    /// End every CPU's use of this root, including cached translations, before
    /// returning success. The current platform joins AP user slices and
    /// retires non-global translations with PCID disabled.
    fn retire(&mut self, physical_root: u64) -> Result<(), SpaceError>;
}
#[derive(Debug)]
struct Mapping {
    virtual_address: u64,
    frame: Backing,
    protection: Protection,
}
#[derive(Debug)]
enum Backing {
    Private(Frame),
    Shared(SharedFrame),
}
impl Backing {
    fn address(&self) -> u64 {
        match self {
            Self::Private(f) => f.address(),
            Self::Shared(f) => f.address(),
        }
    }
    fn owned_by(&self, memory: &PhysicalMemory<'_>) -> bool {
        match self {
            Self::Private(f) => memory.owns(f),
            Self::Shared(f) => memory.owns_shared(f),
        }
    }
    fn release(self, memory: &mut PhysicalMemory<'_>) {
        match self {
            Self::Private(f) => memory.release(f).expect("owned private frame"),
            Self::Shared(f) => memory
                .release_shared(f)
                .expect("owned shared frame reference"),
        }
    }
}
#[derive(Debug)]
pub struct SpaceBuilder<'t, 'p, 'b, const N: usize> {
    tables: Option<Builder<'t>>,
    memory: &'p mut PhysicalMemory<'b>,
    pages: [Option<Mapping>; N],
}
#[derive(Debug)]
pub struct AddressSpace<const N: usize> {
    root: Root,
    pages: [Option<Mapping>; N],
}
/// A stopped address space's exclusive mapping and physical-page loan.
pub struct SpaceEditor<'a, 't, 'p, 'b, const N: usize> {
    tables: &'a mut Builder<'t>,
    pages: &'a mut [Option<Mapping>; N],
    memory: &'p mut PhysicalMemory<'b>,
}
impl<const N: usize> SpaceEditor<'_, '_, '_, '_, N> {
    /// Map an independent file-data snapshot in a wholly unused reservation.
    /// Every byte is read-only and non-executable; failure rolls back only
    /// pages created here. This does not admit executable PE code.
    pub fn read_only_data(
        &mut self,
        base: u64,
        bytes: &[u8],
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        let length = bytes.len() as u64;
        let end = checked_range(base, length)?;
        if self
            .pages
            .iter()
            .flatten()
            .any(|m| (base..end).contains(&m.virtual_address))
        {
            return Err(SpaceError::Initialization);
        }
        for offset in (0..bytes.len()).step_by(4096) {
            if let Err(error) = self.map(
                base + offset as u64,
                Protection::Read,
                &bytes[offset..offset + 4096],
                writer,
            ) {
                self.unmap_range(base, length)
                    .expect("new data mapping rollback");
                return Err(error);
            }
        }
        Ok(())
    }
    pub fn map(
        &mut self,
        address: u64,
        protection: Protection,
        prefix: &[u8],
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        map_page(
            self.tables,
            self.pages,
            self.memory,
            address,
            protection,
            prefix,
            writer,
        )
    }
    /// Construct a bound DLL in a wholly unused reservation. Failure retires
    /// every page staged by this operation without touching other mappings.
    pub fn image(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        let base = image.base();
        let bytes = image.bytes().len() as u64;
        let end = checked_range(base, bytes)?;
        if self
            .pages
            .iter()
            .flatten()
            .any(|m| (base..end).contains(&m.virtual_address))
        {
            return Err(SpaceError::Initialization);
        }
        for segment in image.segments() {
            for offset in (0..segment.bytes).step_by(4096) {
                let address = segment.base + offset;
                let source = (address - base) as usize;
                let result = image
                    .bytes()
                    .get(source..source + 4096)
                    .ok_or(SpaceError::Initialization)
                    .and_then(|prefix| self.map(address, segment.protection, prefix, writer));
                if let Err(error) = result {
                    self.unmap_range(base, bytes)
                        .expect("new DLL mapping rollback");
                    return Err(error);
                }
            }
        }
        Ok(())
    }
    pub fn unmap(&mut self, address: u64) -> Result<(), SpaceError> {
        let index = self
            .pages
            .iter()
            .position(|m| m.as_ref().is_some_and(|m| m.virtual_address == address))
            .ok_or(SpaceError::Initialization)?;
        let mapping = self.pages[index].as_ref().unwrap();
        if matches!(mapping.frame, Backing::Shared(_)) {
            return Err(SpaceError::Initialization);
        }
        let translated = self.tables.translate(address).map_err(SpaceError::Paging)?;
        if translated.physical != mapping.frame.address()
            || translated.protection != mapping.protection
        {
            return Err(SpaceError::ForeignMemory);
        }
        self.tables.unmap(address).map_err(SpaceError::Paging)?;
        self.pages[index].take().unwrap().frame.release(self.memory);
        Ok(())
    }
    /// Commit only missing pages, retaining existing contents and rolling back
    /// all pages newly created by a failed operation.
    pub fn zeroed(
        &mut self,
        address: u64,
        bytes: u64,
        protection: Protection,
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        let end = checked_range(address, bytes)?;
        if bytes / 4096 > N as u64 {
            return Err(SpaceError::Capacity);
        }
        let mut added = [0u64; N];
        let mut count = 0;
        self.validate_range(address, bytes)?;
        if self.pages.iter().flatten().any(|m| {
            (address..end).contains(&m.virtual_address) && matches!(m.frame, Backing::Shared(_))
        }) {
            return Err(SpaceError::Initialization);
        }
        for page in (address..end).step_by(4096) {
            if self
                .pages
                .iter()
                .flatten()
                .any(|m| m.virtual_address == page)
            {
                continue;
            }
            if let Err(error) = self.map(page, protection, &[], writer) {
                for page in added[..count].iter().rev() {
                    self.unmap(*page).expect("fresh mapping rollback");
                }
                return Err(error);
            }
            added[count] = page;
            count += 1;
        }
        // Every missing page has been committed successfully. Only now
        // change already-committed leaves, so allocation failure cannot
        // change existing protections or contents.
        self.protect_range(address, bytes, protection)
            .expect("validated complete private commit");
        Ok(())
    }

    /// The whole range must belong to retained committed pages. Validate
    /// all leaves before changing any one of them.
    pub fn protect_range(
        &mut self,
        address: u64,
        bytes: u64,
        protection: Protection,
    ) -> Result<Protection, SpaceError> {
        let end = checked_range(address, bytes)?;
        self.validate_range(address, bytes)?;
        let mut first = None;
        let mut count = 0u64;
        for mapping in self
            .pages
            .iter()
            .flatten()
            .filter(|m| (address..end).contains(&m.virtual_address))
        {
            if matches!(mapping.frame, Backing::Shared(_)) {
                return Err(SpaceError::Initialization);
            }
            if mapping.virtual_address == address {
                first = Some(mapping.protection);
            }
            count += 1;
        }
        if count != bytes / 4096 {
            return Err(SpaceError::NotCommitted);
        }
        for mapping in self
            .pages
            .iter_mut()
            .flatten()
            .filter(|m| (address..end).contains(&m.virtual_address))
        {
            let old = self
                .tables
                .protect(mapping.virtual_address, protection)
                .expect("validated stopped leaf");
            assert_eq!(old, mapping.protection);
            mapping.protection = protection;
        }
        Ok(first.expect("nonempty validated range"))
    }
    /// Decommit a range after verifying every leaf against its retained owner.
    /// Uncommitted pages are allowed; unrelated mappings are never touched.
    pub fn validate_range(&self, address: u64, bytes: u64) -> Result<(), SpaceError> {
        let end = checked_range(address, bytes)?;
        for m in self
            .pages
            .iter()
            .flatten()
            .filter(|m| (address..end).contains(&m.virtual_address))
        {
            let translated = self
                .tables
                .translate(m.virtual_address)
                .map_err(SpaceError::Paging)?;
            if translated.physical != m.frame.address() || translated.protection != m.protection {
                return Err(SpaceError::ForeignMemory);
            }
        }
        Ok(())
    }
    pub fn unmap_range(&mut self, address: u64, bytes: u64) -> Result<(), SpaceError> {
        self.validate_range(address, bytes)?;
        let end = address + bytes;
        for index in 0..N {
            if let Some(page) = self.pages[index]
                .as_ref()
                .filter(|m| (address..end).contains(&m.virtual_address))
                .map(|m| m.virtual_address)
            {
                self.unmap(page)?;
            }
        }
        Ok(())
    }
}
fn checked_range(address: u64, bytes: u64) -> Result<u64, SpaceError> {
    let end = address
        .checked_add(bytes)
        .ok_or(SpaceError::Initialization)?;
    if bytes == 0 || bytes & 4095 != 0 || address & 4095 != 0 || address < 1 << 32 || end > 1 << 47
    {
        return Err(SpaceError::Initialization);
    }
    Ok(end)
}
fn map_page<const N: usize>(
    tables: &mut Builder<'_>,
    pages: &mut [Option<Mapping>; N],
    memory: &mut PhysicalMemory<'_>,
    virtual_address: u64,
    protection: Protection,
    prefix: &[u8],
    writer: &mut impl PageInitializer,
) -> Result<(), SpaceError> {
    if prefix.len() > 4096 {
        return Err(SpaceError::Initialization);
    }
    let index = pages
        .iter()
        .position(|v| v.is_none())
        .ok_or(SpaceError::Capacity)?;
    let frame = memory.allocate().map_err(SpaceError::Physical)?;
    let result = writer.initialize(frame.address(), prefix).and_then(|_| {
        tables
            .map(virtual_address, frame.address(), protection)
            .map_err(SpaceError::Paging)
    });
    if let Err(error) = result {
        memory
            .release(frame)
            .expect("fresh page from this exclusive memory owner");
        return Err(error);
    }
    pages[index] = Some(Mapping {
        virtual_address,
        frame: Backing::Private(frame),
        protection,
    });
    Ok(())
}
impl<'t, 'p, 'b, const N: usize> SpaceBuilder<'t, 'p, 'b, N> {
    pub fn system_data(
        &mut self,
        frame: &SharedFrame,
        supervisor: &[u64; 512],
    ) -> Result<(), SpaceError> {
        let index = self
            .pages
            .iter()
            .position(Option::is_none)
            .ok_or(SpaceError::Capacity)?;
        let reference = self
            .memory
            .retain_shared(frame)
            .map_err(SpaceError::Physical)?;
        if let Err(error) = self
            .tables
            .as_mut()
            .expect("unsealed tables")
            .map_system_data(frame.address(), supervisor)
        {
            self.memory
                .release_shared(reference)
                .expect("unpublished shared reference");
            return Err(SpaceError::Paging(error));
        }
        self.pages[index] = Some(Mapping {
            virtual_address: deados_paging::SYSTEM_DATA,
            frame: Backing::Shared(reference),
            protection: Protection::Read,
        });
        Ok(())
    }
    pub fn new(
        words: &'t mut [[u64; 512]],
        physical: u64,
        kernel: [u64; 4],
        memory: &'p mut PhysicalMemory<'b>,
    ) -> Result<Self, SpaceError> {
        let tables = Builder::new(words, physical, kernel).map_err(SpaceError::Paging)?;
        Ok(Self {
            tables: Some(tables),
            memory,
            pages: core::array::from_fn(|_| None),
        })
    }
    pub fn map(
        &mut self,
        virtual_address: u64,
        protection: Protection,
        prefix: &[u8],
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        map_page(
            self.tables.as_mut().expect("unsealed tables"),
            &mut self.pages,
            self.memory,
            virtual_address,
            protection,
            prefix,
            writer,
        )
    }
    /// A failed multi-page image leaves its staged pages with this builder.
    /// Dropping the detached builder rolls all of them back through their owner.
    pub fn image(
        &mut self,
        image: &ReadyImage<'_, '_>,
        writer: &mut impl PageInitializer,
    ) -> Result<(), SpaceError> {
        for segment in image.segments() {
            for offset in (0..segment.bytes).step_by(4096) {
                let address = segment.base + offset;
                let source = (address - image.base()) as usize;
                let bytes = image
                    .bytes()
                    .get(source..source + 4096)
                    .ok_or(SpaceError::Initialization)?;
                self.map(address, segment.protection, bytes, writer)?;
            }
        }
        Ok(())
    }
    pub fn seal(mut self) -> AddressSpace<N> {
        let root = self.tables.take().expect("unsealed tables").seal();
        let pages = core::array::from_fn(|i| self.pages[i].take());
        AddressSpace { root, pages }
    }
}
impl<const N: usize> Drop for SpaceBuilder<'_, '_, '_, N> {
    fn drop(&mut self) {
        for mapping in &mut self.pages {
            if let Some(mapping) = mapping.take() {
                mapping.frame.release(self.memory);
            }
        }
    }
}
impl<const N: usize> AddressSpace<N> {
    pub fn root(&self) -> u64 {
        self.root.physical()
    }
    pub fn page_count(&self) -> usize {
        self.pages.iter().flatten().count()
    }
    /// Independently owned resident backing, excluding shared system pages.
    pub fn private_page_count(&self) -> usize {
        self.pages
            .iter()
            .flatten()
            .filter(|m| matches!(m.frame, Backing::Private(_)))
            .count()
    }
    /// Stop hardware translation before reborrowing the permanent table pool.
    /// The architecture supplies its exact retained physical association.
    pub fn edit<R>(
        &mut self,
        words: &mut [[u64; 512]],
        physical: u64,
        memory: &mut PhysicalMemory<'_>,
        cpu: &mut impl RootRetirement,
        action: impl FnOnce(&mut SpaceEditor<'_, '_, '_, '_, N>) -> Result<R, SpaceError>,
    ) -> Result<R, SpaceError> {
        if self
            .pages
            .iter()
            .flatten()
            .any(|m| !m.frame.owned_by(memory))
        {
            return Err(SpaceError::ForeignMemory);
        }
        cpu.retire(self.root())?;
        let pages = &mut self.pages;
        self.root
            .edit(words, physical, |tables| {
                action(&mut SpaceEditor {
                    tables,
                    pages,
                    memory,
                })
            })
            .map_err(SpaceError::Paging)?
    }
    /// Same-state/protection run beginning at a page in a reservation.
    /// The uncommitted case skips directly to the next committed leaf.
    pub fn protection_run(&self, start: u64, end: u64) -> (Option<Protection>, u64) {
        assert!(start < end && start & 4095 == 0 && end & 4095 == 0);
        let protection_at = |page| {
            self.pages
                .iter()
                .flatten()
                .find(|m| m.virtual_address == page)
                .map(|m| m.protection)
        };
        let protection = protection_at(start);
        let next = if protection.is_some() {
            let mut next = start + 4096;
            while next < end && protection_at(next) == protection {
                next += 4096;
            }
            next
        } else {
            self.pages
                .iter()
                .flatten()
                .map(|m| m.virtual_address)
                .filter(|&page| page > start && page < end)
                .min()
                .unwrap_or(end)
        };
        (protection, next)
    }
    pub fn translate(&self, virtual_address: u64, access: Access) -> Option<u64> {
        let page = virtual_address & !4095;
        let mapping = self
            .pages
            .iter()
            .flatten()
            .find(|p| p.virtual_address == page)?;
        let allowed = match access {
            Access::Read => mapping.protection.readable(),
            Access::Write => mapping.protection.writable(),
            Access::Execute => mapping.protection.executable(),
        };
        allowed.then_some(mapping.frame.address() + (virtual_address & 4095))
    }
    pub fn permits(&self, start: u64, bytes: u64, access: Access) -> bool {
        if bytes == 0 {
            return true;
        }
        let Some(end) = start.checked_add(bytes) else {
            return false;
        };
        let mut current = start;
        while current < end {
            if self.translate(current, access).is_none() {
                return false;
            }
            current = ((current & !4095) + 4096).min(end);
        }
        true
    }
    /// Failure returns the unchanged owner. No page is freed until both its
    /// physical allocator and the architecture retirement have been validated.
    pub fn retire(
        mut self,
        memory: &mut PhysicalMemory<'_>,
        cpu: &mut impl RootRetirement,
    ) -> Result<(), (SpaceError, Self)> {
        if self
            .pages
            .iter()
            .flatten()
            .any(|m| !m.frame.owned_by(memory))
        {
            return Err((SpaceError::ForeignMemory, self));
        }
        if let Err(error) = cpu.retire(self.root()) {
            return Err((error, self));
        }
        for mapping in &mut self.pages {
            if let Some(mapping) = mapping.take() {
                mapping.frame.release(memory);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use deados_bootinfo::BootInfo;
    use std::{vec, vec::Vec};
    fn information() -> Vec<u8> {
        let mut b = vec![0; 8];
        b.extend(6u32.to_le_bytes());
        b.extend(40u32.to_le_bytes());
        b.extend(24u32.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(0x100000u64.to_le_bytes());
        b.extend(0x10000u64.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend([0; 4]);
        b.extend([0, 0, 0, 0, 8, 0, 0, 0]);
        let length = b.len() as u32;
        b[..4].copy_from_slice(&length.to_le_bytes());
        b
    }
    struct Writer {
        initialized: usize,
    }
    impl PageInitializer for Writer {
        fn initialize(&mut self, _: u64, prefix: &[u8]) -> Result<(), SpaceError> {
            assert!(prefix.len() <= 4096);
            self.initialized += 1;
            Ok(())
        }
    }
    struct Cpu {
        refuse: bool,
    }
    #[test]
    fn shared_system_views_keep_one_backing_alive_until_the_last_space_retires() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let frame = memory.allocate().unwrap();
        let address = frame.address();
        let shared = memory.share(frame).unwrap();
        let supervisor = core::array::from_fn(|i| 0x40000000 + i as u64 * 0x200000 | 0x83);
        let mut first_words = [[0; 512]; 8];
        let mut second_words = [[0; 512]; 8];
        let mut first = SpaceBuilder::<4>::new(
            &mut first_words,
            0x800000,
            [0x200000, 0x201000, 0x202000, 0x203000],
            &mut memory,
        )
        .unwrap();
        first.system_data(&shared, &supervisor).unwrap();
        let first = first.seal();
        let mut second = SpaceBuilder::<4>::new(
            &mut second_words,
            0x800000,
            [0x200000, 0x201000, 0x202000, 0x203000],
            &mut memory,
        )
        .unwrap();
        second.system_data(&shared, &supervisor).unwrap();
        let mut second = second.seal();
        assert_eq!(
            first.translate(deados_paging::SYSTEM_DATA, Access::Read),
            Some(address)
        );
        assert_eq!(
            second.translate(deados_paging::SYSTEM_DATA, Access::Read),
            Some(address)
        );
        assert!(!first.permits(deados_paging::SYSTEM_DATA, 1, Access::Write));
        assert!(!first.permits(deados_paging::SYSTEM_DATA, 1, Access::Execute));
        assert_eq!(
            second.edit(
                &mut second_words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.unmap(deados_paging::SYSTEM_DATA)
            ),
            Err(SpaceError::Initialization)
        );
        memory.release_shared(shared).unwrap();
        first
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(memory.statistics().allocated_pages, 1);
        assert_eq!(
            second.translate(deados_paging::SYSTEM_DATA, Access::Read),
            Some(address)
        );
        second
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(
            memory.statistics(),
            crate::memory::physical::Statistics {
                peak_allocated_pages: 1,
                ..before
            }
        );
    }
    #[test]
    fn dynamic_commit_rolls_back_failure_and_reclaims_only_owned_range_after_retirement() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let mut words = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            [0x200000, 0x201000, 0x202000, 0x203000],
            &mut memory,
        )
        .unwrap();
        builder
            .map(0x140000000, Protection::ExecuteRead, b"code", &mut writer)
            .unwrap();
        let mut space = builder.seal();
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: true },
                |edit| edit.zeroed(0x1000000000, 8192, Protection::ReadWrite, &mut writer)
            ),
            Err(SpaceError::Active)
        );
        assert_eq!(space.page_count(), 1);
        struct Fails {
            left: usize,
        }
        impl PageInitializer for Fails {
            fn initialize(&mut self, _: u64, _: &[u8]) -> Result<(), SpaceError> {
                if self.left == 0 {
                    return Err(SpaceError::Initialization);
                }
                self.left -= 1;
                Ok(())
            }
        }
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.zeroed(
                    0x1000000000,
                    8192,
                    Protection::ReadWrite,
                    &mut Fails { left: 1 }
                )
            ),
            Err(SpaceError::Initialization)
        );
        assert_eq!(space.page_count(), 1);
        assert_eq!(memory.statistics().allocated_pages, 1);
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.zeroed(0x1000000000, 8192, Protection::ReadWrite, &mut writer),
            )
            .unwrap();
        let committed = writer.initialized;
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.zeroed(0x1000000000, 8192, Protection::ReadWrite, &mut writer),
            )
            .unwrap();
        assert_eq!(
            writer.initialized, committed,
            "recommit retains existing bytes"
        );
        assert!(space.permits(0x1000000fff, 2, Access::Write));
        assert!(!space.permits(0x1000000000, 1, Access::Execute));
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.unmap_range(0x1000000000, 8192),
            )
            .unwrap();
        assert_eq!(space.page_count(), 1);
        assert!(!space.permits(0x1000000000, 1, Access::Read));
        assert!(space.permits(0x140000000, 1, Access::Execute));
        let data = [0x5au8; 8192];
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.read_only_data(0x1000000000, &data, &mut Fails { left: 1 })
            ),
            Err(SpaceError::Initialization)
        );
        assert_eq!(space.page_count(), 1);
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.read_only_data(0x1000000000, &data, &mut writer),
            )
            .unwrap();
        assert!(space.permits(0x1000000000, 8192, Access::Read));
        assert!(!space.permits(0x1000000000, 1, Access::Write));
        assert!(!space.permits(0x1000000000, 1, Access::Execute));
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.read_only_data(0x140000000, &data, &mut writer)
            ),
            Err(SpaceError::Initialization)
        );
        assert!(space.permits(0x140000000, 1, Access::Execute));
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.unmap_range(0x1000000000, 8192),
            )
            .unwrap();
        space
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(
            memory.statistics(),
            crate::memory::physical::Statistics {
                peak_allocated_pages: 3,
                ..before
            }
        );
    }
    impl RootRetirement for Cpu {
        fn retire(&mut self, root: u64) -> Result<(), SpaceError> {
            assert_eq!(root, 0x800000);
            if self.refuse {
                Err(SpaceError::Active)
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn protection_is_atomic_and_noaccess_retains_commitment() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let mut words = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<8>::new(
            &mut words,
            0x800000,
            [0x200000, 0x201000, 0x202000, 0x203000],
            &mut memory,
        )
        .unwrap();
        let base = 0x1000000000;
        builder
            .map(base, Protection::ReadWrite, &[], &mut writer)
            .unwrap();
        let mut space = builder.seal();
        let frame = space.translate(base, Access::Write).unwrap();
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.protect_range(base, 8192, Protection::Read)
            ),
            Err(SpaceError::NotCommitted)
        );
        assert_eq!(space.translate(base, Access::Write), Some(frame));
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: true },
                |edit| edit.protect_range(base, 4096, Protection::NoAccess)
            ),
            Err(SpaceError::Active)
        );
        assert_eq!(
            space.edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.protect_range(base, 4096, Protection::NoAccess)
            ),
            Ok(Protection::ReadWrite)
        );
        for access in [Access::Read, Access::Write, Access::Execute] {
            assert!(!space.permits(base, 1, access));
        }
        assert_eq!(space.page_count(), 1);
        assert_eq!(
            space.protection_run(base, base + 8192),
            (Some(Protection::NoAccess), base + 4096)
        );
        assert_eq!(
            space.protection_run(base + 4096, base + 8192),
            (None, base + 8192)
        );
        space
            .edit(
                &mut words,
                0x800000,
                &mut memory,
                &mut Cpu { refuse: false },
                |edit| edit.zeroed(base, 8192, Protection::ReadWrite, &mut writer),
            )
            .unwrap();
        assert_eq!(writer.initialized, 2);
        assert_eq!(space.translate(base, Access::Write), Some(frame));
        assert_eq!(
            space.protection_run(base, base + 8192),
            (Some(Protection::ReadWrite), base + 8192)
        );
        space
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(memory.statistics().allocated_pages, 0);
    }
    #[test]
    fn code_permissions_and_retirement_gate_preserve_owned_frames() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let mut tables = [[0; 512]; 8];
        let mut writer = Writer { initialized: 0 };
        let mut builder = SpaceBuilder::<8>::new(
            &mut tables,
            0x800000,
            [0x200000, 0x201000, 0x202000, 0x203000],
            &mut memory,
        )
        .unwrap();
        builder
            .map(0x140000000, Protection::ExecuteRead, b"code", &mut writer)
            .unwrap();
        builder
            .map(0x700000000, Protection::ReadWrite, &[], &mut writer)
            .unwrap();
        let space = builder.seal();
        assert_eq!(writer.initialized, 2);
        assert!(space.permits(0x140000000, 4096, Access::Execute));
        assert!(!space.permits(0x140000000, 1, Access::Write));
        assert!(!space.permits(0x140000fff, 2, Access::Read));
        let (_, space) = space
            .retire(&mut memory, &mut Cpu { refuse: true })
            .unwrap_err();
        assert_eq!(memory.statistics().allocated_pages, 2);
        space
            .retire(&mut memory, &mut Cpu { refuse: false })
            .unwrap();
        assert_eq!(
            memory.statistics(),
            crate::memory::physical::Statistics {
                peak_allocated_pages: 2,
                ..before
            }
        );
    }
    #[test]
    fn dropping_a_failed_detached_build_returns_every_staged_page() {
        let bytes = information();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(&boot, &mut bits, &[]).unwrap();
        let before = memory.statistics();
        let mut tables = [[0; 512]; 4];
        let mut writer = Writer { initialized: 0 };
        {
            let mut builder = SpaceBuilder::<8>::new(
                &mut tables,
                0x800000,
                [0x200000, 0x201000, 0x202000, 0x203000],
                &mut memory,
            )
            .unwrap();
            builder
                .map(0x140000000, Protection::Read, b"data", &mut writer)
                .unwrap();
            assert!(
                builder
                    .map(0x700000000, Protection::Read, &[], &mut writer)
                    .is_err()
            );
        }
        assert_eq!(
            memory.statistics(),
            crate::memory::physical::Statistics {
                peak_allocated_pages: 2,
                ..before
            }
        );
    }
}
