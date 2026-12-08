//! Default disposition of synchronous faults in the executing user process.
use super::{WORLD, World};
use crate::{
    arch::{self, physical, physical::Physical},
    drivers::serial::Serial,
};
use core::fmt::Write;
use deados_kernel::memory::RootRetirement;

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
    let status: u32 = match fault.vector {
        0 => 0xc0000094,  // STATUS_INTEGER_DIVIDE_BY_ZERO
        6 => 0xc000001d,  // STATUS_ILLEGAL_INSTRUCTION
        14 => 0xc0000005, // STATUS_ACCESS_VIOLATION
        _ => 0xc0000144,  // STATUS_UNHANDLED_EXCEPTION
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
