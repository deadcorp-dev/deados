//! Stack policy for the stopped, faulting desktop thread.
use super::{WORLD, World};
use crate::{
    arch::{
        self,
        physical::{self, Physical},
    },
    drivers::serial::Serial,
};
use core::fmt::Write;
use deados_kernel::memory::Protection;

pub(super) unsafe fn recover_page_fault(fault: arch::faults::PageFault) -> bool {
    // CPL3 entry proves no kernel Rust borrower is live; IF stays clear and
    // this single CPU cannot schedule until the interrupted instruction resumes.
    let world = unsafe { &mut *(&raw mut WORLD).cast::<World>() };
    world.account_cpu(1);
    let Ok(current) = world.scheduler.current_context_mut() else {
        return false;
    };
    let slot = current.slot;
    let a = &mut world
        .processes
        .inspect_mut(world.process_refs[slot].as_ref().unwrap())
        .unwrap()
        .accounting;
    a.faults = a.faults.saturating_add(1);
    let task = world.task(slot);
    let space = task.space.as_ref().unwrap();
    let root = space.root();
    if physical::current_root() != root
        || !space.permits(fault.rip, 1, deados_kernel::memory::Access::Execute)
        || !space.permits(
            deados_kernel::process::startup::TEB + 16,
            8,
            deados_kernel::memory::Access::Write,
        )
    {
        return false;
    }
    let Some(page) = task
        .stack
        .growth_page(fault.address, fault.error, fault.rsp)
    else {
        return false;
    };
    let mapped = world.edit_space(slot, |editor| {
        editor.map(page, Protection::ReadWrite, &[], &mut Physical)
    });
    if mapped.is_err() {
        unsafe {
            physical::activate(root);
        }
        return false;
    }
    world
        .task_mut(slot)
        .stack
        .committed(page)
        .expect("adjacent stack commit");
    physical::write_user(
        world.task(slot).space.as_ref().unwrap(),
        deados_kernel::process::startup::TEB + 16,
        &page.to_le_bytes(),
    )
    .expect("prevalidated retained TEB stack limit");
    // Finish physical-alias writes under the permanent kernel root, then
    // restore the faulting root before retrying the interrupted instruction.
    unsafe {
        physical::activate(root);
    }
    let _ = writeln!(
        Serial::emergency(),
        "deados: stack grown pid={} page={page:#x}",
        world.pids[slot]
    );
    world.account_cpu(2);
    true
}
