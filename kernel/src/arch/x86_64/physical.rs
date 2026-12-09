//! Physical accesses granted by the BSP's memory page capabilities. AP
//! workers retire their user roots before the BSP edits mappings or borrows
//! physical aliases of user pages.
use core::arch::asm;
use deados_kernel::memory::{
    Access, AddressSpace, Frame, MetadataAllocation, MetadataPage, PageInitializer, RootRetirement,
    SharedFrame, SpaceError,
};
pub(crate) struct Physical;
impl PageInitializer for Physical {
    fn initialize(&mut self, physical: u64, prefix: &[u8]) -> Result<(), SpaceError> {
        if physical < 0x100000
            || physical & 4095 != 0
            || physical > (1 << 32) - 4096
            || prefix.len() > 4096
        {
            return Err(SpaceError::Initialization);
        }
        // SAFETY: SpaceBuilder grants the fresh, exclusive firmware-RAM page.
        // The supervisor identity map covers it and no user mapping exists yet.
        unsafe {
            core::ptr::write_bytes(physical as *mut u8, 0, 4096);
            core::ptr::copy_nonoverlapping(prefix.as_ptr(), physical as *mut u8, prefix.len());
        }
        Ok(())
    }
    fn copy_shared(&mut self, physical: u64, source: &SharedFrame) -> Result<(), SpaceError> {
        if physical < 0x100000
            || physical & 4095 != 0
            || physical > (1 << 32) - 4096
            || physical == source.address()
        {
            return Err(SpaceError::Initialization);
        }
        let address = shared_alias(source, 0, 4096);
        // SAFETY: the editor owns a fresh distinct private frame and the
        // source's counted reference, with every user root retired.
        unsafe {
            core::ptr::copy_nonoverlapping(address as *const u8, physical as *mut u8, 4096);
        }
        Ok(())
    }
}
/// The physical memory owner transfers a unique, freshly allocated PFN.
/// Its supervisor alias remains valid while the opaque metadata loan exists.
pub(crate) fn mapping_metadata(frame: Frame) -> Result<MetadataAllocation, (SpaceError, Frame)> {
    let physical = frame.address();
    if physical < 0x100000 || physical & 4095 != 0 || physical > (1 << 32) - 4096 {
        return Err((SpaceError::Initialization, frame));
    }
    let ptr = physical as *mut MetadataPage;
    // SAFETY: the transferred Frame is the exclusive allocator capability;
    // it has no user mapping, and the supervisor identity map covers it.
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
        assert!(address >= 0x100000 && address & 4095 == 0 && address <= (1 << 32) - 4096);
        address as *mut u64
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
pub(crate) fn kernel_directories() -> [u64; 4] {
    unsafe extern "C" {
        static boot_directories: [u64; 2048];
    }
    let base = (&raw const boot_directories) as u64;
    [base, base + 4096, base + 8192, base + 12288]
}
/// Called after boot MMIO setup has finished. The returned supervisor snapshot
/// is copied into process-owned tables; the permanent directories stay intact.
pub(crate) fn system_supervisor_directory() -> &'static [u64; 512] {
    let page = kernel_directories()[(deados_paging::SYSTEM_DATA >> 30) as usize];
    unsafe { &*(page as *const [u64; 512]) }
}
pub(crate) fn update_system_data(frame: &SharedFrame, offset: usize, value: &[u8]) {
    assert!(
        !super::smp::user_roots_live(),
        "shared-data write with active AP slice"
    );
    assert!(
        offset
            .checked_add(value.len())
            .is_some_and(|end| end <= 4096)
    );
    assert!(frame.address() >= 0x100000 && frame.address() < (1 << 32));
    unsafe extern "C" {
        static boot_root: u8;
    }
    assert_eq!(current_root(), (&raw const boot_root) as u64);
    assert_eq!(value.len(), 4);
    assert_eq!(offset & 3, 0);
    // The counted capability owns this RAM page; the caller uses the permanent
    // kernel root's physical alias, never a writable user mapping.
    unsafe {
        ((frame.address() + offset as u64) as *mut u32)
            .write_volatile(u32::from_le_bytes(value.try_into().expect("system word")));
    }
}
/// Section access uses the permanent supervisor alias of a counted frame.
/// All processors have retired user page-table roots before this dispatcher
/// borrows the backing, including during ordinary file I/O.
fn stopped_alias(address: u64, offset: usize, len: usize) -> u64 {
    assert!(!super::smp::user_roots_live());
    unsafe extern "C" {
        static boot_root: u8;
    }
    assert_eq!(current_root(), (&raw const boot_root) as u64);
    assert!(offset.checked_add(len).is_some_and(|end| end <= 4096));
    assert!(address >= 0x100000 && address <= (1 << 32) - 4096);
    address + offset as u64
}
fn shared_alias(frame: &SharedFrame, offset: usize, len: usize) -> u64 {
    stopped_alias(frame.address(), offset, len)
}
/// Read/write an exclusive kernel cache page under the stopped BSP root.
/// No borrowed slice outlives the frame capability or publication.
pub(crate) fn read_cache(frame: &Frame, offset: usize, output: &mut [u8]) {
    let source = stopped_alias(frame.address(), offset, output.len());
    unsafe {
        core::ptr::copy_nonoverlapping(source as *const u8, output.as_mut_ptr(), output.len())
    }
}
pub(crate) fn write_cache(frame: &Frame, offset: usize, input: &[u8]) {
    let target = stopped_alias(frame.address(), offset, input.len());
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
        unsafe extern "C" {
            static boot_root: u8;
        }
        let control: u64;
        unsafe {
            asm!("mov {}, cr4",out(reg)control,options(nomem,nostack,preserves_flags));
        }
        if control & (1 << 17) != 0 || super::smp::user_roots_live() {
            return Err(SpaceError::Active);
        }
        if current_root() == root {
            // SAFETY: the rendezvous has returned every AP to boot_root.
            // Without PCID, every user leaf is non-global. The
            // permanent boot root maps this exact kernel code and current stack.
            unsafe {
                asm!("mov cr3, {}",in(reg)(&raw const boot_root) as u64,options(nostack,preserves_flags));
            }
        }
        Ok(())
    }
}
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
    if super::smp::user_roots_live()
        || !space.permits(source, destination.len() as u64, Access::Read)
    {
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
                    physical as *const u8,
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
    if super::smp::user_roots_live()
        || !space.permits(destination, source.len() as u64, Access::Write)
    {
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
            core::ptr::copy_nonoverlapping(source.as_ptr().add(offset), physical as *mut u8, count);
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
    assert!(
        !super::smp::user_roots_live(),
        "user alias check with active AP slice"
    );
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
