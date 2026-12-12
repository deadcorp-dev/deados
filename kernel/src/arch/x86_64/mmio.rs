//! Permanent kernel-only high MMIO aperture, installed before any AP/user
//! root is activated. The boot root owns a distinct high-half PML4 slot.
use core::arch::{asm, x86_64::__cpuid};
use deados_kernel::drivers::resources::{
    HighMmio, MMIO_APERTURE_BASE, MMIO_APERTURE_BYTES, MMIO_PAGE,
};

const ROOT_INDEX: usize = 509;
const DIRECTORIES: usize = (MMIO_APERTURE_BYTES >> 30) as usize;
const TABLE: u64 = (1 << 63) | 3; // NX, supervisor, writable, present
const DEVICE: u64 = (1 << 63) | 0x9b; // UC, NX, supervisor 2 MiB leaf
const _: () = assert!((MMIO_APERTURE_BASE >> 39) & 511 == ROOT_INDEX as u64);
#[repr(C, align(4096))]
struct Tables {
    pdpt: [u64; 512],
    directories: [[u64; 512]; DIRECTORIES],
}
// entry.S links PML4[509] to this PDPT before any user root exists, so
// every root shares the aperture even when no device needs it yet.
#[unsafe(export_name = "deados_mmio_tables")]
static mut TABLES: Tables = Tables {
    pdpt: [0; 512],
    directories: [[0; 512]; DIRECTORIES],
};

pub(crate) fn physical_limit() -> u64 {
    // A conservative limit on older CPUs without the address-width leaf.
    if __cpuid(0x80000000).eax < 0x80000008 {
        return 1 << 32;
    }
    let bits = __cpuid(0x80000008).eax & 0xff;
    if (32..=52).contains(&bits) {
        1 << bits
    } else {
        1 << 32
    }
}

/// SAFETY: sole boot lane; caller validated the complete physical span as
/// hardware MMIO, no overlapping RAM/firmware residents and no live APs.
/// The permanent tables never describe an ordinary allocated frame.
pub(crate) unsafe fn install(plan: HighMmio) -> Result<(), &'static str> {
    unsafe extern "C" {
        static mut boot_root: u8;
    }
    let root = (&raw mut boot_root).cast::<u64>();
    let pdpt = unsafe { (&raw mut TABLES.pdpt).cast::<u64>() };
    let dirs = unsafe { (&raw mut TABLES.directories).cast::<u64>() };
    // Table entries hold physical addresses of these kernel-image statics.
    let image = super::physical::image_physical::<u64>;
    let root_value = image(pdpt) | TABLE;
    if super::physical::current_root() != super::physical::boot_root() {
        return Err("high MMIO boot root");
    }
    let physical = plan.physical;
    let offset = plan
        .virtual_pages
        .start
        .checked_sub(MMIO_APERTURE_BASE)
        .ok_or("high MMIO aperture")?;
    if physical.start % MMIO_PAGE != 0
        || physical.end % MMIO_PAGE != 0
        || physical.start < 1 << 32
        || physical.end > physical_limit()
        || physical.start >= physical.end
        || offset % MMIO_PAGE != 0
        || offset.checked_add(physical.end - physical.start) != Some(plan.next)
        || plan.next > MMIO_APERTURE_BYTES
        || plan.virtual_pages.end.checked_sub(plan.virtual_pages.start)
            != Some(physical.end - physical.start)
    {
        return Err("high MMIO geometry");
    }
    let first = (offset / MMIO_PAGE) as usize;
    let last = (plan.next / MMIO_PAGE) as usize;
    // Preflight all leaves and parent links before publishing any table.
    unsafe {
        let old = root.add(ROOT_INDEX).read_volatile();
        // Hardware may already have set Accessed in the parent.
        if old != 0 && old & !0x20 != root_value {
            return Err("high MMIO root conflict");
        }
        for index in first..last {
            let parent = image(dirs.add(index / 512 * 512)) | TABLE;
            let existing = pdpt.add(index / 512).read_volatile();
            if existing != 0 && existing & !0x20 != parent || dirs.add(index).read_volatile() != 0 {
                return Err("high MMIO overlap");
            }
        }
        for index in first..last {
            let address = physical.start + (index - first) as u64 * MMIO_PAGE;
            dirs.add(index).write_volatile(address | DEVICE);
            let entry = pdpt.add(index / 512);
            if entry.read_volatile() == 0 {
                entry.write_volatile(image(dirs.add(index / 512 * 512)) | TABLE);
            }
        }
        if old == 0 {
            root.add(ROOT_INDEX).write_volatile(root_value);
        }
        for index in first..last {
            let address = MMIO_APERTURE_BASE + index as u64 * MMIO_PAGE;
            asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
        }
    }
    Ok(())
}
