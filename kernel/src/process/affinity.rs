//! Single-group process and thread processor placement.
use super::*;
use deados_kernel::memory::Access;

const INVALID: u32 = 0xc000000d;
const BAD_HANDLE: u32 = 0xc0000008;
const DENIED: u32 = 0xc0000022;
const BAD_TYPE: u32 = 0xc0000024;
const BAD_ADDRESS: u32 = 0xc0000005;
const THREAD_SET_AFFINITY_RIGHTS: u32 = 0x0020 | 0x0400;
const THREAD_QUERY_AFFINITY_RIGHTS: u32 = 0x0040 | 0x0800;

impl World {
    pub(crate) fn process_reference(
        &self,
        slot: usize,
        handle: u64,
        rights: u32,
    ) -> Result<&Reference, u32> {
        let own = self.process_refs[slot].as_ref().unwrap();
        if handle == u64::MAX {
            return Ok(own);
        }
        let book = self.processes.inspect(own).unwrap().handles();
        let handle = Handle::from_raw(u32::try_from(handle).map_err(|_| BAD_HANDLE)?);
        let reference = book.reference(handle, 0).map_err(|_| BAD_HANDLE)?;
        self.processes.inspect(reference).map_err(|_| BAD_TYPE)?;
        if book.granted_access(handle).map_err(|_| BAD_HANDLE)? & rights == 0 {
            return Err(DENIED);
        }
        Ok(reference)
    }

    pub(crate) fn affinity_service(
        &mut self,
        slot: usize,
        op: u64,
        handle: u64,
        a: u64,
        b: u64,
    ) -> Result<(), u32> {
        match op {
            0 => {
                let reference = self.process_reference(slot, handle, 0x400 | 0x1000)?;
                let mask = self.processes.inspect(reference).unwrap().affinity();
                let space = self.task(slot).space.as_ref().unwrap();
                if !space.permits(a, 8, Access::Write) || !space.permits(b, 8, Access::Write) {
                    return Err(BAD_ADDRESS);
                }
                self.write(slot, a, &mask).map_err(|_| BAD_ADDRESS)?;
                self.write(slot, b, &system_affinity())
                    .map_err(|_| BAD_ADDRESS)
            }
            1 => {
                let reference = self.process_reference(slot, handle, 0x200)?;
                if a == 0 || a & !system_affinity() != 0 {
                    return Err(INVALID);
                }
                let pid = self.processes.inspect(reference).unwrap().id().raw();
                let target = self
                    .pids
                    .iter()
                    .position(|p| *p == pid)
                    .filter(|&i| self.process_refs[i].is_some())
                    .ok_or(DENIED)?;
                self.processes
                    .inspect_mut(self.process_refs[target].as_ref().unwrap())
                    .unwrap()
                    .replace_affinity(a);
                for thread in self
                    .live_threads
                    .iter()
                    .flatten()
                    .filter(|t| t.slot == target)
                {
                    self.scheduler.context_mut(thread.tid).unwrap().affinity = a;
                }
                Ok(())
            }
            2 | 3 => {
                let tid = if handle == u64::MAX - 1 {
                    self.scheduler.current().unwrap()
                } else {
                    let book = self
                        .processes
                        .inspect(self.process_refs[slot].as_ref().unwrap())
                        .unwrap()
                        .handles();
                    let handle = Handle::from_raw(u32::try_from(handle).map_err(|_| BAD_HANDLE)?);
                    let reference = book.reference(handle, 0).map_err(|_| BAD_HANDLE)?;
                    let thread = self
                        .thread_objects
                        .inspect(reference)
                        .map_err(|_| BAD_TYPE)?;
                    let access = book.granted_access(handle).map_err(|_| BAD_HANDLE)?;
                    if access & THREAD_SET_AFFINITY_RIGHTS == 0
                        || access & THREAD_QUERY_AFFINITY_RIGHTS == 0
                    {
                        return Err(DENIED);
                    }
                    if thread.exit.is_some() {
                        return Err(0xc000004b);
                    }
                    thread.id
                };
                let task = self.scheduler.context(tid).map_err(|_| INVALID)?;
                let mask = self
                    .processes
                    .inspect(self.process_refs[task.slot].as_ref().unwrap())
                    .unwrap()
                    .affinity();
                // A zero GROUP_AFFINITY resets the thread to the target
                // process mask on NT build 26100. SetThreadAffinityMask
                // still rejects zero.
                let a = if op == 3 && a == 0 { mask } else { a };
                if a == 0 || a & !mask != 0 {
                    return Err(INVALID);
                }
                let previous = task.affinity;
                self.write(slot, b, &previous).map_err(|_| BAD_ADDRESS)?;
                self.scheduler.context_mut(tid).unwrap().affinity = a;
                Ok(())
            }
            _ => Err(INVALID),
        }
    }
}
