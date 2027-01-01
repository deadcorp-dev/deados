//! Jobs retain a reference per assigned process independently of open
//! handles. Closing the final handle can schedule exits. Process teardown
//! runs only after the active handle-table transaction has completed.
use super::*;
use super::sections::{CapturedDacl, RequestedDacl};
const INVALID: u32 = 0xc000000d;
const DENIED: u32 = 0xc0000022;
const BAD: u32 = 0xc0000008;
const MEMORY: u32 = 0xc0000017;
const ACTIVE: u32 = 8;
const PROCESS_MEMORY: u32 = 0x100;
const DIE_ON_EXCEPTION: u32 = 0x400;
const KILL: u32 = 0x2000;
const ALL: u32 = 0x1f003f;
// JOB_OBJECT_MSG_* completion codes.
const ACTIVE_PROCESS_LIMIT: u32 = 3;
const ACTIVE_PROCESS_ZERO: u32 = 4;
const NEW_PROCESS: u32 = 6;
const EXIT_PROCESS: u32 = 7;
const ABNORMAL_EXIT_PROCESS: u32 = 8;

/// The exit codes that JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS documents.
fn abnormal(status: i32) -> bool {
    matches!(
        status as u32,
        0x80000001..=0x80000004
            | 0xc0000005
            | 0xc0000006
            | 0xc000001d
            | 0xc0000025
            | 0xc0000026
            | 0xc000008c..=0xc0000096
            | 0xc00000fd
            | 0xc000013a
    )
}
// A job snapshot must always hold the full membership. The system-wide
// process limit is independent of this ABI boundary, and one job can hold it.
const _: () = assert!(abi::JOB_PROCESSES >= SLOTS);
fn full(info: &abi::JobSnapshot) -> bool {
    info.active as usize >= info.pids.len()
}

pub(super) struct Job {
    owner: Sid,
    dacl: Option<CapturedDacl>,
    level: u32,
    name: [u16; 260],
    info: abi::JobSnapshot,
    ui: u32,
    pub(super) namespace: u64,
    port: Option<(Reference, u64)>,
}
impl Secured for Job {
    fn write_level(&self) -> u32 {
        self.level
    }
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl: self.dacl.as_ref().map(CapturedDacl::data),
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
        let level = self.creator_level(slot);
        let nameable = self.check_new_name(slot, &name);
        let dacl = self.new_object_dacl(slot, RequestedDacl::Default, &name);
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
            None => {
                nameable?;
                self.jobs
                    .create(Job {
                        owner: token.user(),
                        dacl,
                        level,
                        name,
                        info: Default::default(),
                        ui: 0,
                        port: None,
                        namespace: {
                            use core::sync::atomic::{AtomicU64, Ordering};
                            static NEXT: AtomicU64 = AtomicU64::new(1);
                            NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                                n.checked_add(1)
                            })
                            .map_err(|_| MEMORY)?
                        },
                    })
                    .map_err(|_| MEMORY)?
            }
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

    /// Queue a notification at the port of a job. As documented, delivery is
    /// not guaranteed: a full port drops the message.
    fn job_message(&mut self, job: &Reference, message: u32, pid: u32) {
        if let Some((port, key)) = &self.jobs.inspect(job).unwrap().port {
            let port = self.ports.inspect_mut(port).expect("job completion port");
            let _ = port.push([message.into(), *key, pid.into(), 0]);
        }
    }

    /// Release what a destroyed job still owns.
    pub(super) fn final_job(&mut self, job: Job) {
        self.global_atoms.retire(job.namespace);
        if let Some((port, _)) = job.port {
            self.ports.release(port).ok().expect("job completion port");
        }
    }

    fn associate_job(&mut self, slot: usize, job: u32, port: u64, key: u64) -> Result<(), u32> {
        let caller = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let book = caller.handles();
        let reference = book.reference(Handle::from_raw(job), 2).map_err(|_| BAD)?;
        let associated = self
            .jobs
            .inspect(reference)
            .map_err(|_| BAD)?
            .port
            .is_some();
        let port = if port == 0 {
            None
        } else {
            self.ports
                .inspect(self.io_reference(slot, port, 2)?)
                .map_err(|_| BAD)?;
            if associated {
                return Err(INVALID);
            }
            let port = book
                .reference(Handle::from_raw(port as u32), 2)
                .map_err(|_| BAD)?;
            Some((self.ports.retain(port).map_err(|_| MEMORY)?, key))
        };
        let previous =
            core::mem::replace(&mut self.jobs.inspect_mut(reference).unwrap().port, port);
        if let Some((previous, _)) = previous {
            self.ports
                .release(previous)
                .ok()
                .expect("job completion port");
        }
        // A new port also learns about the processes already in the job.
        let job = self.jobs.retain(reference).map_err(|_| MEMORY)?;
        for member in 0..SLOTS {
            if self.memberships[member].as_ref() == Some(&job) {
                self.job_message(&job, NEW_PROCESS, self.pids[member]);
            }
        }
        let _ = self.jobs.release(job).ok().expect("associated job");
        Ok(())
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
            let job = self.jobs.retain(reference).map_err(|_| 8u32)?;
            self.job_message(&job, ACTIVE_PROCESS_LIMIT, 0);
            let _ = self.jobs.release(job).ok().expect("refused job membership");
            return Err(1816);
        }
        if full(&job.info) {
            return Err(8);
        }
        self.jobs.retain(reference).map_err(|_| 8u32)
    }

    pub(super) fn check_job_capacity(&mut self, parent: usize) -> Result<(), u32> {
        let Some(job) = self.memberships[parent].take() else {
            return Ok(());
        };
        let info = &self.jobs.inspect(&job).unwrap().info;
        let result = if info.flags & ACTIVE != 0 && info.active >= info.limit {
            self.job_message(&job, ACTIVE_PROCESS_LIMIT, 0);
            Err(1816)
        } else if full(info) {
            Err(8)
        } else {
            Ok(())
        };
        self.memberships[parent] = Some(job);
        result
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
        self.job_message(&reference, NEW_PROCESS, self.pids[slot]);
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
    pub(super) fn leave_job(&mut self, slot: usize, status: i32) {
        // Windows does not report the exits that TerminateJobObject causes.
        let terminated = self.job_exit[slot].take().is_some();
        if let Some(r) = self.memberships[slot].take() {
            let info = &mut self.jobs.inspect_mut(&r).unwrap().info;
            let process = self
                .processes
                .inspect(self.process_refs[slot].as_ref().unwrap())
                .unwrap();
            accumulate(info, &process.accounting);
            info.active -= 1;
            let last = info.active == 0;
            if !terminated {
                let message = if abnormal(status) {
                    ABNORMAL_EXIT_PROCESS
                } else {
                    EXIT_PROCESS
                };
                self.job_message(&r, message, self.pids[slot]);
            }
            if last {
                self.job_message(&r, ACTIVE_PROCESS_ZERO, 0);
            }
            if let Some(job) = self.jobs.release(r).ok().expect("retire job membership") {
                self.final_job(job);
            }
        }
    }
    /// Closing the last handle ends the association with a port and returns
    /// the members that the job then terminates.
    pub(super) fn job_last_close(&mut self, r: &Reference) -> [bool; SLOTS] {
        let references = self.jobs.references(r).unwrap();
        let job = self.jobs.inspect_mut(r).unwrap();
        let last = references == job.info.active + 1;
        let kill = last && job.info.flags & KILL != 0;
        if last && let Some((port, _)) = job.port.take() {
            self.ports.release(port).ok().expect("job completion port");
        }
        core::array::from_fn(|i| kill && self.memberships[i].as_ref() == Some(r))
    }
    pub(crate) fn drain_job_exits(&mut self) {
        while let Some(i) = self.job_exit.iter().position(Option::is_some) {
            if self.threads[i].is_some() {
                self.exit(i, self.job_exit[i].unwrap())
            }
            self.job_exit[i] = None;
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
            3 | 5 | 6 | 9 => 2,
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
            9 => self.associate_job(slot, h as u32, arg, extra)?,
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
                    let job = self.jobs.retain(r).map_err(|_| MEMORY)?;
                    self.job_message(&job, ACTIVE_PROCESS_LIMIT, 0);
                    let _ = self.jobs.release(job).ok().expect("refused job membership");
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
