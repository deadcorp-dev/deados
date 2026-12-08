//! Thread lifetime and per-thread stack/TEB ownership in a shared process root.
//! The BSP owns dispatch and address-space changes; APs may execute sealed
//! user slices and must join before thread or mapping retirement.
//! See NOTICE.md for LiberNT scheduling and process/thread design references.
use super::*;
use deados_kernel::memory::Access;
use deados_kernel::process::{StackLayout, stack::Stack};

const NO_MEMORY: u32 = 0xc000009a;
const INVALID: u32 = 0xc000000d;
const ACCESS_VIOLATION: u32 = 0xc0000005;
const UNSUPPORTED: u32 = 0xc00000bb;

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
    pub(crate) fn create_thread(&mut self, slot: usize, address: u64) -> Result<u32, u32> {
        let request: abi::ThreadStart = self.read(slot, address).map_err(|_| ACCESS_VIOLATION)?;
        let runtime = self.task(slot);
        let space = runtime.space.as_ref().unwrap();
        if !space.permits(request.wrapper, 1, Access::Execute)
            || !space.permits(request.entry, 1, Access::Execute)
            || (request.tid != 0 && !space.permits(request.tid, 4, Access::Write))
        {
            return Err(ACCESS_VIOLATION);
        }
        let layout = stack_layout(runtime.stack_layout, request.stack_bytes, request.flags)?;
        let mut regions = runtime.regions.clone();
        let mut region = regions
            .choose_image(0x800000000, layout.reserve + 4096)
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
        if process.handles().available() == 0 || self.thread_objects.statistics().objects == 64 {
            return Err(NO_MEMORY);
        }
        let affinity = process.affinity();
        let token = process.token().clone();
        let pid = process.id().raw();
        let stack = Stack::new(region.base, layout).map_err(|_| INVALID)?;
        let teb = region.base + layout.reserve;
        let mut teb_page = [0u8; 4096];
        for (field, value) in [
            (0, u64::MAX),
            (8, teb),
            (16, stack.limit()),
            (0x30, teb),
            (0x40, u64::from(pid)),
            (0x60, deados_kernel::process::startup::BASE),
        ] {
            teb_page[field..field + 8].copy_from_slice(&value.to_le_bytes());
        }
        self.edit_space(slot, |editor| {
            let result = (|| {
                for address in (stack.limit()..teb).step_by(4096) {
                    editor.map(address, Protection::ReadWrite, &[], &mut Physical)?;
                }
                editor.map(teb, Protection::ReadWrite, &teb_page, &mut Physical)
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
        let mut registers = Context::new(request.wrapper, teb - 40);
        registers.rcx = request.entry;
        registers.rdx = request.parameter;
        let task = Task {
            registers,
            teb,
            stack,
            slot,
            pending: None,
            affinity,
            deferred: None,
            terminal: None,
            error_mode: 0,
            tls: [0; TLS_SLOTS],
        };
        let reference = self.process_refs[slot].as_ref().unwrap();
        let tid = match self
            .scheduler
            .spawn(&mut self.processes, reference, task, 8)
        {
            Ok(tid) => tid,
            Err(_) => {
                self.free_thread_region(slot, teb);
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
            exit: None,
            priority: 0,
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
            .open(
                &mut self.thread_objects,
                &object,
                &token,
                0x1fffff,
                HandleFlags::default(),
            );
        let handle = match result {
            Ok(handle) => handle,
            Err(_) => {
                let thread = self.thread_objects.release(object).unwrap().unwrap();
                self.release_thread(thread);
                self.cancel_thread(slot, tid, teb);
                return Err(NO_MEMORY);
            }
        };
        self.write(slot, teb + 0x48, &u64::from(tid.raw()))
            .expect("new TEB mapping");
        if request.tid != 0 {
            self.write(slot, request.tid, &tid.raw())
                .expect("captured output mapping");
        }
        self.live_threads[index] = Some(LiveThread {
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
        self.free_thread_region(slot, teb);
    }

    fn free_thread_region(&mut self, slot: usize, teb: u64) {
        // The original startup mapping contains the process PEB and parameters.
        // Do not retire it until the last thread has stopped.
        if teb == deados_kernel::process::startup::TEB {
            let bytes = self.task(slot).stack_layout.reserve;
            self.edit_space(slot, |editor| editor.unmap_range(STACK, bytes))
                .expect("primary stack retirement");
            self.task_mut(slot)
                .regions
                .release_image(STACK)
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
        self.scheduler
            .terminate(&mut self.processes, live.tid, status)
            .unwrap();
        let retired = self.scheduler.reap(&mut self.processes, live.tid).unwrap();
        assert!(retired.final_process.is_none());
        // A terminated waiter releases its counted object references; a
        // mutex owner death abandons every mutex it still owns.
        self.abandon_mutexes(live.tid);
        if let Some(Pending::Wait(request)) = retired.context.pending {
            self.release_wait(request);
        }
        // Reap the context before freeing its TEB or stack. The process root
        // is retained separately, including when the primary thread exits.
        if self.thread_count(live.slot) != 0 {
            self.free_thread_region(live.slot, retired.context.teb);
        }
        let thread = self.thread_objects.inspect_mut(&live.reference).unwrap();
        assert_eq!(thread.id, live.tid);
        thread.exit = Some(status);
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
        // The profile has one USER message queue per process. Destroy that
        // owner's windows when its original thread exits; workers are not GUI threads.
        if self.scheduler.context(tid).unwrap().teb == deados_kernel::process::startup::TEB {
            self.gui.remove_owner(self.pids[slot]);
            self.gui.present(&mut self.display, &mut self.cursor);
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
            self.scheduler.resume(tid)
        };
        result.map(u32::from).map_err(|e| {
            if e == deados_kernel::executive::Error::SuspendLimit {
                0xc000004a
            } else {
                0xc000000d
            }
        })
    }

    pub(crate) fn thread_priority(
        &mut self,
        slot: usize,
        handle: u64,
        new: Option<i32>,
    ) -> Result<i32, u32> {
        let (tid, priority, exited) = {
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
            (thread.id, thread.priority, thread.exit.is_some())
        };
        if let Some(new) = new {
            // Only NORMAL_PRIORITY_CLASS is implemented. These are its
            // documented relative levels, not fabricated priority boosts.
            let level = match new {
                -15 => 1,
                -2..=2 => (8 + new) as u8,
                15 => 15,
                0x10000 | 0x20000 => return Err(UNSUPPORTED),
                _ => return Err(INVALID),
            };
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

    /// Process-allocated dynamic TLS index, thread-owned opaque pointer value.
    /// This is separate from PE static TLS and loader callbacks.
    pub(crate) fn tls_call(
        &mut self,
        slot: usize,
        operation: u64,
        index: u64,
        value: u64,
    ) -> Result<u32, u32> {
        if operation == 5 {
            let mask = &mut self.task_mut(slot).tls_mask;
            for (word, bits) in mask.iter_mut().enumerate() {
                if *bits != u64::MAX {
                    let bit = (!*bits).trailing_zeros();
                    *bits |= 1u64 << bit;
                    return Ok(word as u32 * 64 + bit);
                }
            }
            return Err(NO_MEMORY);
        }
        let index = usize::try_from(index)
            .ok()
            .filter(|&i| i < TLS_SLOTS)
            .ok_or(INVALID)?;
        let allocated = self.task(slot).tls_mask[index / 64] & (1u64 << (index % 64)) != 0;
        match operation {
            6 => {
                if !allocated {
                    return Err(INVALID);
                }
                self.task_mut(slot).tls_mask[index / 64] &= !(1u64 << (index % 64));
                for entry in self
                    .live_threads
                    .iter()
                    .flatten()
                    .filter(|t| t.slot == slot)
                {
                    self.scheduler.context_mut(entry.tid).unwrap().tls[index] = 0;
                }
            }
            7 => {
                // The documented fast base slots return NULL even after free.
                if !allocated && index >= 64 {
                    return Err(INVALID);
                }
                let data = self.scheduler.current_context_mut().unwrap().tls[index];
                self.write(slot, value, &data)
                    .map_err(|_| ACCESS_VIOLATION)?;
            }
            8 => {
                if !allocated {
                    return Err(INVALID);
                }
                self.scheduler.current_context_mut().unwrap().tls[index] = value;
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
