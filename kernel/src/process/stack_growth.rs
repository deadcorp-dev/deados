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
    // BSP CPL3 entry proves no kernel Rust borrower is live; IF stays clear.
    // Join AP user slices before inspecting or changing their shared mappings.
    let world = unsafe { &mut *(&raw mut WORLD).cast::<World>() };
    world.stop_users();
    world.account_cpu(1);
    let Ok(current) = world.scheduler.current_context_mut() else {
        return false;
    };
    let (slot, teb, stack) = (current.slot, current.teb, current.stack);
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
        || !space.permits(teb + 16, 8, deados_kernel::memory::Access::Write)
    {
        return false;
    }
    let Some(page) = stack.growth_page(fault.address, fault.error, fault.rsp) else {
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
        .scheduler
        .current_context_mut()
        .unwrap()
        .stack
        .committed(page)
        .expect("adjacent stack commit");
    physical::write_user(
        world.task(slot).space.as_ref().unwrap(),
        teb + 16,
        &page.to_le_bytes(),
    )
    .expect("prevalidated retained TEB stack limit");
    let _ = writeln!(
        Serial::emergency(),
        "deados: stack grown pid={} page={page:#x}",
        world.pids[slot]
    );
    world.scheduler.current_context_mut().unwrap().bsp_only =
        teb == deados_kernel::process::startup::TEB;
    world.account_cpu(2);
    // Complete all memory edits before any secondary CPU re-enters CPL3.
    world.launch_users();
    unsafe { physical::activate(root) };
    true
}
