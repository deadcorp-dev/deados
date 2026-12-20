//! Physical accesses granted by the BSP's memory page capabilities. AP
//! workers retire their user roots before the BSP edits mappings or borrows
//! physical aliases of user pages.
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};
use deados_kernel::memory::{
    Access, AddressSpace, Frame, MANAGED_BYTES, MetadataAllocation, MetadataPage, PageInitializer, RootRetirement,
    SharedFrame, SpaceError,
};
pub(crate) struct Physical;
/// Supervisor window over physical memory, shared by every root through
/// PML4 slot 256: virtual = WINDOW + physical.
pub(crate) const WINDOW: u64 = 0xffff_8000_0000_0000;
/// The bootstrap mapping, including firmware and low device addresses.
pub(crate) const WINDOW_BYTES: u64 = 1 << 32;
/// PML4 slot 511, PDPT slot 510 maps the linked kernel image. Physical
/// placement may differ from the link-time offset by a 2 MiB multiple.
pub(crate) const IMAGE: u64 = 0xffff_ffff_8000_0000;
/// The image mapping is one boot directory (1 GiB of 2 MiB pages).
const IMAGE_BYTES: u64 = 1 << 30;
const _: () = assert!((WINDOW >> 39) & 511 == deados_paging::KERNEL_SLOTS[0] as u64);
const _: () = assert!((IMAGE >> 39) & 511 == deados_paging::KERNEL_SLOTS[2] as u64);
const _: () = assert!((IMAGE >> 30) & 511 == 510);
const HIGH_DIRS: usize = ((MANAGED_BYTES - WINDOW_BYTES) >> 30) as usize;
const _: () = assert!(MANAGED_BYTES <= 1 << 39 && MANAGED_BYTES % (1 << 30) == 0);

#[repr(C, align(4096))]
struct HighRam([[u64; 512]; HIGH_DIRS]);
static mut HIGH_RAM: HighRam = HighRam([[0; 512]; HIGH_DIRS]);

/// Extend PML4[256] before AP startup and before creating process roots.
/// SAFETY: sole owner of the boot tables. The allocator calls install only
/// for complete 2 MiB runs of free RAM, before any frame can be borrowed.
pub(crate) unsafe fn admit_ram<'a>(
    boot: &deados_bootinfo::BootInfo<'_>,
    bitmap: &'a mut [u64],
    retained: &[deados_kernel::memory::Range],
) -> deados_kernel::memory::PhysicalMemory<'a> {
    use deados_kernel::memory::PhysicalMemory;
    const GIB: u64 = 1 << 30;
    const NX: u64 = 1 << 63;
    let limit = super::mmio::physical_limit().min(MANAGED_BYTES);
    let end = boot.regions().filter(|r| r.usable()).map(|r| r.end()).max().unwrap_or(0);
    let bytes = end.clamp(WINDOW_BYTES, limit);
    let bitmap = &mut bitmap[..bytes.div_ceil(64 * 4096) as usize];
    let root = boot_root();
    assert_eq!(current_root(), root);
    let pdpt = window::<u64>(kernel_links().upper[0]);
    let dirs = (&raw mut HIGH_RAM).cast::<u64>();
    let memory = PhysicalMemory::from_boot_mapped(boot, bitmap, retained, |base| {
        if base < WINDOW_BYTES || base + (1 << 21) > limit || base & 0x1f_ffff != 0 {
            return false;
        }
        let index = (base / GIB) as usize;
        // Intel SDM Vol. 3A, IA-32e paging. Both levels are supervisor,
        // writable and NX. Populate the leaf before publishing its parent.
        unsafe {
            let directory = dirs.add((index - (WINDOW_BYTES / GIB) as usize) * 512);
            let parent = pdpt.add(index);
            let link = image_physical(directory) | NX | 3;
            let old = parent.read_volatile();
            let slot = directory.add(((base >> 21) & 511) as usize);
            if (old != 0 && old & !(1 << 5) != link) || slot.read_volatile() != 0 {
                return false;
            }
            slot.write_volatile(base | NX | 0x83);
            if old == 0 {
                parent.write_volatile(link);
            }
        }
        true
    }).expect("physical RAM owner");
    // All new translations are non-global. Publish them before first use.
    unsafe { activate(root) };
    memory
}

/// Supervisor pointer to physical memory through the shared window. Valid
/// under every root; the caller owns the frame or device range.
pub(crate) fn window<T>(physical: u64) -> *mut T {
    assert!(physical < MANAGED_BYTES, "physical address outside the window");
    (WINDOW + physical) as *mut T
}
// Set once by the BSP before any descriptor, table or AP initialization.
// The link-time virtual base stays fixed across physical placements.
static IMAGE_SLIDE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn set_image_slide(slide: u64) {
    assert!(slide < WINDOW_BYTES && slide & 0x1fffff == 0);
    IMAGE_SLIDE.store(slide, Ordering::Relaxed);
}

/// Physical address of an object in the kernel image (code, data or bss).
pub(crate) fn image_physical<T: ?Sized>(object: *const T) -> u64 {
    let address = object.cast::<u8>() as u64;
    address
        .checked_sub(IMAGE)
        .filter(|&physical| physical < IMAGE_BYTES)
        .expect("kernel image address") + IMAGE_SLIDE.load(Ordering::Relaxed)
}
/// Physical address of the permanent kernel root (the boot PML4).
pub(crate) fn boot_root() -> u64 {
    unsafe extern "C" {
        static boot_root: u8;
    }
    image_physical(&raw const boot_root)
}
/// Retire the BSP's temporary low mapping after it installs its high GDT.
/// The caller is the only running CPU and uses the permanent boot root.
pub(super) unsafe fn retire_boot_identity() {
    let root = boot_root();
    assert_eq!(current_root(), root);
    // The low entries are non-global. Reloading CR3 also retires cached
    // translations and paging-structure entries for the old mapping.
    unsafe {
        window::<u64>(root).write_volatile(0);
        activate(root);
    }
}
impl PageInitializer for Physical {
    fn initialize(&mut self, physical: u64, prefix: &[u8]) -> Result<(), SpaceError> {
        if physical < 0x100000
            || physical & 4095 != 0
            || physical > MANAGED_BYTES - 4096
            || prefix.len() > 4096
        {
            return Err(SpaceError::Initialization);
        }
        // SAFETY: SpaceBuilder grants the fresh, exclusive firmware-RAM page.
        // The kernel window covers it and no user mapping exists yet.
        unsafe {
            core::ptr::write_bytes(window::<u8>(physical), 0, 4096);
            core::ptr::copy_nonoverlapping(prefix.as_ptr(), window::<u8>(physical), prefix.len());
        }
        Ok(())
    }
    fn copy_shared(&mut self, physical: u64, source: &SharedFrame) -> Result<(), SpaceError> {
        if physical < 0x100000
            || physical & 4095 != 0
            || physical > MANAGED_BYTES - 4096
            || physical == source.address()
        {
            return Err(SpaceError::Initialization);
        }
        let address = shared_alias(source, 0, 4096);
        // SAFETY: the editor owns a fresh distinct private frame and the
        // source's counted reference, with every user root retired.
        unsafe {
            core::ptr::copy_nonoverlapping(address as *const u8, window::<u8>(physical), 4096);
        }
        Ok(())
    }
}
/// The physical memory owner transfers a unique, freshly allocated PFN.
/// Its supervisor alias remains valid while the opaque metadata loan exists.
pub(crate) fn mapping_metadata(frame: Frame) -> Result<MetadataAllocation, (SpaceError, Frame)> {
    let physical = frame.address();
    if physical < 0x100000 || physical & 4095 != 0 || physical > MANAGED_BYTES - 4096 {
        return Err((SpaceError::Initialization, frame));
    }
    let ptr = window::<MetadataPage>(physical);
    // SAFETY: the transferred Frame is the exclusive allocator capability;
    // it has no user mapping, and the kernel window covers it.
    // Initialize typed Option records and grant the only mutable reference.
    let storage = unsafe {
        ptr.write(MetadataPage::new());
        &mut *ptr
    };
    Ok(MetadataAllocation::new(frame, storage))
}
/// Operations on uniquely owned table capabilities, used only by the
/// detached builder or after every CPU's user root has been retired.
/// No typed reference to hardware words survives the page walk.
pub(crate) fn table_io() -> deados_kernel::memory::TableIo<Frame> {
    fn address(frame: &Frame) -> *mut u64 {
        let address = frame.address();
        assert!(address >= 0x100000 && address & 4095 == 0 && address <= MANAGED_BYTES - 4096);
        window::<u64>(address)
    }
    fn read(frame: &Frame, slot: usize) -> u64 {
        assert!(slot < 512);
        // SAFETY: the stopped-root owner holds this exact physical frame;
        // hardware A/D writes are complete and the supervisor alias is valid.
        unsafe { address(frame).add(slot).read_volatile() }
    }
    fn write(frame: &mut Frame, slot: usize, value: u64) {
        assert!(slot < 512);
        // SAFETY: same exclusively owned inactive table, one checked word.
        unsafe { address(frame).add(slot).write_volatile(value) }
    }
    fn zero(frame: &mut Frame) {
        // SAFETY: fresh table or disconnected empty table, no hardware use.
        unsafe { core::ptr::write_bytes(address(frame), 0, 512) }
    }
    fn empty(frame: &Frame) -> bool {
        // SAFETY: the stopped table owner grants the entire initialized
        // 4096-byte page, with no concurrent hardware writes.
        unsafe { core::slice::from_raw_parts(address(frame), 512) }
            .iter()
            .all(|&v| v == 0)
    }
    deados_kernel::memory::TableIo {
        read,
        write,
        zero,
        empty,
    }
}
/// Supervisor tables every user root links: the boot root's shared upper
/// PML4 slots. The lower half belongs entirely to the process.
pub(crate) fn kernel_links() -> deados_kernel::memory::KernelLinks {
    unsafe extern "C" {
        static boot_root: [u64; 512];
    }
    const ACCESSED: u64 = 1 << 5;
    const ADDRESS: u64 = 0x000f_ffff_ffff_f000;
    let root = (&raw const boot_root).cast::<u64>();
    let mut upper = [0; 3];
    for (index, slot) in deados_paging::KERNEL_SLOTS.iter().enumerate() {
        // SAFETY: entry.S published these permanent links before Rust ran.
        let entry = unsafe { root.add(*slot).read_volatile() } & !ACCESSED;
        // Every root must copy the boot root's exact supervisor links.
        assert!(
            entry & ADDRESS != 0 && entry & !ADDRESS == deados_paging::KERNEL_SLOT_FLAGS[index],
            "shared kernel PML4 slot {slot}"
        );
        upper[index] = entry & ADDRESS;
    }
    deados_kernel::memory::KernelLinks { upper }
}
/// Live AP slices may read the page concurrently. Each call stores one
/// aligned word, so callers order multiword values for their readers.
pub(crate) fn update_system_data(frame: &SharedFrame, offset: usize, value: &[u8]) {
    assert!(
        offset
            .checked_add(value.len())
            .is_some_and(|end| end <= 4096)
    );
    assert!(frame.address() >= 0x100000 && frame.address() < MANAGED_BYTES);
    assert_eq!(current_root(), boot_root());
    assert_eq!(value.len(), 4);
    assert_eq!(offset & 3, 0);
    // The counted capability owns this RAM page; the caller uses the
    // kernel window alias, never a writable user mapping.
    unsafe {
        window::<u32>(frame.address() + offset as u64)
            .write_volatile(u32::from_le_bytes(value.try_into().expect("system word")));
    }
}
/// Section access uses the permanent supervisor alias of a counted frame.
/// Every AP user slice is parked first: a section page can be mapped in any
/// live root, and writeback must not race user stores to it.
fn stopped_alias(address: u64, offset: usize, len: usize) -> u64 {
    super::smp::park_users(None);
    kernel_alias(address, offset, len)
}
/// The supervisor alias of a page that no user root maps.
fn kernel_alias(address: u64, offset: usize, len: usize) -> u64 {
    assert_eq!(current_root(), boot_root());
    assert!(offset.checked_add(len).is_some_and(|end| end <= 4096));
    assert!(address >= 0x100000 && address <= MANAGED_BYTES - 4096);
    window::<u8>(address + offset as u64) as u64
}
fn shared_alias(frame: &SharedFrame, offset: usize, len: usize) -> u64 {
    stopped_alias(frame.address(), offset, len)
}
/// Read/write an exclusive kernel cache page under the BSP kernel root.
/// No user root maps a cache page, so AP user slices may keep running.
/// No borrowed slice outlives the frame capability or publication.
pub(crate) fn read_cache(frame: &Frame, offset: usize, output: &mut [u8]) {
    let source = kernel_alias(frame.address(), offset, output.len());
    unsafe {
        core::ptr::copy_nonoverlapping(source as *const u8, output.as_mut_ptr(), output.len())
    }
}
pub(crate) fn write_cache(frame: &Frame, offset: usize, input: &[u8]) {
    let target = kernel_alias(frame.address(), offset, input.len());
    unsafe { core::ptr::copy_nonoverlapping(input.as_ptr(), target as *mut u8, input.len()) }
}
pub(crate) fn read_private_page(frame: &Frame, output: &mut [u8; 4096]) {
    let source = stopped_alias(frame.address(), 0, output.len());
    // SAFETY: the private capability retains the exact initialized page;
    // the BSP owns the mapping and all user roots have retired.
    unsafe {
        core::ptr::copy_nonoverlapping(source as *const u8, output.as_mut_ptr(), output.len());
    }
}
pub(crate) fn read_shared(frame: &SharedFrame, offset: usize, destination: &mut [u8]) {
    let source = shared_alias(frame, offset, destination.len());
    // SAFETY: the counted frame is live and the dispatcher owns all user mappings.
    unsafe {
        core::ptr::copy_nonoverlapping(
            source as *const u8,
            destination.as_mut_ptr(),
            destination.len(),
        );
    }
}
pub(crate) fn write_shared(frame: &SharedFrame, offset: usize, source: &[u8]) {
    let destination = shared_alias(frame, offset, source.len());
    // SAFETY: as above; the file-cache owner updates the actual backing,
    // independent of the protection of individual user views.
    unsafe {
        core::ptr::copy_nonoverlapping(source.as_ptr(), destination as *mut u8, source.len());
    }
}
pub(crate) fn current_root() -> u64 {
    let value: u64;
    unsafe {
        asm!("mov {}, cr3",out(reg)value,options(nomem,nostack,preserves_flags));
    }
    value
}
impl RootRetirement for Physical {
    fn retire(&mut self, root: u64) -> Result<(), SpaceError> {
        let control: u64;
        unsafe {
            asm!("mov {}, cr4",out(reg)control,options(nomem,nostack,preserves_flags));
        }
        if control & (1 << 17) != 0 {
            return Err(SpaceError::Active);
        }
        // Only slices on this root can hold its translations. Slices on
        // other roots keep running; no table page is shared between roots.
        super::smp::park_users(Some(root));
        if current_root() == root {
            // SAFETY: every AP using the root has returned to boot_root.
            // Without PCID, every user leaf is non-global. The
            // permanent boot root maps this exact kernel code and current stack.
            unsafe {
                asm!("mov cr3, {}",in(reg)boot_root(),options(nostack,preserves_flags));
            }
        }
        Ok(())
    }
}
/// Move the BSP from a user root to the kernel root at a kernel entry. AP
/// slices on the same root keep running: the BSP only reads its tables.
pub(crate) fn leave_user_root(root: u64) {
    assert_eq!(current_root(), root);
    // SAFETY: the permanent boot root maps this kernel code and stack.
    unsafe { activate(boot_root()) };
}
/// AP slices may run while these copies translate user addresses. Only the
/// BSP edits tables, and every edit parks the slices on its root first.
/// Concurrent user stores race like those of any other user thread.
pub(crate) fn read_user<const N: usize>(
    space: &AddressSpace<N>,
    source: u64,
    destination: &mut [u8],
) -> Result<(), SpaceError> {
    read_user_with(space, source, destination, |_, _| {
        Err(SpaceError::Initialization)
    })
}
/// The process/section owner supplies a logical read of nonresident section
/// pages. Architecture-only bootstrap callers never have such views.
pub(crate) fn read_user_with<const N: usize>(
    space: &AddressSpace<N>,
    source: u64,
    destination: &mut [u8],
    pending: impl Fn(u64, &mut [u8]) -> Result<(), SpaceError>,
) -> Result<(), SpaceError> {
    if !space.permits(source, destination.len() as u64, Access::Read) {
        return Err(SpaceError::Initialization);
    }
    let mut offset = 0;
    while offset < destination.len() {
        let address = source + offset as u64;
        let count = (4096 - (address as usize & 4095)).min(destination.len() - offset);
        if let Some(physical) = space.translate(address, Access::Read) {
            // SAFETY: the stopped process retains the RAM capability.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    window::<u8>(physical),
                    destination.as_mut_ptr().add(offset),
                    count,
                );
            }
        } else if space.is_demand(address) {
            // Capturing an untouched readable demand-zero source needs no
            // resident frame: its entire logical contents are zero.
            destination[offset..offset + count].fill(0);
        } else if space.is_section_pending(address) || space.is_image_pending(address)
            || space.image_data_pending(address).is_some() || space.paging_slot(address).is_some() {
            pending(address, &mut destination[offset..offset + count])?;
        } else {
            return Err(SpaceError::Initialization);
        }
        offset += count;
    }
    Ok(())
}
pub(crate) fn write_user<const N: usize>(
    space: &AddressSpace<N>,
    destination: u64,
    source: &[u8],
) -> Result<(), SpaceError> {
    if !space.permits(destination, source.len() as u64, Access::Write) {
        return Err(SpaceError::Initialization);
    }
    let mut offset = 0;
    while offset < source.len() {
        let address = destination + offset as u64;
        let physical = space
            .translate(address, Access::Write)
            .ok_or(SpaceError::Initialization)?;
        let count = (4096 - (address as usize & 4095)).min(source.len() - offset);
        unsafe {
            core::ptr::copy_nonoverlapping(source.as_ptr().add(offset), window::<u8>(physical), count);
        }
        offset += count;
    }
    Ok(())
}
pub(crate) unsafe fn activate(root: u64) {
    unsafe {
        core::arch::asm!("mov cr3, {}",in(reg)root,options(nostack,preserves_flags));
    }
}
pub(crate) fn user_aliases<const N: usize>(
    space: &AddressSpace<N>,
    a: u64,
    an: usize,
    b: u64,
    bn: usize,
    pending_aliases: impl Fn(u64, usize, u64, usize) -> bool,
) -> Result<bool, SpaceError> {
    if an == 0 || bn == 0 {
        return Ok(false);
    }
    if !space.permits(a, an as u64, Access::Read) || !space.permits(b, bn as u64, Access::Read) {
        return Err(SpaceError::Initialization);
    }
    // The same VA range aliases itself even when neither page is resident.
    // Distinct demand-zero commitments are independent private pages.
    if a < b.saturating_add(bn as u64) && b < a.saturating_add(an as u64) {
        return Ok(true);
    }
    let mut ai = 0;
    while ai < an {
        let av = a + ai as u64;
        let ap = space.translate(av, Access::Read);
        let ac = (4096 - (av as usize & 4095)).min(an - ai);
        let mut bi = 0;
        while bi < bn {
            let bv = b + bi as u64;
            let bp = space.translate(bv, Access::Read);
            let bc = (4096 - (bv as usize & 4095)).min(bn - bi);
            if let (Some(ap), Some(bp)) = (ap, bp) {
                if ap < bp + bc as u64 && bp < ap + ac as u64 {
                    return Ok(true);
                }
            } else if pending_aliases(av, ac, bv, bc) {
                return Ok(true);
            }
            bi += bc;
        }
        ai += ac;
    }
    Ok(false)
}
