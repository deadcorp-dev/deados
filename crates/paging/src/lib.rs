//! User page tables over exclusively borrowed inactive storage. Physical
//! ownership and CPU activation remain outside this crate. Seal consumes every
//! mutable table loan before hardware page walks begin. The owner is the same
//! for every processor; a [`Format`] supplies its entries and address limits.
#![no_std]
#![forbid(unsafe_code)]
mod amd64;
mod sv39;

use core::fmt::Debug;

pub use amd64::{Amd64, KERNEL_SLOT_FLAGS, KERNEL_SLOTS};
pub use sv39::{KernelAccess, KernelTables, Sv39};

/// The format of the processor this kernel runs on.
#[cfg(not(target_arch = "riscv64"))]
pub type Native = Amd64;
#[cfg(target_arch = "riscv64")]
pub type Native = Sv39;
pub type KernelLinks = <Native as Format>::Links;
/// User tables in the processor's own format.
pub type Builder<'a, T = ()> = TableBuilder<'a, T, Native>;
pub type Root<T = ()> = TableRoot<T, Native>;

/// Entries and address limits of one hardware page-table format. Tables have
/// 512 entries of eight bytes and the last level maps 4 KiB pages.
pub trait Format {
    const LEVELS: usize;
    /// The physical page addresses that an entry can hold.
    const ADDRESS: u64;
    /// Exclusive end of the user range, 64 KiB below the hardware's limit.
    const USER_END: u64;
    const ACCESSED: u64;
    /// Hardware-written bits of a leaf that survive a protection change.
    const ACTIVITY: u64;
    /// Bits that a page walk may set in an entry linking to a table.
    const WALKED: u64;
    /// A committed zero-on-first-access leaf with no physical address.
    const DEMAND_ZERO: u64;
    /// Nonpresent mapped-section placeholder, distinct from private demand-zero.
    const SECTION_PENDING: u64;
    /// Committed private data stored in a paging slot; the slot identity stays
    /// in the address-space owner, never in a hardware-interpreted field.
    const PAGED_OUT: u64 = Self::DEMAND_ZERO | Self::SECTION_PENDING;
    /// Supervisor entries that every user root shares but never owns.
    type Links: Copy + Debug;

    fn link(table: u64) -> u64;
    /// The next table's address, if the entry links one the user may own.
    fn child(entry: u64) -> Result<u64, Error>;
    fn leaf(physical: u64, protection: Protection) -> u64;
    fn decode(entry: u64) -> Option<(u64, Protection)>;
    /// Whether a page holds one of the shared supervisor tables.
    fn owns(links: &Self::Links, physical: u64) -> bool;
    fn valid(links: &Self::Links) -> bool;
    fn overlaps(links: &Self::Links, start: u64, end: u64) -> bool;
    /// Slots and contents of the shared entries in a user root.
    fn supervisor(links: &Self::Links) -> impl Iterator<Item = (usize, u64)>;
}

/// Address bits below the ones that select a slot at this level.
const fn shift<F: Format>(level: usize) -> usize {
    12 + 9 * (F::LEVELS - 1 - level)
}

/// Fixed NT-compatible system facts page. This one read-only OS mapping has a
/// separate API; ordinary mappings never enter its allocation unit.
pub const SYSTEM_DATA: u64 = 0x7ffe0000;
/// The allocation-granularity unit holding [`SYSTEM_DATA`]. NT 10 commits
/// only its first page but refuses every user reservation in the unit.
pub const SYSTEM_DATA_UNIT: u64 = 0x10000;
/// Lowest user address (the first 64 KiB stay unmapped in every profile).
pub const USER_START: u64 = 0x10000;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protection {
    NoAccess,
    Read,
    ReadWrite,
    WriteCopy,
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
    pub const fn win32(self) -> u32 {
        match self {
            Self::NoAccess => 1,
            Self::Read => 2,
            Self::ReadWrite => 4,
            Self::WriteCopy => 8,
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
/// A donated, exclusively owned hardware table PFN. The capability is
/// retained across active roots; no Rust reference to table contents is.
#[derive(Debug)]
pub struct TablePage<T> {
    physical: u64,
    owner: T,
    active: bool,
}
impl<T> TablePage<T> {
    pub fn new(physical: u64, owner: T) -> Self {
        Self {
            physical,
            owner,
            active: false,
        }
    }
    pub fn physical(&self) -> u64 {
        self.physical
    }
    pub fn into_owner(self) -> T {
        self.owner
    }
}
/// Architecture accessors operate only on an inactive root or unpublished
/// table. The physical owner (rather than a long-lived mutable slice)
/// survives CPU page walks, which may change Accessed/Dirty bits.
#[derive(Debug)]
pub struct TableIo<T> {
    pub read: fn(&T, usize) -> u64,
    pub write: fn(&mut T, usize, u64),
    pub zero: fn(&mut T),
    pub empty: fn(&T) -> bool,
}
/// Bounded descriptors, not preallocated table storage. The current
/// runtime admits at most 1024 actual hardware tables in one root.
pub const DYNAMIC_TABLE_LIMIT: usize = 1024;
#[derive(Debug)]
struct Bank<T> {
    pages: [Option<TablePage<T>>; DYNAMIC_TABLE_LIMIT],
    high: usize,
    io: TableIo<T>,
}
impl<T> Bank<T> {
    fn new(io: TableIo<T>) -> Self {
        Self {
            pages: [const { None }; DYNAMIC_TABLE_LIMIT],
            high: 0,
            io,
        }
    }
    fn find(&self, physical: u64, active: bool) -> Option<usize> {
        self.pages[..self.high].iter().position(|p| {
            p.as_ref()
                .is_some_and(|p| p.physical == physical && (!active || p.active))
        })
    }
    fn provide(&mut self, mut page: TablePage<T>) -> Result<(), (Error, TablePage<T>)> {
        if page.physical == 0
            || page.physical & 4095 != 0
            || self.find(page.physical, false).is_some()
        {
            return Err((Error::TableAlias, page));
        }
        let Some(index) = self.pages.iter().position(Option::is_none) else {
            return Err((Error::Storage, page));
        };
        (self.io.zero)(&mut page.owner);
        page.active = false;
        self.pages[index] = Some(page);
        self.high = self.high.max(index + 1);
        Ok(())
    }
    fn activate(&mut self) -> usize {
        let index = self.pages[..self.high]
            .iter()
            .position(|p| p.as_ref().is_some_and(|p| !p.active))
            .expect("preprovisioned table");
        // Both freshly donated and disconnected inactive pages are zero.
        self.pages[index].as_mut().unwrap().active = true;
        index
    }
    fn available(&self) -> usize {
        self.pages[..self.high]
            .iter()
            .flatten()
            .filter(|p| !p.active)
            .count()
    }
    fn physical(&self, index: usize) -> u64 {
        self.pages[index].as_ref().unwrap().physical
    }
    fn read(&self, index: usize, slot: usize) -> u64 {
        (self.io.read)(&self.pages[index].as_ref().unwrap().owner, slot)
    }
    fn write(&mut self, index: usize, slot: usize, value: u64) {
        (self.io.write)(&mut self.pages[index].as_mut().unwrap().owner, slot, value)
    }
    fn empty(&self, index: usize) -> bool {
        (self.io.empty)(&self.pages[index].as_ref().unwrap().owner)
    }
    fn deactivate(&mut self, index: usize) {
        let p = self.pages[index].as_mut().unwrap();
        assert!(p.active && (self.io.empty)(&p.owner));
        p.active = false;
    }
    fn release(&mut self, all: bool, mut release: impl FnMut(T)) {
        for slot in &mut self.pages[..self.high] {
            if slot.as_ref().is_some_and(|p| all || !p.active) {
                release(slot.take().unwrap().into_owner());
            }
        }
        self.high = self.pages[..self.high]
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |i| i + 1);
    }
}
#[derive(Debug)]
enum Storage<'a, T> {
    Fixed(&'a mut [[u64; 512]]),
    Owned(Bank<T>),
    Borrowed(&'a mut Bank<T>),
}
impl<T> Storage<'_, T> {
    fn bank(&self) -> Option<&Bank<T>> {
        match self {
            Self::Fixed(_) => None,
            Self::Owned(b) => Some(b),
            Self::Borrowed(b) => Some(b),
        }
    }
    fn bank_mut(&mut self) -> Option<&mut Bank<T>> {
        match self {
            Self::Fixed(_) => None,
            Self::Owned(b) => Some(b),
            Self::Borrowed(b) => Some(b),
        }
    }
    fn read(&self, table: usize, slot: usize) -> u64 {
        match self {
            Self::Fixed(w) => w[table][slot],
            Self::Owned(b) => b.read(table, slot),
            Self::Borrowed(b) => b.read(table, slot),
        }
    }
    fn write(&mut self, table: usize, slot: usize, value: u64) {
        match self {
            Self::Fixed(w) => w[table][slot] = value,
            Self::Owned(b) => b.write(table, slot, value),
            Self::Borrowed(b) => b.write(table, slot, value),
        }
    }
}
/// Address layout shared by page tables and the executive's reservation owner.
/// Compatibility32 is a restricted bootstrap aperture, not the full NT x86 VA.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UserLayout {
    #[default]
    Native64,
    Compat32,
}
/// Exclusive end of the native user range (NT 10 x64 highest user address
/// 0x7FFFFFFEFFFF; the last 64 KiB below 128 TiB stay unmapped). Processors
/// with three-level tables have 256 GiB instead.
pub const NATIVE64_END: u64 = Native::USER_END;
/// Exclusive end of a 32-bit process without /LARGEADDRESSAWARE (NT 10 WoW64
/// highest user address 0x7FFEFFFF).
pub const COMPAT32_END: u64 = 0x7fff_0000;
impl UserLayout {
    pub const fn start(self) -> u64 {
        USER_START
    }
    pub const fn end(self) -> u64 {
        match self {
            Self::Native64 => NATIVE64_END,
            Self::Compat32 => COMPAT32_END,
        }
    }
    /// Whether the interval lies inside the user range. It may still overlap
    /// the system-owned [`Self::system_reserved`] unit.
    pub fn contains(self, address: u64, bytes: u64) -> bool {
        bytes != 0
            && address >= self.start()
            && address
                .checked_add(bytes)
                .is_some_and(|end| end <= self.end())
    }
    /// System-owned interval inside the user range: the shared facts unit.
    pub const fn system_reserved(self) -> (u64, u64) {
        (SYSTEM_DATA, SYSTEM_DATA + SYSTEM_DATA_UNIT)
    }
    /// Whether an ordinary user mapping or reservation may use the interval.
    pub fn admits(self, address: u64, bytes: u64) -> bool {
        let (start, end) = self.system_reserved();
        self.contains(address, bytes) && (address >= end || address + bytes <= start)
    }
    fn page(self, address: u64) -> bool {
        address & 4095 == 0 && self.admits(address, 4096)
    }
}
#[derive(Debug)]
pub struct TableRoot<T, F: Format> {
    physical: u64,
    table_pages: usize,
    pool_pages: usize,
    kernel: F::Links,
    profile: UserLayout,
    bank: Option<Bank<T>>,
}
impl<T, F: Format> TableRoot<T, F> {
    pub fn physical(&self) -> u64 {
        self.physical
    }
    pub fn table_pages(&self) -> usize {
        self.table_pages
    }
    pub fn layout(&self) -> UserLayout {
        self.profile
    }
    /// Caller retires CPU translation before reborrowing fixed storage.
    pub fn edit<R>(
        &mut self,
        words: &mut [[u64; 512]],
        physical: u64,
        action: impl FnOnce(&mut TableBuilder<'_, T, F>) -> R,
    ) -> Result<R, Error> {
        if self.bank.is_some()
            || physical != self.physical
            || words.len() != self.pool_pages
            || self.table_pages > words.len()
        {
            return Err(Error::ForeignTable);
        }
        let mut builder = TableBuilder {
            storage: Storage::Fixed(words),
            physical,
            used: self.table_pages,
            kernel: self.kernel,
            profile: self.profile,
        };
        builder.validate_boot_links()?;
        let result = action(&mut builder);
        self.table_pages = builder.used;
        Ok(result)
    }
    /// Reborrow physical-table capabilities only after stopping all CPUs.
    /// No mutable table-content reference is retained by the active root.
    pub fn edit_dynamic<R>(
        &mut self,
        action: impl FnOnce(&mut TableBuilder<'_, T, F>) -> R,
    ) -> Result<R, Error> {
        let bank = self.bank.as_mut().ok_or(Error::ForeignTable)?;
        let mut builder = TableBuilder {
            storage: Storage::Borrowed(bank),
            physical: self.physical,
            used: self.table_pages,
            kernel: self.kernel,
            profile: self.profile,
        };
        builder.validate_boot_links()?;
        let result = action(&mut builder);
        self.table_pages = builder.used;
        Ok(result)
    }
    /// The address-space owner has retired every hardware use of this root.
    pub fn release_tables(&mut self, release: impl FnMut(T)) {
        if let Some(bank) = self.bank.as_mut() {
            bank.release(true, release);
        }
        self.table_pages = 0;
    }
}
#[derive(Debug)]
pub struct TableBuilder<'a, T, F: Format> {
    storage: Storage<'a, T>,
    physical: u64,
    used: usize,
    kernel: F::Links,
    profile: UserLayout,
}
impl<'a, F: Format> TableBuilder<'a, (), F> {
    pub fn new(
        words: &'a mut [[u64; 512]],
        physical: u64,
        kernel: F::Links,
    ) -> Result<Self, Error> {
        Self::new_fixed(words, physical, kernel)
    }
    /// Fixed, inactive tables for isolated IA-32e compatibility execution.
    pub fn new_compat32(
        words: &'a mut [[u64; 512]],
        physical: u64,
        kernel: F::Links,
    ) -> Result<Self, Error> {
        Self::new_fixed_profile(words, physical, kernel, UserLayout::Compat32)
    }
}
impl<'a, T, F: Format> TableBuilder<'a, T, F> {
    /// Fixed contiguous storage remains available for the bootstrap/test
    /// profile. The desktop uses independently allocated physical tables.
    pub fn new_fixed(
        words: &'a mut [[u64; 512]],
        physical: u64,
        kernel: F::Links,
    ) -> Result<Self, Error> {
        Self::new_fixed_profile(words, physical, kernel, UserLayout::Native64)
    }
    fn new_fixed_profile(
        words: &'a mut [[u64; 512]],
        physical: u64,
        kernel: F::Links,
        profile: UserLayout,
    ) -> Result<Self, Error> {
        let length = (words.len() as u64)
            .checked_mul(4096)
            .ok_or(Error::Geometry)?;
        let end = physical.checked_add(length).ok_or(Error::Geometry)?;
        if words.len() < 2
            || physical == 0
            || physical & !F::ADDRESS != 0
            || end > F::ADDRESS + 4096
            || !F::valid(&kernel)
            || F::overlaps(&kernel, physical, end)
        {
            return Err(Error::Geometry);
        }
        words.fill([0; 512]);
        words[0][0] = F::link(physical + 4096);
        for (slot, entry) in F::supervisor(&kernel) {
            words[0][slot] = entry;
        }
        Ok(Self {
            storage: Storage::Fixed(words),
            physical,
            used: 2,
            kernel,
            profile,
        })
    }
    pub fn new_dynamic(
        kernel: F::Links,
        io: TableIo<T>,
        pages: [TablePage<T>; 2],
    ) -> Result<Self, (Error, [TablePage<T>; 2])> {
        Self::new_dynamic_for(UserLayout::Native64, kernel, io, pages)
    }
    /// Both profiles use the same owned, growable table bank. The lower half
    /// starts empty apart from the root's permanent first PDPT.
    pub fn new_dynamic_for(
        profile: UserLayout,
        kernel: F::Links,
        io: TableIo<T>,
        pages: [TablePage<T>; 2],
    ) -> Result<Self, (Error, [TablePage<T>; 2])> {
        let root = pages[0].physical;
        let pdpt = pages[1].physical;
        if root == pdpt
            || pages.iter().any(|p| {
                p.physical == 0 || p.physical & !F::ADDRESS != 0 || F::owns(&kernel, p.physical)
            })
            || !F::valid(&kernel)
        {
            return Err((Error::Geometry, pages));
        }
        let mut bank = Bank::new(io);
        for page in pages {
            // Geometry and descriptor slots have already been admitted.
            assert!(bank.provide(page).is_ok());
            bank.activate();
        }
        bank.write(0, 0, F::link(pdpt));
        for (slot, entry) in F::supervisor(&kernel) {
            bank.write(0, slot, entry);
        }
        Ok(Self {
            storage: Storage::Owned(bank),
            physical: root,
            used: 2,
            kernel,
            profile,
        })
    }
    fn address(&self, table: usize) -> u64 {
        self.storage
            .bank()
            .map_or(self.physical + table as u64 * 4096, |b| b.physical(table))
    }
    fn read(&self, table: usize, slot: usize) -> u64 {
        self.storage.read(table, slot)
    }
    fn write(&mut self, table: usize, slot: usize, value: u64) {
        self.storage.write(table, slot, value)
    }
    fn validate_boot_links(&self) -> Result<(), Error> {
        if self.address(0) != self.physical
            || self.read(0, 0) & !F::WALKED != F::link(self.address(1))
            || F::supervisor(&self.kernel)
                .any(|(slot, entry)| self.read(0, slot) & !F::WALKED != entry)
        {
            return Err(Error::ForeignTable);
        }
        Ok(())
    }
    pub fn layout(&self) -> UserLayout {
        self.profile
    }
    pub fn is_dynamic(&self) -> bool {
        self.storage.bank().is_some()
    }
    pub fn available_tables(&self) -> usize {
        match &self.storage {
            Storage::Fixed(w) => w.len() - self.used,
            Storage::Owned(b) => b.available(),
            Storage::Borrowed(b) => b.available(),
        }
    }
    /// Total additional active tables that this root can admit, including
    /// unused donations and descriptors that have not acquired a PFN yet.
    pub fn table_capacity_remaining(&self) -> usize {
        match &self.storage {
            Storage::Fixed(words) => words.len() - self.used,
            _ => DYNAMIC_TABLE_LIMIT - self.used,
        }
    }
    pub fn provide(&mut self, page: TablePage<T>) -> Result<(), (Error, TablePage<T>)> {
        if page.physical & !F::ADDRESS != 0 || F::owns(&self.kernel, page.physical) {
            return Err((Error::TableAlias, page));
        }
        let Some(bank) = self.storage.bank_mut() else {
            return Err((Error::Storage, page));
        };
        bank.provide(page)
    }
    fn activate_table(&mut self) -> usize {
        let index = if let Some(bank) = self.storage.bank_mut() {
            bank.activate()
        } else {
            self.used
        };
        self.used += 1;
        index
    }
    /// Reclaim unused reservations and disconnected empty tables while
    /// the root is stopped. Never free a parent-linked hardware table.
    pub fn release_unused(&mut self, release: impl FnMut(T)) {
        if let Some(bank) = self.storage.bank_mut() {
            bank.release(false, release);
        }
    }
    /// Detached builder rollback; no hardware has ever used this root.
    pub fn discard_tables(&mut self, release: impl FnMut(T)) {
        if let Some(bank) = self.storage.bank_mut() {
            bank.release(true, release);
        }
    }
    #[cfg(test)]
    fn fixed_words(&self) -> &[[u64; 512]] {
        match &self.storage {
            Storage::Fixed(words) => words,
            _ => panic!("fixed test storage"),
        }
    }
    /// Exclusive end of the addresses this root can map.
    fn end(&self) -> u64 {
        self.profile.end().min(F::USER_END)
    }
    fn page(&self, address: u64) -> bool {
        self.profile.page(address) && address < self.end()
    }
    /// Table slots from the root down; the first `F::LEVELS` are used.
    fn indices(&self, virtual_address: u64) -> Result<[usize; 4], Error> {
        // Translation may inspect the shared facts unit; only
        // map_system_data may publish a leaf in it.
        if virtual_address < self.profile.start() {
            return Err(Error::KernelRange);
        }
        if virtual_address >= self.end() {
            return Err(Error::Address);
        }
        let mut indices = [0; 4];
        for (level, index) in indices[..F::LEVELS].iter_mut().enumerate() {
            *index = ((virtual_address >> shift::<F>(level)) & 511) as usize;
        }
        Ok(indices)
    }
    fn child(&self, entry: u64) -> Result<usize, Error> {
        let address = F::child(entry)?;
        if let Some(bank) = self.storage.bank() {
            return bank.find(address, true).ok_or(Error::ForeignTable);
        }
        let offset = address
            .checked_sub(self.physical)
            .ok_or(Error::ForeignTable)?;
        let index = (offset / 4096) as usize;
        if offset & 4095 != 0 || index >= self.used {
            return Err(Error::ForeignTable);
        }
        Ok(index)
    }
    fn validate_frame(&self, physical: u64) -> Result<(), Error> {
        if physical == 0 || physical & !F::ADDRESS != 0 {
            return Err(Error::Address);
        }
        let aliases = match &self.storage {
            Storage::Fixed(w) => {
                (self.physical..self.physical + w.len() as u64 * 4096).contains(&physical)
            }
            _ => self.storage.bank().unwrap().find(physical, false).is_some(),
        };
        if aliases || F::owns(&self.kernel, physical) {
            return Err(Error::TableAlias);
        }
        Ok(())
    }
    pub fn map(
        &mut self,
        virtual_address: u64,
        physical: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        self.validate_frame(physical)?;
        self.map_leaf(virtual_address, F::leaf(physical, protection))
    }
    fn map_leaf(&mut self, virtual_address: u64, value: u64) -> Result<(), Error> {
        if virtual_address < self.profile.start() {
            return Err(Error::KernelRange);
        }
        if !self.page(virtual_address) {
            return Err(Error::Address);
        }
        self.map_leaf_at(virtual_address, value)
    }
    fn map_leaf_at(&mut self, virtual_address: u64, value: u64) -> Result<(), Error> {
        let indices = self.indices(virtual_address)?;
        // Inspect the entire path and its capacity before publishing any links.
        let mut table = 0;
        let mut missing = None;
        for (level, slot) in indices[..F::LEVELS - 1].iter().enumerate() {
            let entry = self.read(table, *slot);
            if entry == 0 {
                missing = Some((table, level));
                break;
            }
            table = self.child(entry)?;
        }
        if let Some((_, level)) = missing {
            if F::LEVELS - 1 - level > self.available_tables() {
                return Err(Error::Storage);
            }
        } else if self.read(table, indices[F::LEVELS - 1]) != 0 {
            return Err(Error::AlreadyMapped);
        }
        if let Some((mut parent, level)) = missing {
            for slot in &indices[level..F::LEVELS - 1] {
                let next = self.activate_table();
                self.write(parent, *slot, F::link(self.address(next)));
                parent = next;
            }
            table = parent;
        }
        self.write(table, indices[F::LEVELS - 1], value);
        Ok(())
    }
    /// Preflight a contiguous reservation's intermediate tables. Missing
    /// prefixes are counted once, even when many pages share the same table.
    pub fn required_tables(&self, start: u64, end: u64) -> Result<usize, Error> {
        if start < self.profile.start()
            || start >= end
            || end > self.end()
            || start & 4095 != 0
            || end & 4095 != 0
        {
            return Err(Error::Address);
        }
        let mut last = [u64::MAX; 3];
        let mut needed = 0usize;
        for prefix in (start >> 21)..=((end - 1) >> 21) {
            // The first 2 MiB prefix may begin below the user floor; any
            // address inside it selects the same tables.
            let address = (prefix << 21).max(start);
            let indices = self.indices(address)?;
            let mut table = 0;
            for (level, slot) in indices[..F::LEVELS - 1].iter().enumerate() {
                let entry = self.read(table, *slot);
                if entry == 0 {
                    for missing in level..F::LEVELS - 1 {
                        let prefix = address >> shift::<F>(missing);
                        if last[missing] != prefix {
                            last[missing] = prefix;
                            needed += 1;
                        }
                    }
                    break;
                }
                table = self.child(entry)?;
            }
        }
        Ok(needed)
    }
    pub fn check_table_capacity(&self, start: u64, end: u64) -> Result<(), Error> {
        if self.required_tables(start, end)? > self.available_tables() {
            return Err(Error::Storage);
        }
        Ok(())
    }
    fn reclaim_path(&mut self, address: u64) {
        if self.storage.bank().is_none() {
            return;
        }
        let indices = self.indices(address).expect("validated user address");
        let mut path = [0usize; 4];
        for level in 0..F::LEVELS - 1 {
            path[level + 1] = self
                .child(self.read(path[level], indices[level]))
                .expect("validated leaf path");
        }
        for level in (1..F::LEVELS).rev() {
            let child = path[level];
            // The root and its first child are permanent until retirement.
            // Other tables survive any nonzero leaf, including software-only
            // pending/no-access entries.
            if child <= 1 || !self.storage.bank().unwrap().empty(child) {
                break;
            }
            self.write(path[level - 1], indices[level - 1], 0);
            self.storage.bank_mut().unwrap().deactivate(child);
            self.used -= 1;
        }
    }
    fn leaf_index(&self, address: u64) -> Result<(usize, usize), Error> {
        let indices = self.indices(address)?;
        let mut table = 0;
        for slot in &indices[..F::LEVELS - 1] {
            table = self.child(self.read(table, *slot))?;
        }
        Ok((table, indices[F::LEVELS - 1]))
    }
    pub fn vacant(&self, address: u64) -> Result<bool, Error> {
        match self.leaf_index(address) {
            Ok((table, slot)) => Ok(self.read(table, slot) == 0),
            Err(Error::Absent) => Ok(true),
            Err(error) => Err(error),
        }
    }
    pub fn reserve_demand(&mut self, address: u64) -> Result<(), Error> {
        self.map_leaf(address, F::DEMAND_ZERO)
    }
    pub fn is_demand(&self, address: u64) -> bool {
        self.leaf_index(address)
            .is_ok_and(|(table, slot)| self.read(table, slot) == F::DEMAND_ZERO)
    }
    pub fn materialize(
        &mut self,
        address: u64,
        physical: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        self.validate_frame(physical)?;
        if !self.page(address) {
            return Err(Error::Address);
        }
        let (table, slot) = self.leaf_index(address)?;
        if self.read(table, slot) != F::DEMAND_ZERO {
            return Err(Error::Absent);
        }
        self.write(table, slot, F::leaf(physical, protection));
        Ok(())
    }
    pub fn clear_demand(&mut self, address: u64) -> Result<(), Error> {
        if !self.page(address) {
            return Err(Error::Address);
        }
        let (table, slot) = self.leaf_index(address)?;
        if self.read(table, slot) != F::DEMAND_ZERO {
            return Err(Error::Absent);
        }
        self.write(table, slot, 0);
        self.reclaim_path(address);
        Ok(())
    }
    pub fn is_paged_out(&self, address: u64) -> bool {
        self.leaf_index(address)
            .is_ok_and(|(table, slot)| self.read(table, slot) == F::PAGED_OUT)
    }
    /// Discard a validated private leaf without releasing its page-table path.
    /// A nonresident page must still have its paging-file marker.
    pub fn reset_private(
        &mut self,
        address: u64,
        expected: Option<u64>,
        protection: Protection,
    ) -> Result<(), Error> {
        if !self.page(address) || protection == Protection::WriteCopy {
            return Err(Error::Address);
        }
        let (table, slot) = self.leaf_index(address)?;
        if let Some(physical) = expected {
            let old = self.translate(address)?;
            if old.physical != physical || old.protection != protection {
                return Err(Error::AlreadyMapped);
            }
        } else if self.read(table, slot) != F::PAGED_OUT {
            return Err(Error::Absent);
        }
        self.write(table, slot, F::DEMAND_ZERO);
        Ok(())
    }
    pub fn page_out_private(
        &mut self,
        address: u64,
        expected: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        if !self.page(address) || protection == Protection::WriteCopy {
            return Err(Error::Address);
        }
        let old = self.translate(address)?;
        if old.physical != expected || old.protection != protection {
            return Err(Error::AlreadyMapped);
        }
        let (table, slot) = self.leaf_index(address)?;
        self.write(table, slot, F::PAGED_OUT);
        Ok(())
    }
    pub fn page_in_private(
        &mut self,
        address: u64,
        physical: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        self.validate_frame(physical)?;
        if !self.page(address) || protection == Protection::WriteCopy {
            return Err(Error::Address);
        }
        let (table, slot) = self.leaf_index(address)?;
        if self.read(table, slot) != F::PAGED_OUT {
            return Err(Error::Absent);
        }
        self.write(table, slot, F::leaf(physical, protection));
        Ok(())
    }
    pub fn clear_paged_out(&mut self, address: u64) -> Result<(), Error> {
        if !self.page(address) {
            return Err(Error::Address);
        }
        let (table, slot) = self.leaf_index(address)?;
        if self.read(table, slot) != F::PAGED_OUT {
            return Err(Error::Absent);
        }
        self.write(table, slot, 0);
        self.reclaim_path(address);
        Ok(())
    }
    pub fn reserve_section(&mut self, address: u64) -> Result<(), Error> {
        self.map_leaf(address, F::SECTION_PENDING)
    }
    pub fn is_section_pending(&self, address: u64) -> bool {
        self.leaf_index(address)
            .is_ok_and(|(table, slot)| self.read(table, slot) == F::SECTION_PENDING)
    }
    pub fn attach_section(
        &mut self,
        address: u64,
        physical: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        self.validate_frame(physical)?;
        if !self.page(address) {
            return Err(Error::Address);
        }
        let (table, slot) = self.leaf_index(address)?;
        if self.read(table, slot) != F::SECTION_PENDING {
            return Err(Error::Absent);
        }
        self.write(table, slot, F::leaf(physical, protection));
        Ok(())
    }
    /// Remove a retained section alias without discarding its committed
    /// virtual slot. The caller has stopped all users and validated ownership.
    pub fn detach_section(
        &mut self,
        address: u64,
        expected: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        if !self.page(address) {
            return Err(Error::Address);
        }
        if !matches!(
            protection,
            Protection::Read | Protection::ReadWrite | Protection::WriteCopy
        ) {
            return Err(Error::Absent);
        }
        self.detach_managed(address, expected, protection)
    }
    /// Detach a reconstructible read-only image leaf, preserving its
    /// virtual slot. The stopped-root image owner has established provenance.
    pub fn detach_image(
        &mut self,
        address: u64,
        expected: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        if !self.page(address) {
            return Err(Error::Address);
        }
        if !matches!(protection, Protection::Read | Protection::ExecuteRead) {
            return Err(Error::Absent);
        }
        self.detach_managed(address, expected, protection)
    }
    fn detach_managed(
        &mut self,
        address: u64,
        expected: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        let old = self.translate(address)?;
        if old.physical != expected || old.protection != protection {
            return Err(Error::AlreadyMapped);
        }
        let (table, slot) = self.leaf_index(address)?;
        self.write(table, slot, F::SECTION_PENDING);
        Ok(())
    }
    /// Detach a clean COW initializer, restoring the private-demand marker.
    /// The address-space owner retains the charge and verifies provenance.
    pub fn detach_image_copy(&mut self, address: u64, expected: u64) -> Result<(), Error> {
        if !self.page(address) {
            return Err(Error::Address);
        }
        let old = self.translate(address)?;
        if old.physical != expected || old.protection != Protection::WriteCopy {
            return Err(Error::AlreadyMapped);
        }
        let (table, slot) = self.leaf_index(address)?;
        self.write(table, slot, F::DEMAND_ZERO);
        Ok(())
    }
    pub fn sample_image_accessed(
        &mut self,
        address: u64,
        expected: u64,
        protection: Protection,
    ) -> Result<bool, Error> {
        if !self.page(address) {
            return Err(Error::Address);
        }
        if !matches!(
            protection,
            Protection::Read | Protection::ExecuteRead | Protection::WriteCopy
        ) {
            return Err(Error::Absent);
        }
        self.sample_accessed(address, expected, protection)
    }
    /// Sample a shared leaf in an inactive root. The caller retires all
    /// translations before editing, so a subsequent access sets A again.
    /// Preserve D, permissions and the physical address.
    pub fn sample_section_accessed(
        &mut self,
        address: u64,
        expected: u64,
        protection: Protection,
    ) -> Result<bool, Error> {
        if !self.page(address) {
            return Err(Error::Address);
        }
        if !matches!(
            protection,
            Protection::Read | Protection::ReadWrite | Protection::WriteCopy
        ) {
            return Err(Error::Absent);
        }
        self.sample_accessed(address, expected, protection)
    }
    /// Same stopped-root sampling for private pageable leaves, including
    /// a committed no-access leaf (which has no hardware access activity).
    pub fn sample_private_accessed(
        &mut self,
        address: u64,
        expected: u64,
        protection: Protection,
    ) -> Result<bool, Error> {
        if !self.page(address) || protection == Protection::WriteCopy {
            return Err(Error::Address);
        }
        self.sample_accessed(address, expected, protection)
    }
    fn sample_accessed(
        &mut self,
        address: u64,
        expected: u64,
        protection: Protection,
    ) -> Result<bool, Error> {
        let old = self.translate(address)?;
        if old.physical != expected || old.protection != protection {
            return Err(Error::AlreadyMapped);
        }
        let (table, slot) = self.leaf_index(address)?;
        let entry = self.read(table, slot);
        let accessed = entry & F::ACCESSED != 0;
        self.write(table, slot, entry & !F::ACCESSED);
        Ok(accessed)
    }
    /// Set the accessed bit that sampling cleared, for a processor that
    /// faults instead of setting it. Return whether the page needed this.
    /// Processors that run with this root may set the same bit meanwhile.
    pub fn restore_accessed(&mut self, address: u64) -> Result<bool, Error> {
        if !self.translate(address)?.protection.readable() {
            return Ok(false);
        }
        let (table, slot) = self.leaf_index(address)?;
        let entry = self.read(table, slot);
        if entry & F::ACCESSED != 0 {
            return Ok(false);
        }
        self.write(table, slot, entry | F::ACCESSED);
        Ok(true)
    }
    pub fn clear_section(&mut self, address: u64) -> Result<(), Error> {
        if !self.page(address) {
            return Err(Error::Address);
        }
        let (table, slot) = self.leaf_index(address)?;
        if self.read(table, slot) != F::SECTION_PENDING {
            return Err(Error::Absent);
        }
        self.write(table, slot, 0);
        self.reclaim_path(address);
        Ok(())
    }
    /// Map the read-only facts page, the one leaf in the system-owned unit.
    pub fn map_system_data(&mut self, physical: u64) -> Result<(), Error> {
        self.validate_frame(physical)?;
        self.map_leaf_at(SYSTEM_DATA, F::leaf(physical, Protection::Read))
    }
    pub fn translate(&self, virtual_address: u64) -> Result<Translation, Error> {
        let indices = self.indices(virtual_address)?;
        let mut table = 0;
        for slot in &indices[..F::LEVELS - 1] {
            table = self.child(self.read(table, *slot))?;
        }
        let entry = self.read(table, indices[F::LEVELS - 1]);
        let (frame, protection) = F::decode(entry).ok_or(Error::Absent)?;
        Ok(Translation {
            physical: frame + (virtual_address & 4095),
            protection,
        })
    }
    /// Replace a checked read-only COW alias with its newly owned private
    /// frame. The caller has retired all CPUs and retains both capabilities;
    /// failures leave the original leaf untouched.
    pub fn privatize(&mut self, address: u64, expected: u64, physical: u64) -> Result<(), Error> {
        self.replace_frame(address, expected, physical, Protection::WriteCopy, Protection::ReadWrite)
    }

    /// Detach an immutable image loan without publishing writable access.
    pub fn replace_image(
        &mut self,
        address: u64,
        expected: u64,
        physical: u64,
        protection: Protection,
    ) -> Result<(), Error> {
        if protection.writable() || protection == Protection::WriteCopy {
            return Err(Error::Address);
        }
        self.replace_frame(address, expected, physical, protection, protection)
    }

    fn replace_frame(
        &mut self,
        address: u64,
        expected: u64,
        physical: u64,
        before: Protection,
        after: Protection,
    ) -> Result<(), Error> {
        self.validate_frame(physical)?;
        if !self.page(address) || physical == expected {
            return Err(Error::Address);
        }
        let old = self.translate(address)?;
        if old.physical != expected || old.protection != before {
            return Err(Error::AlreadyMapped);
        }
        let (table, slot) = self.leaf_index(address)?;
        self.write(table, slot, F::leaf(physical, after));
        Ok(())
    }

    /// Replace only the permissions of a retained leaf in an inactive root.
    pub fn protect(
        &mut self,
        virtual_address: u64,
        protection: Protection,
    ) -> Result<Protection, Error> {
        if virtual_address < self.profile.start() {
            return Err(Error::KernelRange);
        }
        if !self.page(virtual_address) {
            return Err(Error::Address);
        }
        let old = self.translate(virtual_address)?;
        let indices = self.indices(virtual_address)?;
        let mut table = 0;
        for slot in &indices[..F::LEVELS - 1] {
            table = self.child(self.read(table, *slot))?;
        }
        // Retain the PFN and hardware accessed/dirty information.
        let leaf = self.read(table, indices[F::LEVELS - 1]);
        self.write(
            table,
            indices[F::LEVELS - 1],
            F::leaf(old.physical, protection) | (leaf & F::ACTIVITY),
        );
        Ok(old.protection)
    }
    pub fn unmap(&mut self, virtual_address: u64) -> Result<Translation, Error> {
        if virtual_address < self.profile.start() {
            return Err(Error::KernelRange);
        }
        if !self.page(virtual_address) {
            return Err(Error::Address);
        }
        let translated = self.translate(virtual_address)?;
        let indices = self.indices(virtual_address)?;
        let mut table = 0;
        for slot in &indices[..F::LEVELS - 1] {
            table = self.child(self.read(table, *slot))?;
        }
        self.write(table, indices[F::LEVELS - 1], 0);
        self.reclaim_path(virtual_address);
        Ok(translated)
    }
    pub fn seal(self) -> TableRoot<T, F> {
        let (pool_pages, bank) = match self.storage {
            Storage::Fixed(w) => (w.len(), None),
            Storage::Owned(b) => (0, Some(b)),
            Storage::Borrowed(_) => unreachable!("cannot seal an editor"),
        };
        TableRoot {
            physical: self.physical,
            table_pages: self.used,
            pool_pages,
            kernel: self.kernel,
            profile: self.profile,
            bank,
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn user_roots_own_the_lower_half_and_link_only_shared_kernel_slots() {
        use super::*;
        let mut words = [[0; 512]; 8];
        let mut tables = Builder::new_compat32(&mut words, 0x800000, KERNEL).unwrap();
        // The process owns PML4[0] and its PDPT; nothing supervisor is inherited.
        let root = tables.fixed_words()[0];
        assert_eq!(root[0], 0x801007);
        assert!(tables.fixed_words()[1].iter().all(|&entry| entry == 0));
        // Only the image slot is executable; window and MMIO keep NX.
        assert_eq!(
            [root[256], root[509], root[511]],
            [0x204003 | NX, 0x205003 | NX, 0x206003]
        );
        assert!(
            (1..512)
                .filter(|slot| !KERNEL_SLOTS.contains(slot))
                .all(|slot| root[slot] == 0)
        );
        assert_eq!(
            tables.required_tables(USER_START, USER_START + 4096),
            Ok(2)
        );
        assert_eq!(
            tables.map(USER_START - 4096, 0x900000, Protection::Read),
            Err(Error::KernelRange)
        );
        assert_eq!(
            tables.map(COMPAT32_END, 0x900000, Protection::Read),
            Err(Error::Address)
        );
        assert_eq!(
            tables.map(USER_START, 0x800000, Protection::Read),
            Err(Error::TableAlias)
        );
        // Typical PE32 bases are ordinary user memory in a compatibility root.
        tables
            .map(0x400000, 0x900000, Protection::ExecuteRead)
            .unwrap();
        tables
            .map(SYSTEM_DATA - 4096, 0x901000, Protection::ReadWrite)
            .unwrap();
        assert_eq!(tables.translate(0x401000), Err(Error::Absent));
        let mut root = tables.seal();
        root.edit(&mut words, 0x800000, |t| {
            assert_eq!(
                t.translate(0x400007),
                Ok(Translation {
                    physical: 0x900007,
                    protection: Protection::ExecuteRead,
                })
            );
            assert_eq!(
                t.protect(0x400000, Protection::Read),
                Ok(Protection::ExecuteRead)
            );
            assert_eq!(t.unmap(SYSTEM_DATA - 4096).unwrap().physical, 0x901000);
            assert_eq!(t.translate(SYSTEM_DATA - 4096), Err(Error::Absent));
        })
        .unwrap();
        let mut native = Builder::new(&mut words, 0x800000, KERNEL).unwrap();
        native.map(0x400000, 0x900000, Protection::Read).unwrap();
        native
            .map(NATIVE64_END - 4096, 0x901000, Protection::Read)
            .unwrap();
        assert_eq!(
            native.map(NATIVE64_END, 0x902000, Protection::Read),
            Err(Error::Address)
        );
    }

    #[test]
    fn sparse_tables_grow_beyond_old_pool_and_reclaim_empty_paths() {
        extern crate std;
        use std::boxed::Box;
        type Page = Box<[u64; 512]>;
        fn page(physical: u64) -> TablePage<Page> {
            TablePage::new(physical, Box::new([0xdeadbeef; 512]))
        }
        let io = TableIo {
            read: |p: &Page, i| p[i],
            write: |p: &mut Page, i, v| p[i] = v,
            zero: |p: &mut Page| p.fill(0),
            empty: |p: &Page| p.iter().all(|&v| v == 0),
        };
        let mut tables =
            Builder::new_dynamic(KERNEL, io, [page(0x100000), page(0x160000)]).unwrap();
        // The system-data leaf's ordinary user tables survive every
        // unrelated user table reclamation.
        tables.provide(page(0x110000)).unwrap();
        tables.provide(page(0x180000)).unwrap();
        tables.map_system_data(0x900000).unwrap();
        let base = 0x1000000000u64;
        let count = 80usize;
        let end = base + (count as u64 - 1) * 0x200000 + 4096;
        let needed = tables.required_tables(base, end).unwrap();
        assert_eq!(needed, count + 1);
        assert_eq!(tables.reserve_demand(base), Err(Error::Storage));
        assert_eq!(tables.used, 4);
        for i in 0..needed {
            tables.provide(page(0x1000000 + i as u64 * 0x3000)).unwrap();
        }
        for i in 0..count {
            tables.reserve_demand(base + i as u64 * 0x200000).unwrap();
        }
        assert!(tables.used > 64);
        assert_eq!(
            tables.map(base + 4096, 0x100000, Protection::Read),
            Err(Error::TableAlias)
        );
        tables
            .map(base + 4096, 0xa00000, Protection::NoAccess)
            .unwrap();
        let mut root = tables.seal();
        let mut released = 0;
        root.edit_dynamic(|t| {
            t.clear_demand(base).unwrap();
            // A nonpresent no-access leaf is still a live owned leaf.
            assert_eq!(
                t.translate(base + 4096).unwrap().protection,
                Protection::NoAccess
            );
            assert!(t.vacant(base).unwrap());
            for i in 1..count {
                let address = base + i as u64 * 0x200000;
                t.clear_demand(address).unwrap();
                assert!(t.vacant(address).unwrap());
            }
            assert_eq!(t.used, 6);
            t.unmap(base + 4096).unwrap();
            assert_eq!(t.used, 4);
            t.release_unused(|_| released += 1);
            assert_eq!(t.translate(SYSTEM_DATA + 19).unwrap().physical, 0x900013);
        })
        .unwrap();
        assert_eq!(root.table_pages(), 4);
        assert_eq!(released, needed);
        // Move into a different PML4 branch, then reclaim all its parents.
        root.edit_dynamic(|t| {
            let address = 0x10000000000u64;
            assert_eq!(t.required_tables(address, address + 4096), Ok(3));
            for i in 0..3 {
                t.provide(page(0x2000000 + i * 0x5000)).unwrap();
            }
            t.reserve_section(address).unwrap();
            assert!(t.is_section_pending(address));
            t.clear_section(address).unwrap();
            t.release_unused(|_| released += 1);
            assert_eq!(t.used, 4);
        })
        .unwrap();
        assert_eq!(released, needed + 3);
        root.release_tables(|_| released += 1);
        assert_eq!(released, needed + 7);
    }
    #[test]
    fn section_placeholders_are_distinct_and_attach_only_to_admitted_leaves() {
        use super::*;
        let mut words = [[0; 512]; 8];
        let mut tables = Builder::new(
            &mut words,
            0x800000,
            KERNEL,
        )
        .unwrap();
        let a = 0x140000000;
        tables.reserve_section(a).unwrap();
        tables.reserve_demand(a + 4096).unwrap();
        assert!(tables.is_section_pending(a));
        assert!(!tables.is_demand(a));
        assert_eq!(tables.translate(a), Err(Error::Absent));
        assert!(!tables.vacant(a).unwrap());
        assert!(tables.materialize(a, 0x900000, Protection::Read).is_err());
        assert!(
            tables
                .attach_section(a + 4096, 0x900000, Protection::Read)
                .is_err()
        );
        tables
            .attach_section(a, 0x900000, Protection::WriteCopy)
            .unwrap();
        assert_eq!(
            tables.translate(a).unwrap().protection,
            Protection::WriteCopy
        );
        assert!(tables.clear_section(a).is_err());
        let (table, slot) = tables.leaf_index(a).unwrap();
        let original = tables.read(table, slot) | (1 << 6);
        tables.write(table, slot, original | ACCESSED);
        assert!(
            tables
                .sample_section_accessed(a, 0x901000, Protection::WriteCopy)
                .is_err()
        );
        assert_eq!(tables.read(table, slot), original | ACCESSED);
        assert!(
            tables
                .sample_section_accessed(a, 0x900000, Protection::WriteCopy)
                .unwrap()
        );
        assert_eq!(tables.read(table, slot), original);
        assert!(
            !tables
                .sample_section_accessed(a, 0x900000, Protection::WriteCopy)
                .unwrap()
        );
        assert!(
            tables
                .sample_section_accessed(a + 4096, 0x900000, Protection::Read)
                .is_err()
        );
        assert!(
            tables
                .detach_section(a, 0x901000, Protection::WriteCopy)
                .is_err()
        );
        assert!(
            tables
                .detach_section(a, 0x900000, Protection::Read)
                .is_err()
        );
        assert_eq!(tables.translate(a).unwrap().physical, 0x900000);
        tables
            .detach_section(a, 0x900000, Protection::WriteCopy)
            .unwrap();
        assert!(tables.is_section_pending(a));
        assert!(
            tables
                .detach_section(a, 0x900000, Protection::WriteCopy)
                .is_err()
        );
        tables
            .attach_section(a, 0x901000, Protection::WriteCopy)
            .unwrap();
        assert_eq!(tables.unmap(a).unwrap().physical, 0x901000);
        tables.reserve_section(a).unwrap();
        tables.clear_section(a).unwrap();
        assert!(tables.vacant(a).unwrap());
        assert!(tables.is_demand(a + 4096));
    }

    #[test]
    fn image_leaf_second_chance_preserves_protection_and_checks_frame_identity() {
        let mut words = [[0; 512]; 8];
        let mut tables = Builder::new(
            &mut words,
            0x800000,
            KERNEL,
        )
        .unwrap();
        let base = 0x140000000;
        let pfn = 0x900000;
        tables.reserve_section(base).unwrap();
        tables
            .attach_section(base, pfn, Protection::ExecuteRead)
            .unwrap();
        let (table, slot) = tables.leaf_index(base).unwrap();
        let original = tables.read(table, slot);
        tables.write(table, slot, original | ACCESSED);
        assert!(
            tables
                .sample_image_accessed(base, pfn + 4096, Protection::ExecuteRead)
                .is_err()
        );
        assert_eq!(tables.read(table, slot), original | ACCESSED);
        assert!(
            tables
                .sample_image_accessed(base, pfn, Protection::ExecuteRead)
                .unwrap()
        );
        assert_eq!(tables.read(table, slot), original);
        assert!(
            !tables
                .sample_image_accessed(base, pfn, Protection::ExecuteRead)
                .unwrap()
        );
        assert!(tables.detach_image(base, pfn, Protection::Read).is_err());
        assert!(
            tables
                .detach_image(base, pfn + 4096, Protection::ExecuteRead)
                .is_err()
        );
        tables
            .detach_image(base, pfn, Protection::ExecuteRead)
            .unwrap();
        assert!(tables.is_section_pending(base));
        assert!(!tables.vacant(base).unwrap());
        tables
            .attach_section(base, pfn + 4096, Protection::ExecuteRead)
            .unwrap();
        let translation = tables.translate(base).unwrap();
        assert_eq!(translation.physical, pfn + 4096);
        assert_eq!(translation.protection, Protection::ExecuteRead);
        tables.map(base + 4096, pfn, Protection::ReadWrite).unwrap();
        assert!(
            tables
                .detach_image(base + 4096, pfn, Protection::ReadWrite)
                .is_err()
        );
    }
    #[test]
    fn copy_on_write_leaf_replacement_checks_identity_and_does_not_alias_demand() {
        use super::*;
        let mut words = [[0; 512]; 8];
        let mut tables = Builder::new(
            &mut words,
            0x800000,
            KERNEL,
        )
        .unwrap();
        let address = 0x140000000;
        tables
            .map(address, 0x900000, Protection::WriteCopy)
            .unwrap();
        assert!(!tables.is_demand(address));
        assert_eq!(
            tables.translate(address).unwrap().protection,
            Protection::WriteCopy
        );
        assert!(tables.detach_image_copy(address, 0x901000).is_err());
        assert_eq!(tables.translate(address).unwrap().physical, 0x900000);
        tables.detach_image_copy(address, 0x900000).unwrap();
        assert!(tables.is_demand(address));
        assert!(!tables.is_section_pending(address));
        tables
            .materialize(address, 0x900000, Protection::WriteCopy)
            .unwrap();
        assert!(tables.privatize(address, 0x901000, 0x902000).is_err());
        assert_eq!(tables.translate(address).unwrap().physical, 0x900000);
        assert!(tables.privatize(address, 0x900000, 0x900000).is_err());
        tables.privatize(address, 0x900000, 0x902000).unwrap();
        assert_eq!(
            tables.translate(address).unwrap(),
            Translation {
                physical: 0x902000,
                protection: Protection::ReadWrite
            }
        );
        assert!(tables.privatize(address, 0x902000, 0x903000).is_err());
        assert!(tables.detach_image_copy(address, 0x902000).is_err());
        assert_eq!(tables.unmap(address).unwrap().physical, 0x902000);
    }

    #[test]
    fn protection_replaces_leaf_bits_without_losing_frame_or_exposing_system_data() {
        use super::*;
        let mut words = [[0; 512]; 8];
        let mut tables = Builder::new(
            &mut words,
            0x800000,
            KERNEL,
        )
        .unwrap();
        let address = 0x140000000;
        let frame = 0x900000;
        tables.map(address, frame, Protection::ReadWrite).unwrap();
        let index = tables.indices(address).unwrap();
        let mut table = 0;
        for slot in &index[..3] {
            table = tables.child(tables.read(table, *slot)).unwrap();
        }
        for (protection, present, write, nx) in [
            (Protection::NoAccess, false, false, true),
            (Protection::Read, true, false, true),
            (Protection::WriteCopy, true, false, true),
            (Protection::Execute, true, false, false),
            (Protection::ExecuteRead, true, false, false),
            (Protection::ExecuteReadWrite, true, true, false),
            (Protection::ReadWrite, true, true, true),
        ] {
            tables.protect(address, protection).unwrap();
            let leaf = tables.read(table, index[3]);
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
            Err(Error::Address)
        );
    }

    #[test]
    fn system_data_is_one_readonly_nx_leaf_in_a_system_owned_unit() {
        use super::*;
        for layout in [UserLayout::Native64, UserLayout::Compat32] {
            let mut words = [[0; 512]; 8];
            let mut builder =
                Builder::<()>::new_fixed_profile(&mut words, 0x800000, KERNEL, layout).unwrap();
            builder.map_system_data(0x900000).unwrap();
            assert_eq!(
                builder.translate(SYSTEM_DATA + 0x2c8).unwrap(),
                Translation {
                    physical: 0x9002c8,
                    protection: Protection::Read
                }
            );
            let (table, slot) = builder.leaf_index(SYSTEM_DATA).unwrap();
            assert_eq!(builder.read(table, slot), 0x900000 | PRESENT | USER | NX);
            // Ordinary mappings, protection changes and unmapping never
            // enter the unit; only the facts page API publishes there.
            for address in [SYSTEM_DATA, SYSTEM_DATA + 4096, SYSTEM_DATA + SYSTEM_DATA_UNIT - 4096] {
                assert_eq!(
                    builder.map(address, 0x901000, Protection::ReadWrite),
                    Err(Error::Address)
                );
            }
            assert_eq!(
                builder.protect(SYSTEM_DATA, Protection::ReadWrite),
                Err(Error::Address)
            );
            assert_eq!(builder.unmap(SYSTEM_DATA), Err(Error::Address));
            assert_eq!(builder.map_system_data(0x901000), Err(Error::AlreadyMapped));
            // The neighbouring allocation units remain ordinary user memory.
            builder
                .map(SYSTEM_DATA - 4096, 0x901000, Protection::ReadWrite)
                .unwrap();
            let above = builder.map(SYSTEM_DATA + SYSTEM_DATA_UNIT, 0x902000, Protection::Read);
            match layout {
                UserLayout::Native64 => assert_eq!(above, Ok(())),
                UserLayout::Compat32 => assert_eq!(above, Err(Error::Address)),
            }
        }
    }
    #[test]
    fn system_data_capacity_and_aliases_fail_before_publishing_tables() {
        use super::*;
        let mut words = [[0; 512]; 3];
        let mut builder = Builder::new(&mut words, 0x800000, KERNEL).unwrap();
        let before = builder.fixed_words().to_vec();
        assert_eq!(builder.map_system_data(0x900000), Err(Error::Storage));
        assert_eq!(builder.map_system_data(0x801000), Err(Error::TableAlias));
        assert_eq!(builder.map_system_data(0x205000), Err(Error::TableAlias));
        assert_eq!(builder.fixed_words(), &before[..]);
        assert_eq!(builder.used, 2);
    }
    use super::{
        amd64::{ACCESSED, ADDRESS, NX, PRESENT, USER},
        *,
    };
    const KERNEL: KernelLinks = KernelLinks {
        upper: [0x204000, 0x205000, 0x206000],
    };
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
            tables.map(USER_START - 4096, 0x900000, Protection::Read),
            Err(Error::KernelRange)
        );
        assert_eq!(
            tables.map(0x140002000, 0x100000, Protection::ReadWrite),
            Err(Error::TableAlias)
        );
        let root = tables.seal();
        assert_eq!(root.physical(), 0x100000);
        assert_eq!(root.table_pages(), 4);
        // Shared supervisor slots never grant user access.
        assert!(KERNEL_SLOTS.iter().all(|&slot| storage[0][slot] & USER == 0));
    }
    #[test]
    fn insufficient_capacity_changes_neither_words_nor_frontier() {
        let mut storage = [[0; 512]; 3];
        let mut tables = Builder::new(&mut storage, 0x100000, KERNEL).unwrap();
        let mut before = [[0; 512]; 3];
        before.copy_from_slice(tables.fixed_words());
        assert_eq!(
            tables.map(0x140000000, 0x800000, Protection::Read),
            Err(Error::Storage)
        );
        assert_eq!(*tables.fixed_words(), before);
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
