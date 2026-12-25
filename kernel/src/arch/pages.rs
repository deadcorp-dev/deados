//! Kernel access to page frames through the physical memory window. This is
//! the same on every processor that has an address space owner.
use super::physical::{LOWEST, shared_alias, window};
use deados_kernel::memory::{
    Access, AddressSpace, Frame, MANAGED_BYTES, MetadataAllocation, MetadataPage, PageInitializer,
    SharedFrame, SpaceError,
};
pub(crate) struct Physical;
impl PageInitializer for Physical {
    fn initialize(&mut self, physical: u64, prefix: &[u8]) -> Result<(), SpaceError> {
        if physical < LOWEST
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
        if physical < LOWEST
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
    if physical < LOWEST || physical & 4095 != 0 || physical > MANAGED_BYTES - 4096 {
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
        assert!(address >= LOWEST && address & 4095 == 0 && address <= MANAGED_BYTES - 4096);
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
        // Another processor may use a live entry at once, so what the page
        // contains must be visible first.
        core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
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
/// Threads of the process may run while these copies translate its addresses,
/// because no edit can begin meanwhile and each one first ends the use of the
/// root on every processor. Concurrent user stores race like those of any
/// other user thread.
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
#[cfg_attr(target_arch = "riscv64", allow(dead_code))]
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
