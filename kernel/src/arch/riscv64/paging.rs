//! The kernel's half of the Sv39 address space, shared by every user root.
use super::{MEMORY, hart, image, trap};
use crate::arch::physical::Physical;
use core::{
    arch::asm,
    sync::atomic::{AtomicU32, AtomicU64, Ordering::*},
};
use deados_bootinfo::fdt::platform::Platform;
use deados_kernel::memory::{Access, AddressSpace, KernelLinks, MANAGED_BYTES, Range};
use deados_paging::{Error, KernelAccess, KernelTables};

/// Physical memory, starting with address zero.
pub(super) const WINDOW: u64 = KernelTables::START;
/// Stacks of every hart but the first.
const STACKS: u64 = 0xffff_ffff_0000_0000;
/// Device registers, up to the image.
const DEVICES: u64 = 0xffff_ffff_4000_0000;
const IMAGE: u64 = 0xffff_ffff_8000_0000;
const _: () = assert!(STACKS - WINDOW >= MANAGED_BYTES);
const HUGE: u64 = 1 << 21;

/// A reserved range can split two large pages, so it needs a few tables.
const TABLES: usize = 64;

#[repr(C, align(4096))]
pub(super) struct Pages<const N: usize>(pub [[u64; 512]; N]);

static mut KERNEL: Pages<TABLES> = Pages([[0; 512]; TABLES]);
/// `satp` for the kernel's own address space. entry.S reads it by its physical
/// address on a hart that has no address space yet.
#[unsafe(no_mangle)]
static KERNEL_SATP: AtomicU64 = AtomicU64::new(0);
/// Changes when a page with user code does.
static CODE: AtomicU32 = AtomicU32::new(0);

/// The kernel's half while the first hart still adds to it.
pub(super) struct Space {
    tables: KernelTables<'static>,
    /// The next free address for device registers.
    devices: u64,
}

/// The finished kernel half, for making user address spaces.
#[derive(Clone, Copy)]
pub(super) struct Kernel {
    pub links: KernelLinks,
    pub tables: usize,
}

impl Space {
    fn add(&mut self, address: u64, physical: u64, bytes: u64) -> Result<(), Error> {
        self.tables
            .map(address, physical, bytes, KernelAccess::ReadWrite)?;
        // SAFETY: makes the new entries visible to this, the only hart.
        unsafe { asm!("sfence.vma", options(nostack)) };
        Ok(())
    }

    /// Map device registers. Returns the address of the first.
    pub fn device(&mut self, physical: u64, bytes: u64) -> Result<u64, Error> {
        let start = physical & !4095;
        let end = physical
            .checked_add(bytes)
            .and_then(|end| end.checked_next_multiple_of(4096))
            .ok_or(Error::Address)?;
        // With equal offsets, large ranges can use large pages.
        let address = self.devices + (start.wrapping_sub(self.devices) & (HUGE - 1));
        let next = address
            .checked_add(end - start)
            .filter(|&next| next <= IMAGE)
            .ok_or(Error::Storage)?;
        self.add(address, start, end - start)?;
        self.devices = next;
        Ok(address + (physical - start))
    }

    /// Map a hart's emergency stack and, above it, its ordinary one. Below
    /// each is a page without a mapping.
    pub fn stack(
        &mut self,
        slot: usize,
        physical: u64,
        emergency: u64,
        stack: u64,
    ) -> Result<(Range, Range), Error> {
        let start = STACKS + slot as u64 * HUGE + 4096;
        let first = Range {
            start,
            end: start + emergency,
        };
        let second = Range {
            start: first.end + 4096,
            end: first.end + 4096 + stack,
        };
        if second.end > STACKS + (slot as u64 + 1) * HUGE || second.end > DEVICES {
            return Err(Error::Address);
        }
        self.add(first.start, physical, emergency)?;
        self.add(second.start, physical + emergency, stack)?;
        Ok((first, second))
    }

    pub fn finish(self) -> Kernel {
        let tables = self.tables.table_pages();
        Kernel {
            links: self.tables.finish(),
            tables,
        }
    }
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
    let satp = register(tables.physical());
    KERNEL_SATP.store(satp, Relaxed);
    // SAFETY: the new root maps the running code, its stack and its data at
    // their current addresses.
    unsafe { asm!("sfence.vma", "csrw satp, {}", "sfence.vma", in(reg) satp, options(nostack)) };
    Ok(Space {
        tables,
        devices: DEVICES,
    })
}

/// The value of `satp` for a root.
fn register(root: u64) -> u64 {
    const SV39: u64 = 8 << 60;
    SV39 | root >> 12
}

/// Change `satp` and forget the old user translations. Those of the kernel
/// are global and the same everywhere, so they stay.
///
/// # Safety
/// The root has the kernel's half.
unsafe fn switch(satp: u64) {
    // SAFETY: the caller provides a complete root. A register other than x0
    // limits the fence to entries that are not global.
    unsafe {
        asm!("csrw satp, {}", "li {zero}, 0", "sfence.vma x0, {zero}", in(reg) satp,
            zero = out(reg) _, options(nostack));
    }
}

/// Use a user address space on this hart.
///
/// # Safety
/// The root has the kernel's half. It does not change until `leave`, which
/// `hart::evict` can bring about.
pub(super) unsafe fn enter(root: u64) {
    let hart = hart::current();
    if hart.root.load(Relaxed) != root {
        hart.root.store(root, Release);
        // SAFETY: as above.
        unsafe { switch(register(root)) };
    }
    let code = CODE.load(Acquire);
    if hart.code.swap(code, Relaxed) != code {
        // SAFETY: only makes this hart fetch code again.
        unsafe { asm!("fence.i", options(nostack)) };
    }
}

/// Return to the kernel's own address space.
pub(super) fn leave() {
    // SAFETY: the kernel's root stays valid.
    unsafe { switch(KERNEL_SATP.load(Relaxed)) };
    hart::current().root.store(0, Release);
}

/// What a user access needed before it could go on
pub(super) enum Resolved {
    /// The first use of new memory
    Demand,
    /// An accessed bit that the processor leaves to the kernel
    Accessed,
    /// Nothing any more
    Spurious,
}

/// What an address was used for, if the cause is a page fault.
pub(super) fn access(cause: usize) -> Option<Access> {
    match cause {
        trap::FETCH => Some(Access::Execute),
        trap::LOAD => Some(Access::Read),
        trap::STORE => Some(Access::Write),
        _ => None,
    }
}

/// Handle a page fault in the address space that this hart uses. The error is
/// for an access that the space does not permit.
pub(super) fn resolve(
    space: &mut AddressSpace<0>,
    address: u64,
    access: Access,
) -> Result<Resolved, ()> {
    if !space.permits(address, 1, access) {
        return Err(());
    }
    let mut memory = MEMORY.lock();
    let memory = memory.as_mut().expect("admitted memory");
    let resolved = if space
        .materialize_demand_live(memory, address, access, &mut Physical)
        .expect("new page")
    {
        Resolved::Demand
    } else if space.restore_accessed_live(address).expect("page") {
        Resolved::Accessed
    } else {
        Resolved::Spurious
    };
    // This hart may have kept the old entry.
    // SAFETY: only makes it forget translations.
    unsafe { asm!("sfence.vma {}", in(reg) address, options(nostack)) };
    Ok(resolved)
}

/// Report that user code has been written or replaced. A hart notices when it
/// next enters an address space.
pub(super) fn code_changed() {
    CODE.fetch_add(1, Release);
}
