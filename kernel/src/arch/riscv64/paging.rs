//! The kernel's half of the Sv39 address space, shared by every user root.
use super::image;
use core::arch::asm;
use deados_bootinfo::fdt::platform::Platform;
use deados_kernel::memory::{KernelLinks, MANAGED_BYTES, Range};
use deados_paging::{Error, KernelAccess, KernelTables};

/// Physical memory, starting with address zero.
pub(super) const WINDOW: u64 = KernelTables::START;
/// Device registers.
const DEVICES: u64 = 0xffff_ffff_4000_0000;
const _: () = assert!(DEVICES - WINDOW >= MANAGED_BYTES);

/// A reserved range can split two large pages, so it needs a few tables.
const TABLES: usize = 64;

#[repr(C, align(4096))]
pub(super) struct Pages<const N: usize>(pub [[u64; 512]; N]);

static mut KERNEL: Pages<TABLES> = Pages([[0; 512]; TABLES]);

pub(super) struct Space {
    pub links: KernelLinks,
    pub root: u64,
    pub tables: usize,
    /// Where the console's registers are mapped.
    pub serial: Option<u64>,
}

/// RAM that nothing else occupies, as runs of whole pages.
pub(super) fn usable(platform: &Platform<'_>, tree: Range) -> impl Iterator<Item = Range> {
    let reserved = platform
        .regions()
        .filter(|region| !region.usable())
        .map(|region| Range {
            start: region.base,
            end: region.end(),
        });
    let holes = reserved.chain([image::range(), tree]);
    platform.banks().flat_map(move |bank| {
        let bank = Range {
            start: bank.base,
            end: bank.end().min(MANAGED_BYTES),
        };
        bank.pages_outside(holes.clone())
    })
}

/// Replace the boot tables. Code is read-only, data cannot run, and only
/// memory that the kernel may use is in the window. Reserved memory stays
/// unmapped, so that not even a speculative access reaches the firmware's.
///
/// # Safety
/// Only the boot hart runs, `platform` and `tree` describe this machine, and
/// this is called once.
pub(super) unsafe fn activate(platform: &Platform<'_>, tree: Range) -> Result<Space, Error> {
    // SAFETY: the one use of this static.
    let pages: &'static mut [_] = unsafe { &mut (*(&raw mut KERNEL)).0 };
    let physical = image::physical(pages.as_ptr());
    let mut tables = KernelTables::new(pages, physical)?;
    for (start, end, access) in image::sections() {
        tables.map(
            start,
            image::physical(start as *const u8),
            end - start,
            access,
        )?;
    }
    // A range in the window lies at a fixed distance from its address.
    let mut window = |range: Range, access| {
        tables.map(
            WINDOW + range.start,
            range.start,
            range.end - range.start,
            access,
        )
    };
    for run in usable(platform, tree) {
        window(run, KernelAccess::ReadWrite)?;
    }
    let tree = Range {
        start: tree.start & !4095,
        end: tree.end.next_multiple_of(4096),
    };
    window(tree, KernelAccess::Read)?;
    let serial = match platform.serial {
        None => None,
        Some(serial) => {
            let start = serial.base & !4095;
            let end = (serial.base + (8 << serial.shift)).next_multiple_of(4096);
            tables.map(DEVICES, start, end - start, KernelAccess::ReadWrite)?;
            Some(DEVICES + (serial.base - start))
        }
    };
    let (root, used) = (tables.physical(), tables.table_pages());
    let links = tables.finish();
    // SAFETY: the new root maps the running code, its stack and its data at
    // their current addresses.
    unsafe { switch(root) };
    Ok(Space {
        links,
        root,
        tables: used,
        serial,
    })
}

/// Use another root on this hart and forget every cached translation.
///
/// # Safety
/// The root has the kernel's half, and nothing uses the old lower half.
pub(super) unsafe fn switch(root: u64) {
    const SV39: u64 = 8 << 60;
    // SAFETY: the caller provides a complete root. The first fence makes its
    // entries visible to page walks.
    unsafe {
        asm!("sfence.vma", "csrw satp, {}", "sfence.vma", in(reg) SV39 | root >> 12,
            options(nostack));
    }
}
