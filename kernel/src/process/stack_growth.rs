//! Demand-zero and stack policy for the stopped, faulting desktop thread.
use super::{Held, World};
use crate::{
    arch::{
        self,
        physical::{self, Physical},
    },
    drivers::serial::Serial,
};
use core::fmt::Write;
use deados_kernel::memory::{Access, PageCause, Protection};

pub(super) unsafe fn recover_page_fault(fault: arch::faults::PageFault) -> bool {
    // BSP CPL3 entry proves no kernel Rust borrower is live; IF stays clear.
    // Recovery changes only this thread and its mappings; each edit parks
    // the AP slices that share the root. Disposition stops every AP.
    let mut held = Held::owner();
    let world = held.world();
    world.reap_users();
    world.account_cpu(1);
    let slot = world.scheduler.current_context_mut().unwrap().slot;
    let root = world.task(slot).space.as_ref().unwrap().root();
    physical::leave_user_root(root);
    let recovered = world.recover_user_fault(fault);
    if recovered {
        world.account_cpu(2);
        world.launch_users();
    }
    unsafe { physical::activate(root) };
    recovered
}

impl World {
    pub(super) fn recover_user_fault(&mut self, fault: arch::faults::PageFault) -> bool {
        let world = self;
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
        // Present user-write violations on COW leaves consume the charge
        // reserved when mapping. A joined AP may already have copied this
        // page, so a stale fault on an already private alias also resumes.
        let cause = fault.cause();
        if cause == PageCause::ReadOnly && space.is_copy_view(fault.address) {
            return world
                .edit_space(slot, |editor| {
                    editor.materialize(fault.address, Access::Write, &mut Physical)
                })
                .is_ok();
        }
        // A joined AP may have already privatized or trimmed an image
        // alias before its deferred write fault is delivered. Recheck the
        // current image backing rather than assuming it's still present.
        // A normal nonpresent access, or a stale image write fault, may
        // resolve a permitted leaf. Genuine read-only/NX faults stay denied.
        let missing = match cause {
            PageCause::Missing(access) => Some(access),
            PageCause::ReadOnly if task.regions.in_image(fault.address) => Some(Access::Write),
            PageCause::ReadOnly | PageCause::Denied => None,
        };
        if let Some(access) = missing {
            if space.permits(fault.address, 1, access) {
                if space.disk_pending(fault.address) {
                    return world.page_in_private(slot, fault.address, access).is_ok();
                }
                if space.is_image_pending(fault.address) {
                    return world
                        .resolve_image_page(slot, fault.address, access)
                        .is_ok();
                }
                if space.image_data_pending(fault.address).is_some() {
                    let page = fault.address & !4095;
                    return world
                        .resolve_image_data(
                            slot,
                            fault.address,
                            access,
                            page.saturating_sub(4096),
                            page.saturating_add(8192),
                        )
                        .is_ok();
                }
                if space.is_section_pending(fault.address) {
                    return world
                        .resolve_section_page(slot, fault.address, access)
                        .is_ok();
                }
                if access == Access::Write && space.image_copy(fault.address).is_some() {
                    let page = fault.address & !4095;
                    return world
                        .resolve_image_copy(
                            slot,
                            fault.address,
                            page.saturating_sub(4096),
                            page.saturating_add(8192),
                        )
                        .is_ok();
                }
                // A joined AP can report a stale nonpresent write after a
                // different processor attached the read-only COW leaf.
                if !space.is_demand(fault.address)
                    && !(access == Access::Write && space.is_copy_view(fault.address))
                {
                    return space.translate(fault.address, access).is_some();
                }
                // A demand-zero leaf only becomes present, so AP slices of
                // this process keep running. Other backings take the
                // general path, which parks them first.
                match world.materialize_demand(slot, fault.address, access) {
                    Ok(true) => return true,
                    Ok(false) => {}
                    Err(_) => return false,
                }
                return world
                    .edit_space(slot, |editor| {
                        editor.materialize(fault.address, access, &mut Physical)
                    })
                    .is_ok();
            }
        }
        // NT_TIB.StackLimit is pointer-sized. Upper register halves are
        // undefined after 32-bit code, so compare only the 32-bit IP/SP.
        let (limit, width, pc, sp) = if task.layout == deados_kernel::memory::UserLayout::Compat32 {
            (teb + 8, 4, fault.pc & 0xffff_ffff, fault.sp & 0xffff_ffff)
        } else {
            (teb + 16, 8, fault.pc, fault.sp)
        };
        if !space.permits(pc, 1, deados_kernel::memory::Access::Execute)
            || !space.permits(limit, width, deados_kernel::memory::Access::Write)
        {
            return false;
        }
        let Some(page) = stack.growth_page(fault.address, cause, sp) else {
            return false;
        };
        let mapped = world.edit_space(slot, |editor| {
            editor.map(page, Protection::ReadWrite, &[], &mut Physical)
        });
        if mapped.is_err() {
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
            limit,
            &page.to_le_bytes()[..width as usize],
        )
        .expect("prevalidated retained TEB stack limit");
        if crate::init::trace_vm() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: stack grown pid={} page={page:#x}",
                world.pids[slot]
            );
        }
        true
    }
}
