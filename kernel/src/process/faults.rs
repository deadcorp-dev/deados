//! Default disposition of synchronous faults in the executing user process.
use super::{WORLD, World};
use crate::{
    arch::{self, physical, physical::Physical},
    drivers::serial::Serial,
};
use core::fmt::Write;
use deados_kernel::memory::{Access, RootRetirement};

/// The architecture proves a synchronous CPL3 exception with interrupts masked.
/// No kernel Rust borrower is suspended on this CPU. Stack retry has already
/// declined the fault; this terminal path discards the interrupted context.
pub(super) unsafe fn terminate(fault: arch::faults::UserFault) -> ! {
    let (root, context, teb) = {
        let world = unsafe { &mut *(&raw mut WORLD).cast::<World>() };
        world.stop_users();
        world.account_cpu(1);
        let slot = world
            .scheduler
            .current_context_mut()
            .expect("faulting task")
            .slot;
        let active = world
            .task(slot)
            .space
            .as_ref()
            .expect("faulting space")
            .root();
        assert_eq!(physical::current_root(), active, "faulting root owner");
        Physical.retire(active).expect("fault kernel root");
        kill(world, slot, fault);
        world.next()
    };
    // Normalize CPU/GS/MSR state through the existing common entry boundary.
    // This also handles the different GS state of ordinary and failed-PF entry.
    unsafe { arch::user::enter(root, context, teb) }
}

/// The BSP owns the stopped process and runs this with all user roots retired.
pub(super) fn kill(world: &mut World, slot: usize, fault: arch::faults::UserFault) {
    // These hardware causes have unambiguous default NT status identities.
    // Other synchronous vectors remain a generic unhandled exception until
    // their detailed classification is implemented. This is not a user SEH
    // dispatcher or an emulation of a registered exception filter.
    let in_page = fault.vector == 14 && {
        let task = world.task(slot);
        let space = task.space.as_ref().unwrap();
        let image_write = fault.error == 7
            && task
                .regions
                .containing(fault.address, 1)
                .is_some_and(|region| region.kind == deados_kernel::memory::RegionKind::Image);
        let pending_access = image_write || (fault.error & !0x16 == 0 && fault.error & 4 != 0);
        let access = if fault.error & 0x10 != 0 {
            Access::Execute
        } else if fault.error & 2 != 0 {
            Access::Write
        } else {
            Access::Read
        };
        // A permitted disk-backed fault that could not be resolved retains
        // its paging slot. An ordinary denied access is still AV.
        pending_access
            && (space.disk_pending(fault.address)
                || space.is_image_pending(fault.address)
                || space.image_data_pending(fault.address).is_some()
                || world.persistent_section_pending(slot, fault.address))
            && space.permits(fault.address, 1, access)
    };
    let status: u32 = match fault.vector {
        0 => 0xc0000094,             // STATUS_INTEGER_DIVIDE_BY_ZERO
        6 => 0xc000001d,             // STATUS_ILLEGAL_INSTRUCTION
        14 if in_page => 0xc0000006, // STATUS_IN_PAGE_ERROR
        14 => 0xc0000005,            // STATUS_ACCESS_VIOLATION
        _ => 0xc0000144,             // STATUS_UNHANDLED_EXCEPTION
    };
    let _ = writeln!(
        Serial::emergency(),
        "deados: user fault pid={} vector={} error={:#x} rip={:#x} address={:#x} status={status:#x}",
        world.pids[slot],
        fault.vector,
        fault.error,
        fault.rip,
        fault.address
    );
    // Common termination retires windows, handles, image/file leases,
    // address-space capabilities, process/thread objects and scheduler state.
    world.exit(slot, status as i32);
}
