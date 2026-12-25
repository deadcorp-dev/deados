//! Physical accesses granted by the BSP's memory page capabilities. AP
//! workers retire their user roots before the BSP edits mappings or borrows
//! physical aliases of user pages.
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};
use deados_kernel::memory::{Frame, MANAGED_BYTES, RootRetirement, SharedFrame, SpaceError};
pub(crate) use super::super::pages::{
    Physical, mapping_metadata, read_user, read_user_with, table_io, user_aliases, write_user,
};
/// Firmware and startup code keep the memory below the first page frame.
pub(crate) const LOWEST: u64 = 0x100000;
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
    assert!(frame.address() >= LOWEST && frame.address() < MANAGED_BYTES);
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
    assert!(address >= LOWEST && address <= MANAGED_BYTES - 4096);
    window::<u8>(address + offset as u64) as u64
}
pub(in crate::arch) fn shared_alias(frame: &SharedFrame, offset: usize, len: usize) -> u64 {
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
pub(crate) unsafe fn activate(root: u64) {
    unsafe {
        core::arch::asm!("mov cr3, {}",in(reg)root,options(nostack,preserves_flags));
    }
}
