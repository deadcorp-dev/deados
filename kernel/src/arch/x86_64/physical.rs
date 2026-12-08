//! Physical accesses granted by the BSP's memory page capabilities. AP
//! workers retire their user roots before the BSP edits mappings or borrows
//! physical aliases of user pages.
use core::arch::asm;
use deados_kernel::memory::{
    Access, AddressSpace, PageInitializer, RootRetirement, SharedFrame, SpaceError,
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
    if super::smp::user_roots_live()
        || !space.permits(source, destination.len() as u64, Access::Read)
    {
        return Err(SpaceError::Initialization);
    }
    let mut offset = 0;
    while offset < destination.len() {
        let address = source + offset as u64;
        let physical = space
            .translate(address, Access::Read)
            .ok_or(SpaceError::Initialization)?;
        let count = (4096 - (address as usize & 4095)).min(destination.len() - offset);
        // SAFETY: the stopped user process retains each mapped RAM capability.
        // All copies use supervisor physical aliases; destination is kernel RAM.
        unsafe {
            core::ptr::copy_nonoverlapping(
                physical as *const u8,
                destination.as_mut_ptr().add(offset),
                count,
            );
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
    let mut ai = 0;
    while ai < an {
        let av = a + ai as u64;
        let ap = space
            .translate(av, Access::Read)
            .ok_or(SpaceError::Initialization)?;
        let ac = (4096 - (av as usize & 4095)).min(an - ai);
        let mut bi = 0;
        while bi < bn {
            let bv = b + bi as u64;
            let bp = space
                .translate(bv, Access::Read)
                .ok_or(SpaceError::Initialization)?;
            let bc = (4096 - (bv as usize & 4095)).min(bn - bi);
            if ap < bp + bc as u64 && bp < ap + ac as u64 {
                return Ok(true);
            }
            bi += bc;
        }
        ai += ac;
    }
    Ok(false)
}
