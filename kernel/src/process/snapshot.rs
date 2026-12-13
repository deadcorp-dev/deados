//! Kernel-owned immutable process snapshot and enumeration cursor. The public
//! PROCESSENTRY32W layout remains in the Win32 provider, not this object.
use super::*;
use deados_abi::ProcessSnapshotEntry;

pub(super) struct Snapshot {
    entries: [Option<ProcessSnapshotEntry>; SLOTS],
    next: usize,
    owner: Sid,
}
impl Secured for Snapshot {
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl: None,
        }
    }
    fn mapping(&self) -> GenericMapping {
        GenericMapping {
            read: 1,
            write: 0,
            execute: 0,
            all: 1,
        }
    }
    fn valid_access(&self) -> u32 {
        1
    }
}

impl World {
    fn take_snapshot(&mut self, caller: usize, flags: u64) -> Result<u32, u32> {
        // Process-only snapshots. Inheritance and other content types are not
        // implemented; an unsupported flag must not create a partial snapshot.
        if flags != 2 {
            return Err(50);
        }
        let reference = self.process_refs[caller].as_ref().unwrap();
        let token = self.processes.inspect(reference).unwrap().token().clone();
        let mut entries = [None; SLOTS];
        let mut count = 0;
        for slot in 0..SLOTS {
            let (Some(process), Some(_)) = (&self.process_refs[slot], self.threads[slot])
            else {
                continue;
            };
            let process = self.processes.inspect(process).map_err(|_| 31u32)?;
            if !matches!(
                process.state(),
                deados_kernel::process::State::Active | deados_kernel::process::State::Created
            ) {
                continue;
            }
            let path = self.modules[slot].path(0).ok_or(31u32)?;
            let name = path.rsplit(|u| *u == 92).next().ok_or(31u32)?;
            let mut image = [0u16; 260];
            if name.len() >= image.len() {
                return Err(206);
            }
            image[..name.len()].copy_from_slice(name);
            entries[count] = Some(ProcessSnapshotEntry {
                pid: process.id().raw(),
                parent: process.parent().map_or(0, |id| id.raw()),
                threads: self.thread_count(slot) as u32,
                priority: i32::from(process.priority_class().base()),
                image,
            });
            count += 1;
        }
        let snapshot = Snapshot {
            entries,
            next: 0,
            owner: token.user(),
        };
        let object = self.snapshots.create(snapshot).map_err(|_| 8u32)?;
        let book = self.processes.inspect_mut(reference).unwrap().handles_mut();
        let result = book
            .open(
                &mut self.snapshots,
                &object,
                &token,
                1,
                HandleFlags::default(),
            )
            .map(|h| h.raw())
            .map_err(|_| 8u32);
        // The handle owns the only retained snapshot reference after publication.
        self.snapshots
            .release(object)
            .ok()
            .expect("temporary snapshot reference");
        result
    }

    fn snapshot_entry(
        &mut self,
        caller: usize,
        handle: u64,
        address: u64,
        first: bool,
    ) -> Result<u32, u32> {
        if handle > u32::MAX as u64 {
            return Err(6);
        }
        let process = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap();
        let object = process
            .handles()
            .reference(Handle::from_raw(handle as u32), 1)
            .map_err(|_| 6u32)?;
        let snapshot = self.snapshots.inspect(object).map_err(|_| 6u32)?;
        let at = if first { 0 } else { snapshot.next };
        let entry = snapshot.entries.get(at).copied().flatten().ok_or(18u32)?;
        // Do not move the cursor if the result cannot be copied to caller memory.
        self.write(caller, address, &entry).map_err(|_| 998u32)?;
        let object = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap()
            .handles()
            .reference(Handle::from_raw(handle as u32), 1)
            .expect("retained snapshot handle");
        self.snapshots.inspect_mut(object).unwrap().next = at + 1;
        Ok(1)
    }

    fn open_process_by_id(
        &mut self,
        caller: usize,
        access: u64,
        pid: u64,
        inherit: u64,
    ) -> Result<u32, u32> {
        if pid == 0 || pid > u32::MAX as u64 || access > u32::MAX as u64 {
            return Err(87);
        }
        if inherit != 0 {
            return Err(50);
        }
        let target = self
            .pids
            .iter()
            .position(|p| u64::from(*p) == pid)
            .ok_or(87u32)?;
        if self.threads[target].is_none() {
            return Err(87);
        }
        // The session compositor holds private cross-process snapshots.
        // Foreign handles may query, synchronize or terminate only.
        if caller != target && self.compositor.channel.owns(self.pids[target])
            && access & !(0x100000 | 0x1000 | 0x400 | 1) != 0
        {
            return Err(5);
        }
        let subject = self.process_refs[caller].as_ref().unwrap();
        let token = self.processes.inspect(subject).unwrap().token().clone();
        let reference = self.process_refs[target].as_ref().ok_or(87u32)?;
        let mut book = core::mem::take(self.processes.inspect_mut(subject).unwrap().handles_mut());
        let result = book
            .open(
                &mut self.processes,
                reference,
                &token,
                access as u32,
                HandleFlags::default(),
            )
            .map(|h| h.raw())
            .map_err(|e| match e {
                deados_kernel::objects::Error::Capacity => 8u32,
                _ => 5u32,
            });
        *self.processes.inspect_mut(subject).unwrap().handles_mut() = book;
        result
    }

    fn query_accounting(
        &mut self,
        caller: usize,
        handle: u64,
        out: u64,
        memory: bool,
    ) -> Result<u32, u32> {
        self.account_cpu(1);
        let own = self.process_refs[caller].as_ref().unwrap();
        let reference = if handle == u64::MAX {
            own
        } else {
            let book = self.processes.inspect(own).unwrap().handles();
            let h = Handle::from_raw(u32::try_from(handle).map_err(|_| 6u32)?);
            let access = book.granted_access(h).map_err(|_| 6u32)?;
            if access & (0x400 | 0x1000) == 0 {
                return Err(5);
            }
            book.reference(h, 0).map_err(|_| 6u32)?
        };
        let a = self
            .processes
            .inspect(reference)
            .map_err(|_| 6u32)?
            .accounting;
        if memory {
            let values = [
                u64::from(a.faults),
                a.peak_resident_pages as u64 * 4096,
                a.resident_pages as u64 * 4096,
                0,
                0,
                0,
                0,
                a.private_pages as u64 * 4096,
                a.peak_private_pages as u64 * 4096,
            ];
            self.write(caller, out, &values).map_err(|_| 998u32)?;
        } else {
            let convert = |ticks| {
                (u128::from(ticks) * 10_000_000 / u128::from(self.clock.frequency())) as u64
            };
            self.write(
                caller,
                out,
                &[
                    a.created,
                    a.exited,
                    convert(a.kernel_ticks),
                    convert(a.user_ticks),
                ],
            )
            .map_err(|_| 998u32)?;
        }
        Ok(1)
    }

    pub(crate) fn snapshot_call(
        &mut self,
        caller: usize,
        operation: u64,
        a: u64,
        b: u64,
        c: u64,
    ) -> u64 {
        let result = match operation {
            0 => self.take_snapshot(caller, a),
            1 | 2 => self.snapshot_entry(caller, a, b, operation == 1),
            3 => self.open_process_by_id(caller, a, b, c),
            4 | 5 => self.query_accounting(caller, a, b, operation == 5),
            _ => Err(50),
        };
        match result {
            Ok(value) => u64::from(value),
            Err(error) => u64::from(error) << 32,
        }
    }
}
