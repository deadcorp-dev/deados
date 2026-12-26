//! Default disposition of synchronous faults in the executing user process.
use super::{Held, World};
use crate::{
    arch::{self, physical, physical::Physical},
    drivers::serial::Serial,
};
use core::fmt::Write;
use deados_kernel::memory::{Access, PageCause, RootRetirement};

/// The architecture proves a synchronous CPL3 exception with interrupts masked
/// and hands over the complete interrupted context. No kernel Rust borrower
/// is suspended on this CPU. Stack retry has already declined a page fault.
/// The thread resumes at its exception dispatcher, or its process ends.
pub(super) unsafe fn dispose(fault: arch::faults::UserFault, mut context: arch::user::Context) -> ! {
    let (root, context, teb) = {
        let mut held = Held::owner();
        let world = held.world();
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
        if world.dispatch_fault(slot, fault, &mut context) {
            world.scheduler.current_context_mut().unwrap().registers = context;
            world.scheduler.yield_current().expect("dispatched fault");
        }
        World::next(&mut held)
    };
    // Normalize CPU/GS/MSR state through the existing common entry boundary.
    // This also handles the different GS state of ordinary and failed-PF entry.
    unsafe { arch::user::enter(root, context, teb) }
}

/// Whether a page fault was a permitted access whose backing could not be
/// read, NT's in-page error rather than an access violation.
pub(super) fn in_page(world: &World, slot: usize, fault: arch::faults::UserFault) -> bool {
    let Some(cause) = fault.page_cause() else {
        return false;
    };
    let task = world.task(slot);
    let space = task.space.as_ref().unwrap();
    let access = match cause {
        PageCause::Missing(access) => access,
        PageCause::ReadOnly if task.regions.in_image(fault.address) => Access::Write,
        PageCause::ReadOnly | PageCause::Denied => return false,
    };
    // A permitted disk-backed fault that could not be resolved retains
    // its paging slot. An ordinary denied access is still AV.
    (space.disk_pending(fault.address)
        || space.is_image_pending(fault.address)
        || space.image_data_pending(fault.address).is_some()
        || world.persistent_section_pending(slot, fault.address))
        && space.permits(fault.address, 1, access)
}

pub(super) fn report(world: &World, slot: usize, fault: arch::faults::UserFault, status: u32) {
    let _ = writeln!(
        Serial::emergency(),
        "deados: user fault pid={} vector={} error={:#x} rip={:#x} address={:#x} status={status:#x}",
        world.pids[slot],
        fault.vector,
        fault.error,
        fault.pc,
        fault.address
    );
}
