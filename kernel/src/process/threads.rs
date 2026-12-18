//! Thread lifetime and per-thread stack/TEB ownership in a shared process root.
//! The BSP owns dispatch and address-space changes; APs may execute sealed
//! user slices and must join before thread or mapping retirement.
//! See NOTICE.md for LiberNT scheduling and process/thread design references.
use super::*;
use deados_kernel::memory::Access;
use deados_kernel::process::{StackLayout, stack::Stack};
use deados_kernel::process::startup::{self, ThreadStartup32};

const NO_MEMORY: u32 = 0xc000009a;
const INVALID: u32 = 0xc000000d;
const ACCESS_VIOLATION: u32 = 0xc0000005;
const UNSUPPORTED: u32 = 0xc00000bb;
const THREAD_SET_CONTEXT: u32 = 0x10;

fn stack_layout(default: StackLayout, bytes: u64, flags: u64) -> Result<StackLayout, u32> {
    const RESERVATION: u64 = 0x10000;
    if flags & !(RESERVATION | 4) != 0 {
        return Err(UNSUPPORTED);
    }
    let layout =
        deados_kernel::process::stack::thread_layout(default, bytes, flags & RESERVATION != 0)
            .map_err(|_| INVALID)?;
    if layout.reserve > 64 * 1024 * 1024 {
        return Err(NO_MEMORY);
    }
    Ok(layout)
}

impl World {
    pub(crate) fn queue_user_apc(
        &mut self,
        slot: usize,
        handle: u64,
        callback: u64,
        data: u64,
    ) -> Result<(), u32> {
        let process_ref = self.process_refs[slot].as_ref().unwrap();
        let tid = if handle == u64::MAX - 1 {
            self.scheduler.current().unwrap()
        } else {
            let handle = u32::try_from(handle).map_err(|_| 0xc0000008u32)?;
            let book = self.processes.inspect(process_ref).unwrap().handles();
            let reference = book
                .reference(Handle::from_raw(handle), THREAD_SET_CONTEXT)
                .map_err(|error| {
                    if error == deados_kernel::objects::Error::AccessDenied {
                        0xc0000022u32
                    } else {
                        0xc0000008u32
                    }
                })?;
            let thread = self
                .thread_objects
                .inspect(reference)
                .map_err(|_| 0xc0000024u32)?;
            if &thread.process != process_ref {
                return Err(UNSUPPORTED);
            }
            if thread.exit.is_some() {
                return Err(0xc000004bu32);
            }
            thread.id
        };
        if !self.task(slot).layout.contains(callback, 1) {
            return Err(INVALID);
        }
        self.check_apc_capacity(tid)?;
        let task = self.scheduler.context_mut(tid).expect("live APC target");
        let entry = task
            .user_apcs
            .iter_mut()
            .find(|entry| entry.is_none())
            .ok_or(NO_MEMORY)?;
        *entry = Some(abi::ApcDelivery {
            routine: abi::UserApc { callback, data },
            kind: 1,
            ..Default::default()
        });
        Ok(())
    }

    pub(crate) fn receive_user_apc(&mut self, slot: usize, output: u64, extended: bool) -> Result<u32, u32> {
        let Some(apc) = self.scheduler.current_context_mut().unwrap().user_apcs[0] else {
            return Ok(0);
        };
        if extended {
            self.write(slot, output, &apc)
        } else if apc.kind == 1 {
            self.write(slot, output, &apc.routine)
        } else {
            return Err(UNSUPPORTED);
        }.map_err(|_| ACCESS_VIOLATION)?;
        let queue = &mut self.scheduler.current_context_mut().unwrap().user_apcs;
        queue.copy_within(1.., 0);
        queue[USER_APC_SLOTS - 1] = None;
        Ok(1)
    }

    /// Block while another thread owns the process loader. The transaction
    /// end wakes the waiter, which retries its loader operation.
    pub(crate) fn wait_for_loader(&mut self, slot: usize) {
        let tid = self.scheduler.current().unwrap();
        let busy = self.loader_waits(slot, tid);
        let task = self.scheduler.current_context_mut().unwrap();
        task.registers.rax = 0;
        if busy {
            task.pending = Some(Pending::Loader);
            self.scheduler.wait_current(u64::from(tid.raw())).unwrap();
        }
    }

    pub(crate) fn create_thread(&mut self, slot: usize, address: u64, mask: u64) -> Result<u32, u32> {
        let request: abi::ThreadStart = self.read(slot, address).map_err(|_| ACCESS_VIOLATION)?;
        let runtime = self.task(slot);
        let compat = runtime.layout == deados_kernel::memory::UserLayout::Compat32;
        let teb_bytes = if compat { startup::TEB_BYTES32 } else { startup::TEB_BYTES64 };
        let space = runtime.space.as_ref().unwrap();
        if !space.permits(request.wrapper, 1, Access::Execute)
            || !space.permits(request.entry, 1, Access::Execute)
            || (request.tid != 0 && !space.permits(request.tid, 4, Access::Write))
        {
            return Err(ACCESS_VIOLATION);
        }
        // The worker comparison uses the image's unrounded defaults, before
        // applying allocation granularity or the WOW64 primary stack floor.
        let image = &self.modules[slot].get(0).ok_or(INVALID)?.file;
        let defaults = StackLayout {
            reserve: image.stack_reserve,
            commit: image.stack_commit.max(4096),
        };
        let layout = stack_layout(defaults, request.stack_bytes, request.flags)?;
        let mut regions = runtime.regions.clone();
        let tls_extent = runtime.static_tls.range(layout.reserve + teb_bytes as u64);
        let mut region = regions
            .choose_image(if compat { 0x50000000 } else { 0x800000000 }, tls_extent.end)
            .map_err(|_| NO_MEMORY)?;
        region.kind = deados_kernel::memory::RegionKind::Stack;
        region.allocation_protection = Protection::ReadWrite;
        regions.insert(region).map_err(|_| NO_MEMORY)?;
        let index = self
            .live_threads
            .iter()
            .position(Option::is_none)
            .ok_or(NO_MEMORY)?;
        let reference = self.process_refs[slot].as_ref().unwrap();
        let process = self.processes.inspect(reference).unwrap();
        if process.handles().available() == 0 || self.thread_objects.statistics().objects == THREAD_OBJECTS {
            return Err(NO_MEMORY);
        }
        // A zero service argument inherits the process mask. Validate the
        // requested group-zero subset before mapping or publishing a thread.
        if mask & !process.affinity() != 0 {
            return Err(INVALID);
        }
        let affinity = if mask == 0 { process.affinity() } else { mask };
        let level = process.priority_class().base();
        let token = process.token().clone();
        let dacl=*process.token_default_dacl();
        let pid = process.id().raw();
        let stack = Stack::new(region.base, layout).map_err(|_| INVALID)?;
        let teb = region.base + layout.reserve;
        const _: () = assert!(startup::TEB_BYTES32 == startup::TEB_BYTES64);
        let mut teb_image = [0u8; startup::TEB_BYTES64];
        let tls = if tls_extent.is_empty() { 0 } else { region.base + tls_extent.start };
        if compat {
            startup::build_teb32(ThreadStartup32 {
                teb,
                peb: runtime.peb,
                stack_base: region.base,
                stack_limit: stack.limit(),
                stack_top: teb,
                process_id: pid,
                thread_id: 1, // Patched with the allocated ID before the thread runs.
            }, &mut teb_image).map_err(|_| INVALID)?;
            let field = startup::TEB32_STATIC_TLS;
            teb_image[field..field + 4].copy_from_slice(&(tls as u32).to_le_bytes());
        } else {
            for (field, value) in [
                (0, u64::MAX),
                (8, teb),
                (16, stack.limit()),
                (0x30, teb),
                (0x40, u64::from(pid)),
                (startup::TEB64_STATIC_TLS, tls),
                (0x60, runtime.peb),
            ] {
                teb_image[field..field + 8].copy_from_slice(&value.to_le_bytes());
            }
        }
        self.edit_space(slot, |editor| {
            let result = (|| {
                for address in (stack.limit()..teb).step_by(4096) {
                    editor.map(address, Protection::ReadWrite, &[], &mut Physical)?;
                }
                for (page, source) in teb_image[..teb_bytes].chunks_exact(4096).enumerate() {
                    editor.map(teb + (page * 4096) as u64, Protection::ReadWrite, source, &mut Physical)?;
                }
                for offset in tls_extent.step_by(4096) {
                    editor.map(region.base + offset, Protection::ReadWrite, &[], &mut Physical)?;
                }
                Ok(())
            })();
            if result.is_err() {
                editor
                    .unmap_range(region.base, region.bytes)
                    .expect("thread mapping rollback");
            }
            result
        })
        .map_err(|_| NO_MEMORY)?;
        self.task_mut(slot).regions = regions;
        let registers = if compat {
            let stack = teb - 12;
            self.write(slot, stack, &[0u32, request.entry as u32, request.parameter as u32])
                .expect("committed i386 thread entry stack");
            Context::new32(request.wrapper as u32, stack as u32)
        } else {
            let mut context = Context::new(request.wrapper, teb - 40);
            context.rcx = request.entry;
            context.rdx = request.parameter;
            context
        };
        let task = Task {
            registers,
            teb,
            tls_vector: tls,
            primary: false,
            auxiliary_queue: false,
            last_message: 0,
            stack,
            slot,
            pending: None,
            affinity,
            deferred: None,
            error_mode: 0,
            execution_state: Default::default(),
            user_apcs: [None; USER_APC_SLOTS],
            tls_expansion: [0; EXPANSION_SLOTS],
        };
        let reference = self.process_refs[slot].as_ref().unwrap();
        let tid = match self
            .scheduler
            .spawn(&mut self.processes, reference, task, level)
        {
            Ok(tid) => tid,
            Err(_) => {
                self.free_thread_region(slot, teb, false);
                return Err(NO_MEMORY);
            }
        };
        if request.flags & 4 != 0 {
            self.scheduler.suspend(tid).expect("new suspended thread");
        }
        // The scheduler and the thread object independently retain the process.
        let retained = match self.processes.retain(reference) {
            Ok(reference) => reference,
            Err(_) => {
                self.cancel_thread(slot, tid, teb);
                return Err(NO_MEMORY);
            }
        };
        let object = match self.thread_objects.create(ThreadObject {
            id: tid,
            process: retained,
            owner: token.user(),
            level:token.integrity(),
            dacl,
            exit: None,
            priority: 0,
            boost_disabled: false,
            description: [0; deados_abi::THREAD_DESCRIPTION_UNITS],
            memory_priority: None,
            last_status: 0,
            created: self.clock.file_time().unwrap_or(0) as u64,
            exited: 0,
            ticks: [0; 2],
        }) {
            Ok(reference) => reference,
            Err((_, thread)) => {
                self.release_thread(thread);
                self.cancel_thread(slot, tid, teb);
                return Err(NO_MEMORY);
            }
        };
        let reference = self.process_refs[slot].as_ref().unwrap();
        let result = self
            .processes
            .inspect_mut(reference)
            .unwrap()
            .handles_mut()
            .publish_created(self.thread_objects,&object);
        let handle = match result {
            Ok(handle) => handle,
            Err(_) => {
                let thread = self.thread_objects.release(object).unwrap().unwrap();
                self.release_thread(thread);
                self.cancel_thread(slot, tid, teb);
                return Err(NO_MEMORY);
            }
        };
        if compat {
            self.write(slot, teb + 0x24, &tid.raw()).expect("new i386 TEB mapping");
        } else {
            self.write(slot, teb + 0x48, &u64::from(tid.raw())).expect("new AMD64 TEB mapping");
        }
        if request.tid != 0 {
            self.write(slot, request.tid, &tid.raw())
                .expect("captured output mapping");
        }
        self.live_threads[index] = Some(LiveThread {
            impersonation:None,
            tid,
            slot,
            reference: object,
        });
        Ok(handle.raw())
    }

    fn cancel_thread(&mut self, slot: usize, tid: ThreadId, teb: u64) {
        self.scheduler
            .terminate(&mut self.processes, tid, NO_MEMORY as i32)
            .unwrap();
        let retired = self.scheduler.reap(&mut self.processes, tid).unwrap();
        assert!(retired.final_process.is_none());
        self.free_thread_region(slot, teb, false);
    }

    fn free_thread_region(&mut self, slot: usize, teb: u64, primary: bool) {
        // The original startup mapping contains the process PEB and parameters.
        // Do not retire it until the last thread has stopped.
        if primary {
            let base = self.task(slot).primary_stack;
            let bytes = self.task(slot).stack_layout.reserve;
            self.edit_space(slot, |editor| editor.unmap_range(base, bytes))
                .expect("primary stack retirement");
            self.task_mut(slot)
                .regions
                .release_image(base)
                .expect("primary stack reservation");
            return;
        }
        let region = self
            .task(slot)
            .regions
            .containing(teb, 4096)
            .expect("thread reservation");
        self.edit_space(slot, |editor| editor.unmap_range(region.base, region.bytes))
            .expect("thread stack/TEB retirement");
        self.task_mut(slot)
            .regions
            .release_image(region.base)
            .expect("thread reservation");
    }

    pub(super) fn retire_thread(&mut self, index: usize, status: i32) {
        let live = self.live_threads[index].take().unwrap();
        self.cancel_thread_apcs(live.tid);
        if let Some(token)=live.impersonation{
            self.primary_tokens.release(token).expect("live impersonation token");
        }
        self.scheduler
            .terminate(&mut self.processes, live.tid, status)
            .unwrap();
        let retired = self.scheduler.reap(&mut self.processes, live.tid).unwrap();
        assert!(retired.final_process.is_none());
        self.power.release_execution_state(retired.context.execution_state, self.clock.milliseconds());
        // A terminated waiter releases its counted object references; a
        // mutex owner death abandons every mutex it still owns.
        self.abandon_mutexes(live.tid);
        self.release_loader_thread(live.slot, live.tid);
        if let Some(Pending::Wait(request)) = retired.context.pending {
            self.release_wait(request);
        }
        // Reap the context before freeing its TEB or stack. The process root
        // is retained separately, including when the primary thread exits.
        if self.thread_count(live.slot) != 0 {
            self.free_thread_region(live.slot, retired.context.teb, retired.context.primary);
        }
        let thread = self.thread_objects.inspect_mut(&live.reference).unwrap();
        assert_eq!(thread.id, live.tid);
        thread.exit = Some(status);
        thread.exited = self.clock.file_time().unwrap_or(0) as u64;
        if let Some(thread) = self.thread_objects.release(live.reference).unwrap() {
            self.release_thread(thread);
        }
        if self.threads[live.slot] == Some(live.tid) {
            self.threads[live.slot] = self
                .live_threads
                .iter()
                .flatten()
                .find(|t| t.slot == live.slot)
                .map(|t| t.tid);
        }
    }

    pub(crate) fn exit_thread(&mut self, slot: usize, status: i32) {
        let tid = self.scheduler.current().unwrap();
        if self.thread_count(slot) == 1 {
            self.exit(slot, status);
            return;
        }
        self.exit_one_thread(slot, tid, status);
    }

    pub(crate) fn terminate_thread_handle(
        &mut self,
        slot: usize,
        handle: u64,
        status: i32,
    ) -> Result<(), u32> {
        let handle = u32::try_from(handle).map_err(|_| 0xc0000008u32)?;
        let process = self.processes.inspect(self.process_refs[slot].as_ref().unwrap()).unwrap();
        let reference = process.handles().reference(Handle::from_raw(handle), 1)
            .map_err(|e| if e == deados_kernel::objects::Error::AccessDenied {
                0xc0000022u32
            } else {
                0xc0000008u32
            })?;
        let thread = self.thread_objects.inspect(reference).map_err(|_| 0xc0000024u32)?;
        if thread.exit.is_some() {
            return Err(0xc000004b);
        }
        let tid = thread.id;
        // Only this process's address space is active for GUI and TEB teardown.
        if !self.live_threads.iter().flatten().any(|t| t.slot == slot && t.tid == tid) {
            return Err(UNSUPPORTED);
        }
        if self.scheduler.current() == Some(tid) {
            self.exit_thread(slot, status);
        } else {
            self.exit_one_thread(slot, tid, status);
        }
        Ok(())
    }

    fn exit_one_thread(&mut self, slot: usize, tid: ThreadId, status: i32) {
        // A worker can own the GUI queue while the primary thread waits.
        let primary = self.task(slot).gui_thread == Some(tid);
        let route = if primary { 0 } else { tid.raw() };
        self.restore_scanout();
        self.gui.retire_queue(self.pids[slot], route);
        self.retire_properties();
        if primary {
            self.task_mut(slot).gui_thread = None;
            self.present_desktop();
        }
        let index = self
            .live_threads
            .iter()
            .position(|t| t.as_ref().is_some_and(|t| t.tid == tid))
            .unwrap();
        self.retire_thread(index, status);
    }

    pub(crate) fn suspend_resume(
        &mut self,
        slot: usize,
        handle: u64,
        suspend: bool,
    ) -> Result<u32, u32> {
        let tid = if handle == u64::MAX - 1 {
            self.scheduler.current().unwrap()
        } else {
            let handle = u32::try_from(handle).map_err(|_| 0xc0000008u32)?;
            let process = self
                .processes
                .inspect(self.process_refs[slot].as_ref().unwrap())
                .unwrap();
            let reference = process
                .handles()
                .reference(Handle::from_raw(handle), 2)
                .map_err(|e| {
                    if e == deados_kernel::objects::Error::AccessDenied {
                        0xc0000022u32
                    } else {
                        0xc0000008u32
                    }
                })?;
            let thread = self
                .thread_objects
                .inspect(reference)
                .map_err(|_| 0xc0000024u32)?;
            if thread.exit.is_some() {
                return Err(0xc000004bu32);
            }
            thread.id
        };
        let result = if suspend {
            self.scheduler.suspend(tid)
        } else {
            let previous = self.scheduler.resume(tid);
            if previous == Ok(1) {
                if let Some(child) = self.threads.iter().position(|id| *id == Some(tid)) {
                    let runtime = self.task_mut(child);
                    runtime.startup_suspended = false;
                    // The reservation remains owned by the child.
                    runtime.startup_data = None;
                    runtime.startup_reservation = None;
                }
            }
            previous
        };
        result.map(u32::from).map_err(|e| {
            if e == deados_kernel::executive::Error::SuspendLimit {
                0xc000004a
            } else {
                0xc000000d
            }
        })
    }

    pub(crate) fn thread_execution_state(&mut self, flags: u32) -> u32 {
        let current = self.scheduler.current_context_mut().unwrap();
        self.power
            .set_execution_state(&mut current.execution_state, flags, self.clock.milliseconds())
            .unwrap_or_else(|error| error)
    }

    pub(crate) fn process_priority(
        &mut self,
        slot: usize,
        handle: u64,
        request: Option<u32>,
    ) -> Result<u32, u32> {
        let Some(flags) = request else {
            let reference = self.process_reference(slot, handle, 0x400 | 0x1000)?;
            return Ok(self.processes.inspect(reference).unwrap().priority_class() as u32);
        };
        if flags & (0x100000 | 0x200000) != 0 {
            return Err(UNSUPPORTED);
        }
        let class = PriorityClass::from_flags(flags).ok_or(INVALID)?;
        let reference = self.process_reference(slot, handle, 0x200)?;
        let pid = self.processes.inspect(reference).unwrap().id();
        let target = self.process_refs.iter().position(|p| p.as_ref() == Some(reference));

        // The caller's handle table may itself live in the process store.
        // Resolve by stable identity, including after the desktop slot retires.
        self.processes
            .bodies_mut()
            .find(|process| process.id() == pid)
            .expect("referenced process")
            .set_priority_class(class);
        if let Some(target) = target {
            // Live entries retain their thread objects and scheduler contexts
            // through suspension and waits. Dispatch resumes after this update.
            for live in self.live_threads.iter().flatten().filter(|t| t.slot == target) {
                let thread = self.thread_objects.inspect(&live.reference).unwrap();
                let level = class.thread_level(thread.priority).expect("valid relative priority");
                self.scheduler.set_priority(live.tid, level).expect("live thread");
            }
        }
        Ok(0)
    }

    pub(crate) fn thread_priority(
        &mut self,
        slot: usize,
        handle: u64,
        new: Option<i32>,
    ) -> Result<i32, u32> {
        let (tid, priority, exited, class) = {
            let reference = if handle == u64::MAX - 1 {
                let current = self.scheduler.current().unwrap();
                &self
                    .live_threads
                    .iter()
                    .flatten()
                    .find(|t| t.tid == current)
                    .unwrap()
                    .reference
            } else {
                let handle = Handle::from_raw(u32::try_from(handle).map_err(|_| 0xc0000008u32)?);
                let process = self
                    .processes
                    .inspect(self.process_refs[slot].as_ref().unwrap())
                    .unwrap();
                let book = process.handles();
                let reference = book.reference(handle, 0).map_err(|_| 0xc0000008u32)?;
                if self.thread_objects.inspect(reference).is_err() {
                    return Err(0xc0000024);
                }
                let granted = book.granted_access(handle).unwrap();
                let any_right = if new.is_some() {
                    0x20 | 0x400
                } else {
                    0x40 | 0x800
                };
                if granted & any_right == 0 {
                    return Err(0xc0000022);
                }
                reference
            };
            let thread = self.thread_objects.inspect(reference).unwrap();
            let class = self.processes.inspect(&thread.process).unwrap().priority_class();
            (thread.id, thread.priority, thread.exit.is_some(), class)
        };
        if let Some(new) = new {
            if matches!(new, 0x10000 | 0x20000) {
                return Err(UNSUPPORTED);
            }
            let level = class.thread_level(new).ok_or(INVALID)?;
            if exited {
                return Err(0xc000004b);
            }
            self.scheduler
                .set_priority(tid, level)
                .map_err(|_| INVALID)?;
            let entry = self
                .live_threads
                .iter()
                .flatten()
                .find(|t| t.tid == tid)
                .unwrap();
            self.thread_objects
                .inspect_mut(&entry.reference)
                .unwrap()
                .priority = new;
        }
        Ok(priority)
    }

    // Use the scheduler's TEB address, never the user-writable TIB self pointer.
    // All threads are stopped while these resident TEB cells are checked and
    // cleared. Do not release an index if any cell is inaccessible.
    fn clear_base_tls(&mut self, slot: usize, offset: u64, width: usize) -> Result<(), u32> {
        let mut cells = [0; THREAD_SLOTS];
        let mut count = 0;
        for entry in self.live_threads.iter().flatten().filter(|t| t.slot == slot) {
            cells[count] = self.scheduler.context(entry.tid).unwrap().teb + offset;
            count += 1;
        }
        for &cell in &cells[..count] {
            self.prepare_user_write(slot, cell, width as u64).map_err(|_| ACCESS_VIOLATION)?;
        }
        for &cell in &cells[..count] {
            self.copy_to_user(slot, cell, &[0; 8][..width]).map_err(|_| ACCESS_VIOLATION)?;
        }
        Ok(())
    }

    /// Process-allocated dynamic TLS index, thread-owned opaque pointer value.
    /// This is separate from PE static TLS and loader callbacks.
    pub(crate) fn tls_call(
        &mut self,
        slot: usize,
        operation: u64,
        index: u64,
        value: u64,
    ) -> Result<u32, u32> {
        let index = if operation == 5 {
            self.task(slot).tls_mask.iter().enumerate().find_map(|(word, &bits)| {
                (bits != u64::MAX).then(|| word * 64 + bits.trailing_ones() as usize)
            }).ok_or(NO_MEMORY)?
        } else {
            usize::try_from(index).ok().filter(|&i| i < TLS_SLOTS).ok_or(INVALID)?
        };
        let bit = 1u64 << (index % 64);
        let allocated = self.task(slot).tls_mask[index / 64] & bit != 0;
        let (base, width) = match self.task(slot).layout {
            deados_kernel::memory::UserLayout::Native64 => (startup::TEB64_TLS_SLOTS, 8),
            deados_kernel::memory::UserLayout::Compat32 => (startup::TEB32_TLS_SLOTS, 4),
        };
        let offset = (base + index * width) as u64;
        let expansion = index.checked_sub(startup::BASE_TLS_SLOTS);
        match operation {
            5 => {
                if expansion.is_none() {
                    self.clear_base_tls(slot, offset, width)?;
                }
                self.task_mut(slot).tls_mask[index / 64] |= bit;
                return Ok(index as u32);
            }
            6 => {
                if !allocated {
                    return Err(INVALID);
                }
                if let Some(i) = expansion {
                    for entry in self.live_threads.iter().flatten().filter(|t| t.slot == slot) {
                        self.scheduler.context_mut(entry.tid).unwrap().tls_expansion[i] = 0;
                    }
                } else {
                    self.clear_base_tls(slot, offset, width)?;
                }
                self.task_mut(slot).tls_mask[index / 64] &= !bit;
            }
            7 => {
                // The documented fast base slots return NULL even after free.
                let task = self.scheduler.current_context_mut().unwrap();
                let data = if let Some(i) = expansion {
                    if !allocated { return Err(INVALID); }
                    task.tls_expansion[i]
                } else {
                    let cell = task.teb + offset;
                    let mut bytes = [0; 8];
                    self.capture_user(slot, cell, &mut bytes[..width]).map_err(|_| ACCESS_VIOLATION)?;
                    u64::from_le_bytes(bytes)
                };
                self.write(slot, value, &data)
                    .map_err(|_| ACCESS_VIOLATION)?;
            }
            8 => {
                if !allocated {
                    return Err(INVALID);
                }
                let task = self.scheduler.current_context_mut().unwrap();
                if let Some(i) = expansion {
                    task.tls_expansion[i] = value;
                } else {
                    let cell = task.teb + offset;
                    self.copy_to_user(slot, cell, &value.to_le_bytes()[..width])
                        .map_err(|_| ACCESS_VIOLATION)?;
                }
            }
            _ => return Err(INVALID),
        }
        Ok(0)
    }

    pub(crate) fn thread_status(&self, slot: usize, handle: u64) -> Result<u32, u32> {
        if handle == u64::MAX - 1 {
            return Ok(259);
        }
        let handle = u32::try_from(handle).map_err(|_| 0xc0000008u32)?;
        let process = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        // THREAD_QUERY_LIMITED_INFORMATION
        let reference = process
            .handles()
            .reference(Handle::from_raw(handle), 0x800)
            .map_err(|error| {
                if error == deados_kernel::objects::Error::AccessDenied {
                    0xc0000022u32
                } else {
                    0xc0000008u32
                }
            })?;
        let thread = self
            .thread_objects
            .inspect(reference)
            .map_err(|_| 0xc0000024u32)?;
        Ok(thread.exit.map_or(259, |status| status as u32))
    }
}
