//! Kernel-only virtually contiguous snapshots. This aperture is installed
//! only in boot_root, not in process roots. The sole stopped BSP may borrow
//! it; AP mailbox work and device DMA never receive aperture addresses.
use super::{
    physical::{self, Physical},
    smp,
};
use deados_kernel::memory::{
    FRAMES_PER_LIST_PAGE, Frame, FrameList, FrameListPage, ListAllocation, PageInitializer,
    PhysicalMemory, SpaceError,
};

const PAGE: usize = 4096;
pub(crate) const ENTRIES: usize = 512;
const ROOT_INDEX: usize = 510;
const BASE: u64 = 0xffff_ff00_0000_0000;
const SLOT_BYTES: u64 = 1 << 30;
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;
const PRESENT: u64 = 1;
const WRITE: u64 = 2;
const NX: u64 = 1 << 63;
// Supervisor-only, non-global, non-executable mappings at every level.
const TABLE_FLAGS: u64 = PRESENT | WRITE | NX;
const _: () = assert!((BASE >> 39) & 511 == ROOT_INDEX as u64);

fn stopped_root() -> u64 {
    let root = physical::boot_root();
    assert_eq!(smp::current_slot(), 0, "snapshot BSP ownership");
    assert!(
        !smp::user_roots_live(),
        "snapshot edit with active user roots"
    );
    assert_eq!(physical::current_root(), root, "snapshot kernel root");
    root
}
fn check_frame(address: u64) {
    assert!(address >= 0x100000 && address & 4095 == 0 && address <= deados_kernel::memory::MANAGED_BYTES - 4096);
}
fn table_read(address: u64, index: usize) -> u64 {
    check_frame(address);
    assert!(index < ENTRIES);
    // SAFETY: the snapshot owner provides the physical address of a retained
    // table (or boot_root), and the exclusive dispatcher owns its software
    // writes. Volatile loads also preserve hardware A/D updates.
    unsafe { physical::window::<u64>(address).add(index).read_volatile() }
}
fn table_write(address: u64, index: usize, value: u64) {
    check_frame(address);
    assert!(index < ENTRIES);
    unsafe { physical::window::<u64>(address).add(index).write_volatile(value) }
}
fn metadata(owner: Frame) -> Result<ListAllocation, (SpaceError, Frame)> {
    let address = owner.address();
    check_frame(address);
    // SAFETY: the fresh frame owns one initialized metadata page and no
    // other mapping or typed borrow can access this exclusive storage.
    let page = unsafe {
        let p = physical::window::<FrameListPage>(address);
        p.write(FrameListPage::new());
        &mut *p
    };
    Ok(ListAllocation::new(owner, page))
}
fn zero_frame(address: u64) -> Result<(), SpaceError> {
    Physical.initialize(address, &[])
}
fn flush(root: u64) {
    // The only aperture reader is the stopped BSP. CR4.PCIDE is disabled
    // by the boot profile; all aperture entries are non-global. Reload
    // CR3 after publication, write-protection, and before freeing any
    // detached data or table frame. APs never cache these translations.
    unsafe { physical::activate(root) };
}

struct Mapping {
    slot: usize,
    length: usize,
    directory: u64,
    owners: FrameList,
    physical_runs: usize,
}
impl Mapping {
    fn base(&self) -> u64 {
        BASE + self.slot as u64 * SLOT_BYTES
    }
    fn pages(&self) -> usize {
        self.length.div_ceil(PAGE)
    }
    fn table(&self, index: usize) -> u64 {
        let entry = table_read(self.directory, index);
        assert!(entry & PRESENT != 0 && entry & 4 == 0);
        entry & ADDRESS
    }
    fn populate(&mut self, memory: &mut PhysicalMemory<'_>) -> Result<(), SpaceError> {
        self.directory = self.owners.allocate(memory, metadata)?;
        zero_frame(self.directory)?;
        let mut previous = None;
        for index in 0..self.pages() {
            let table = if index % ENTRIES == 0 {
                let table = self.owners.allocate(memory, metadata)?;
                zero_frame(table)?;
                table_write(self.directory, index / ENTRIES, table | TABLE_FLAGS);
                table
            } else {
                self.table(index / ENTRIES)
            };
            let address = self.owners.allocate(memory, metadata)?;
            zero_frame(address)?;
            table_write(table, index % ENTRIES, address | TABLE_FLAGS);
            if previous.is_none_or(|p| address != p + PAGE as u64) {
                self.physical_runs += 1;
            }
            previous = Some(address);
        }
        Ok(())
    }
}

#[must_use = "publish or retire the writable snapshot"]
pub(crate) struct WritableSnapshot(Mapping);
impl WritableSnapshot {
    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        stopped_root();
        // SAFETY: the entire virtual allocation has been populated with
        // exclusive initialized frames. The unique owner grants a bounded
        // mutable byte loan; physically adjacent frames are not required.
        unsafe { core::slice::from_raw_parts_mut(self.0.base() as *mut u8, self.0.length) }
    }
}
#[must_use = "retire the sealed snapshot after its catalogue loans end"]
pub(crate) struct Snapshot(Mapping);
impl Snapshot {
    pub(crate) fn slot(&self) -> usize {
        self.0.slot
    }
    pub(crate) fn pages(&self) -> usize {
        self.0.pages()
    }
    pub(crate) fn physical_runs(&self) -> usize {
        self.0.physical_runs
    }
    pub(crate) fn bytes(&self) -> &[u8] {
        stopped_root();
        // SAFETY: all leaves remain mapped read-only/NX for the entire
        // retained owner's lifetime. No mutable byte loan survives seal.
        unsafe { core::slice::from_raw_parts(self.0.base() as *const u8, self.0.length) }
    }
}

pub(crate) struct SnapshotArena {
    pdpt: Option<Frame>,
    active: usize,
}
impl SnapshotArena {
    pub(crate) const fn new() -> Self {
        Self {
            pdpt: None,
            active: 0,
        }
    }
    pub(crate) fn empty(&self) -> bool {
        self.active == 0 && self.pdpt.is_none()
    }
    pub(crate) fn required_pages(&self, length: usize) -> Option<usize> {
        if length == 0 || length as u64 > SLOT_BYTES {
            return None;
        }
        let data = length.div_ceil(PAGE);
        let owned = data + data.div_ceil(ENTRIES) + 1; // leaves, PTs, PD
        Some(owned + owned.div_ceil(FRAMES_PER_LIST_PAGE) + usize::from(self.pdpt.is_none()))
    }
    pub(crate) fn allocate(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        slot: usize,
        length: usize,
    ) -> Result<WritableSnapshot, SpaceError> {
        let root = stopped_root();
        let needed = self.required_pages(length).ok_or(SpaceError::Capacity)?;
        if slot >= ENTRIES {
            return Err(SpaceError::Capacity);
        }
        let expected = self.pdpt.as_ref().map_or(0, |p| p.address());
        let old = table_read(root, ROOT_INDEX);
        if (expected == 0 && old != 0)
            || (expected != 0 && (old & ADDRESS != expected || old & PRESENT == 0 || old & 4 != 0))
            || (expected != 0 && table_read(expected, slot) != 0)
        {
            return Err(SpaceError::ForeignMemory);
        }
        if memory.commit_available() < needed {
            return Err(SpaceError::Physical(
                deados_kernel::memory::Error::Exhausted,
            ));
        }
        let mut mapping = Mapping {
            slot,
            length,
            directory: 0,
            owners: FrameList::new(),
            physical_runs: 0,
        };
        // No page walk can reach the new branch until all construction and
        // ownership admission succeed. Any partial allocation is detached.
        if let Err(error) = mapping.populate(memory) {
            mapping.owners.release_all(memory);
            return Err(error);
        }
        if self.pdpt.is_none() {
            let owner = match memory.allocate() {
                Ok(owner) => owner,
                Err(error) => {
                    mapping.owners.release_all(memory);
                    return Err(SpaceError::Physical(error));
                }
            };
            if let Err(error) = zero_frame(owner.address()) {
                memory.release(owner).expect("unpublished snapshot PDPT");
                mapping.owners.release_all(memory);
                return Err(error);
            }
            table_write(owner.address(), slot, mapping.directory | TABLE_FLAGS);
            table_write(root, ROOT_INDEX, owner.address() | TABLE_FLAGS);
            self.pdpt = Some(owner);
        } else {
            table_write(
                self.pdpt.as_ref().unwrap().address(),
                slot,
                mapping.directory | TABLE_FLAGS,
            );
        }
        self.active += 1;
        flush(root);
        Ok(WritableSnapshot(mapping))
    }
    pub(crate) fn seal(&mut self, writable: WritableSnapshot) -> Snapshot {
        let root = stopped_root();
        let mapping = writable.0;
        self.validate(&mapping);
        for index in 0..mapping.pages() {
            let table = mapping.table(index / ENTRIES);
            let slot = index % ENTRIES;
            let old = table_read(table, slot);
            assert_eq!(old & (PRESENT | WRITE | NX | 4), TABLE_FLAGS);
            table_write(table, slot, old & !WRITE);
        }
        flush(root);
        Snapshot(mapping)
    }
    fn validate(&self, mapping: &Mapping) {
        assert!(self.active != 0);
        let pdpt = self.pdpt.as_ref().expect("live snapshot arena");
        let entry = table_read(pdpt.address(), mapping.slot);
        assert!(entry & ADDRESS == mapping.directory && entry & PRESENT != 0 && entry & 4 == 0);
    }
    fn release(&mut self, memory: &mut PhysicalMemory<'_>, mut mapping: Mapping) {
        let root = stopped_root();
        self.validate(&mapping);
        let pdpt = self.pdpt.as_ref().unwrap();
        // Detach the entire slot, including its lower-level page tables,
        // before returning any capability to the physical allocator.
        table_write(pdpt.address(), mapping.slot, 0);
        self.active -= 1;
        if self.active == 0 {
            assert_eq!(table_read(root, ROOT_INDEX) & ADDRESS, pdpt.address());
            table_write(root, ROOT_INDEX, 0);
        }
        flush(root);
        mapping.owners.release_all(memory);
        if self.active == 0 {
            memory
                .release(self.pdpt.take().unwrap())
                .expect("retired snapshot PDPT");
        }
    }
    pub(crate) fn discard(&mut self, memory: &mut PhysicalMemory<'_>, snapshot: WritableSnapshot) {
        self.release(memory, snapshot.0);
    }
    pub(crate) fn retire(&mut self, memory: &mut PhysicalMemory<'_>, snapshot: Snapshot) {
        self.release(memory, snapshot.0);
    }
}
