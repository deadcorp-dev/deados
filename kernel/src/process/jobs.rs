//! Jobs retain a reference per assigned process independently of open
//! handles. Closing the final handle can schedule exits. Process teardown
//! runs only after the active handle-table transaction has completed.
use super::*;
const INVALID: u32 = 0xc000000d;
const DENIED: u32 = 0xc0000022;
const BAD: u32 = 0xc0000008;
const MEMORY: u32 = 0xc0000017;
const ACTIVE: u32 = 8;
const PROCESS_MEMORY: u32 = 0x100;
const DIE_ON_EXCEPTION: u32 = 0x400;
const KILL: u32 = 0x2000;
const ALL: u32 = 0x1f003f;
// A job snapshot must always hold the full membership. The system-wide
// process limit is independent of this ABI boundary.
fn full(info: &abi::JobSnapshot) -> bool {
    info.active as usize >= info.pids.len()
}

pub(super) struct Job {
    owner: Sid,
    name: [u16; 260],
    info: abi::JobSnapshot,
    ui: u32,
    pub(super) namespace: u64,
}
impl Secured for Job {
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl: None,
        }
    }
    fn mapping(&self) -> GenericMapping {
        GenericMapping {
            read: 0x20004,
            write: 0x2000b,
            execute: 0x120000,
            all: ALL,
        }
    }
    fn valid_access(&self) -> u32 {
        ALL
    }
}
fn accumulate(info: &mut abi::JobSnapshot, a: &deados_kernel::process::Accounting) {
    info.faults = info.faults.saturating_add(a.faults);
    info.time[0] = info.time[0].saturating_add(a.user_ticks);
    info.time[1] = info.time[1].saturating_add(a.kernel_ticks);
}
impl World {
    fn create_job(
        &mut self,
        slot: usize,
        pointer: u64,
        len: u64,
        inherit: u64,
    ) -> Result<u32, u32> {
        if len >= 260 || inherit > 1 {
            return Err(INVALID);
        }
        let mut name = [0u16; 260];
        if len != 0 {
            let bytes = unsafe {
                core::slice::from_raw_parts_mut(name.as_mut_ptr().cast::<u8>(), len as usize * 2)
            };
            self.capture_user(slot, pointer, bytes)
                .map_err(|_| 0xc0000005u32)?;
            if name[..len as usize].contains(&0) || name.contains(&92) {
                return Err(INVALID);
            }
        }
        let caller = self.process_refs[slot].as_ref().unwrap();
        let token = self.effective_token(slot).clone();
        let process = self.processes.inspect_mut(caller).unwrap();
        let existing = self
            .jobs
            .retain_where(|j| len != 0 && j.name == name)
            .map_err(|_| MEMORY)?;
        // Native handles are four-byte aligned. Mark a reopened job in
        // bit zero of this internal result, stripped by the Win32 wrapper.
        let reopened = u32::from(existing.is_some());
        let reference = match existing {
            Some(reference) => reference,
            None => self
                .jobs
                .create(Job {
                    owner: token.user(),
                    name,
                    info: Default::default(),
                    ui: 0,
                    namespace: {
                        use core::sync::atomic::{AtomicU64, Ordering};
                        static NEXT: AtomicU64 = AtomicU64::new(1);
                        NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                            .map_err(|_| MEMORY)?
                    },
                })
                .map_err(|_| MEMORY)?,
        };
        let result = process
            .handles_mut()
            .open(
                self.jobs,
                &reference,
                &token,
                ALL,
                HandleFlags {
                    inherit: inherit != 0,
                    protect_close: false,
                },
            )
            .map(|h| h.raw() | reopened)
            .map_err(|_| MEMORY);
        self.jobs.release(reference).ok().expect("job publication");
        result
    }
    pub(crate) fn job_ui(&self, slot: usize) -> u32 {
        self.memberships[slot]
            .as_ref()
            .map_or(0, |r| self.jobs.inspect(r).unwrap().ui)
    }

    pub(super) fn atom_namespace(&self, slot: usize) -> u64 {
        self.memberships[slot].as_ref().map_or(0, |r| {
            let job = self.jobs.inspect(r).unwrap();
            if job.ui & 0x20 != 0 { job.namespace } else { 0 }
        })
    }

    pub(crate) fn job_window_allowed(&self, slot: usize, window: u32) -> bool {
        if window == 0 || self.job_ui(slot) & 1 == 0 {
            return true;
        }
        let Ok(info) = self.gui.window_information(window) else {
            return false;
        };
        self.pids
            .iter()
            .position(|p| *p == info.pid)
            .is_some_and(|target| self.memberships[slot] == self.memberships[target])
    }

    pub(super) fn prepare_job(&mut self, parent: usize, handle: u32) -> Result<Reference, u32> {
        if self.memberships[parent].is_some() {
            return Err(50);
        }
        let handles = self
            .processes
            .inspect(self.process_refs[parent].as_ref().unwrap())
            .unwrap()
            .handles();
        let h = Handle::from_raw(handle);
        let reference = handles.reference(h, 0).map_err(|_| 6u32)?;
        let job = self.jobs.inspect(reference).map_err(|_| 6u32)?;
        if handles.granted_access(h).map_err(|_| 6u32)? & 1 == 0 {
            return Err(5);
        }
        if job.info.flags & ACTIVE != 0 && job.info.active >= job.info.limit {
            return Err(1816);
        }
        if full(&job.info) {
            return Err(8);
        }
        self.jobs.retain(reference).map_err(|_| 8u32)
    }

    pub(super) fn check_job_capacity(&self, parent: usize) -> Result<(), u32> {
        if let Some(r) = &self.memberships[parent] {
            let info = &self.jobs.inspect(r).unwrap().info;
            if info.flags & ACTIVE != 0 && info.active >= info.limit {
                return Err(1816);
            }
            if full(info) {
                return Err(8);
            }
        }
        Ok(())
    }
    pub(super) fn inherit_job(&mut self, parent: usize, child: usize) {
        if let Some(r) = &self.memberships[parent] {
            let reference = self.jobs.retain(r).expect("live parent membership");
            self.join_job(child, reference);
        }
    }
    pub(super) fn join_job(&mut self, slot: usize, reference: Reference) {
        let info = &mut self.jobs.inspect_mut(&reference).unwrap().info;
        info.active += 1;
        info.total = info.total.saturating_add(1);
        self.memberships[slot] = Some(reference);
        self.update_job_memory(slot);
    }

    pub(crate) fn job_suppresses_fault_box(&self, slot: usize) -> bool {
        self.memberships[slot]
            .as_ref()
            .is_some_and(|r| self.jobs.inspect(r).unwrap().info.flags & DIE_ON_EXCEPTION != 0)
    }

    pub(super) fn update_job_memory(&mut self, slot: usize) {
        let Some(reference) = self.memberships[slot].as_ref() else {
            return;
        };
        let info = &mut self.jobs.inspect_mut(reference).unwrap().info;
        let mut total = 0;
        for (i, member) in self.memberships.iter().enumerate() {
            if member.as_ref() != Some(reference) {
                continue;
            }
            let process = self
                .processes
                .inspect(self.process_refs[i].as_ref().unwrap())
                .unwrap();
            let bytes = process.accounting.private_pages as u64 * 4096;
            info.peak_process = info.peak_process.max(bytes);
            total += bytes;
        }
        info.peak_job = info.peak_job.max(total);
    }
    pub(super) fn leave_job(&mut self, slot: usize) {
        self.job_exit[slot] = None;
        if let Some(r) = self.memberships[slot].take() {
            let info = &mut self.jobs.inspect_mut(&r).unwrap().info;
            let process = self
                .processes
                .inspect(self.process_refs[slot].as_ref().unwrap())
                .unwrap();
            accumulate(info, &process.accounting);
            info.active -= 1;
            if let Some(job) = self.jobs.release(r).ok().expect("retire job membership") {
                self.global_atoms.retire(job.namespace);
            }
        }
    }
    pub(super) fn job_last_close(&self, r: &Reference) -> [bool; SLOTS] {
        let info = &self.jobs.inspect(r).unwrap().info;
        let last = info.flags & KILL != 0 && self.jobs.references(r).unwrap() == info.active + 1;
        core::array::from_fn(|i| last && self.memberships[i].as_ref() == Some(r))
    }
    pub(crate) fn drain_job_exits(&mut self) {
        while let Some(i) = self.job_exit.iter().position(Option::is_some) {
            let status = self.job_exit[i].take().unwrap();
            if self.threads[i].is_some() {
                self.exit(i, status)
            }
        }
    }
    pub(crate) fn job_service(
        &mut self,
        slot: usize,
        op: u64,
        h: u64,
        arg: u64,
        extra: u64,
    ) -> Result<u32, u32> {
        if op == 0 {
            return self.create_job(slot, h, arg, extra);
        }
        // IsProcessInJob accepts a null job to query any membership. Validate
        // a supplied job even if the target has never belonged to one.
        if op == 8 {
            let process = self.process_reference(slot, arg, 0x400 | 0x1000)?;
            let target = self.process_refs.iter()
                .position(|entry| entry.as_ref() == Some(process))
                .ok_or(0xc00000bbu32)?;
            let member = self.memberships[target].as_ref();
            if h == 0 {
                return Ok(u32::from(member.is_some()));
            }
            let caller = self.processes.inspect(self.process_refs[slot].as_ref().unwrap()).unwrap();
            let table = caller.handles();
            let handle = Handle::from_raw(u32::try_from(h).map_err(|_| BAD)?);
            let job = table.reference(handle, 0).map_err(|_| BAD)?;
            self.jobs.inspect(job).map_err(|_| BAD)?;
            if table.granted_access(handle).map_err(|_| BAD)? & 4 == 0 {
                return Err(DENIED);
            }
            return Ok(u32::from(member == Some(job)));
        }
        if op == 2 {
            self.account_cpu(1)
        }
        let required = match op {
            1 => 1,
            2 | 7 => 4,
            3 | 5 | 6 => 2,
            4 => 8,
            _ => return Err(INVALID),
        };
        let caller = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let r = if matches!(op, 2 | 7) && h == 0 {
            self.memberships[slot].as_ref().ok_or(BAD)?
        } else {
            let handle = Handle::from_raw(u32::try_from(h).map_err(|_| BAD)?);
            let table = caller.handles();
            if table.granted_access(handle).map_err(|_| BAD)? & required == 0 {
                return Err(DENIED);
            }
            table.reference(handle, required).map_err(|_| BAD)?
        };
        let info = self.jobs.inspect(r).map_err(|_| BAD)?.info;
        match op {
            1 => {
                let process = self.process_reference(slot, arg, 1)?;
                self.process_reference(slot, arg, 0x100)?;
                let target = self
                    .process_refs
                    .iter()
                    .position(|v| v.as_ref() == Some(process))
                    .ok_or(DENIED)?;
                if self.memberships[target].is_some()
                    || self.compositor.channel.owns(self.pids[target])
                {
                    return Err(DENIED);
                }
                if info.flags & ACTIVE != 0 && info.active >= info.limit {
                    self.jobs.inspect_mut(r).unwrap().info.terminated =
                        info.terminated.saturating_add(1);
                    self.job_exit[target] = Some(0);
                    return Err(0xc0000044);
                }
                if full(&info) {
                    return Err(MEMORY);
                }
                let reference = self.jobs.retain(r).map_err(|_| MEMORY)?;
                self.join_job(target, reference)
            }
            2 => {
                let mut result = info;
                let mut index = 0;
                for (i, member) in self.memberships.iter().enumerate() {
                    if member.as_ref() != Some(r) {
                        continue;
                    }
                    result.pids[index] = self.pids[i];
                    index += 1;
                    let p = self
                        .processes
                        .inspect(self.process_refs[i].as_ref().unwrap())
                        .unwrap();
                    accumulate(&mut result, &p.accounting);
                }
                for ticks in &mut result.time {
                    *ticks = (u128::from(*ticks) * 10_000_000 / u128::from(self.clock.frequency()))
                        as u64;
                }
                self.write(slot, arg, &result).map_err(|_| 0xc0000005u32)?;
            }
            6 => {
                if arg & !0xff != 0 {
                    return Err(0xc00000bb);
                }
                let job = self.jobs.inspect_mut(r).unwrap();
                // Repartitioning existing USER/atom/clipboard state on
                // live policy changes is outside the current profile.
                if info.active != 0 && job.ui != arg as u32 {
                    return Err(0xc00000bb);
                }
                job.ui = arg as u32;
            }
            7 => return Ok(self.jobs.inspect(r).unwrap().ui),
            3 | 5 => {
                let (flags, limit, cap) = if op == 5 {
                    (arg as u32, (arg >> 32) as u32, extra)
                } else {
                    (
                        u32::try_from(arg).map_err(|_| INVALID)?,
                        u32::try_from(extra).map_err(|_| INVALID)?,
                        0,
                    )
                };
                if flags & !(ACTIVE | KILL | PROCESS_MEMORY | DIE_ON_EXCEPTION) != 0 {
                    return Err(0xc00000bb);
                }
                // The dynamic address-space directory caps *all* leaves,
                // including private commitment and copy-on-write views.
                // Only admit limits guaranteed by that stricter ceiling.
                if flags & PROCESS_MEMORY != 0 && cap < deados_kernel::memory::MAX_DYNAMIC_BYTES {
                    return Err(0xc00000bb);
                }
                // Lowering a running job's limit (including to zero)
                // restricts future admissions. Existing members remain.
                let info = &mut self.jobs.inspect_mut(r).unwrap().info;
                info.process_memory = if flags & PROCESS_MEMORY != 0 { cap } else { 0 };
                info.flags = flags;
                info.limit = if flags & ACTIVE != 0 { limit } else { 0 };
            }
            4 => {
                for (i, member) in self.memberships.iter().enumerate() {
                    if member.as_ref() == Some(r) {
                        self.job_exit[i] = Some(arg as i32)
                    }
                }
            }
            _ => return Err(INVALID),
        }
        Ok(0)
    }
}
