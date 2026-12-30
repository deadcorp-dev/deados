//! Thread queries use the same retained object as waits and priority changes.
//! The BSP has joined all user CPUs before inspecting saved registers.
use super::*;
use deados_kernel::process::exceptions;
const INVALID: u32 = 0xc000000d;
const BAD_HANDLE: u32 = 0xc0000008;
const DENIED: u32 = 0xc0000022;
const EXITED: u32 = 0xc000004b;
const ADDRESS: u32 = 0xc0000005;

impl World {
    pub(super) fn charge_thread(&mut self, tid: ThreadId, mode: usize, elapsed: u64) {
        if let Some(live) = self.live_threads.iter().flatten().find(|t| t.tid == tid) {
            let t = self.thread_objects.inspect_mut(&live.reference).unwrap();
            t.ticks[mode] = t.ticks[mode].saturating_add(elapsed);
        }
    }

    pub(crate) fn allocation_priority(&self, slot: usize) -> u8 {
        let priority = self.task(slot).memory_priority;
        self.scheduler.current()
            .and_then(|id| self.live_threads.iter().flatten().find(|t| t.tid == id && t.slot == slot))
            .and_then(|t| self.thread_objects.inspect(&t.reference).ok()?.memory_priority)
            .map_or(priority, |p| p.min(priority))
    }

    fn open_thread_id(
        &mut self,
        slot: usize,
        id: u64,
        access: u64,
        inherit: u64,
    ) -> Result<u32, u32> {
        if inherit != 0 {
            return Err(0xc00000bb);
        }
        let access = u32::try_from(access).map_err(|_| INVALID)?;
        let live = self
            .live_threads
            .iter()
            .flatten()
            .find(|t| u64::from(t.tid.raw()) == id)
            .ok_or(INVALID)?;
        if live.slot != slot
            && self.compositor.channel.owns(self.pids[live.slot])
            && access & !(0x100000 | 0x800 | 0x40) != 0
        {
            return Err(DENIED);
        }
        let token = self.effective_token(slot).clone();
        let p = self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        p.handles_mut()
            .open(
                self.thread_objects,
                &live.reference,
                &token,
                access,
                HandleFlags::default(),
            )
            .map(|h| h.raw())
            .map_err(|e| {
                if e == deados_kernel::objects::Error::Capacity {
                    0xc000009a
                } else {
                    DENIED
                }
            })
    }

    pub(crate) fn thread_information(
        &mut self,
        slot: usize,
        op: u64,
        h: u64,
        arg: u64,
        extra: u64,
    ) -> Result<u32, u32> {
        if op == 25 || op == 26 {
            let current = self.scheduler.current().ok_or(BAD_HANDLE)?;
            let live = self.live_threads.iter().flatten().find(|t| t.tid == current).ok_or(BAD_HANDLE)?;
            let thread = self.thread_objects.inspect_mut(&live.reference).unwrap();
            if op == 26 {
                thread.last_status = h as u32;
            }
            return Ok(thread.last_status);
        }
        if op == 17 {
            return self.open_thread_id(slot, h, arg, extra);
        }
        if op == 20 || op == 27 {
            self.account_cpu(1)
        }
        let reference = if h == u64::MAX - 1 {
            let current = self.scheduler.current().ok_or(BAD_HANDLE)?;
            &self
                .live_threads
                .iter()
                .flatten()
                .find(|t| t.tid == current)
                .ok_or(BAD_HANDLE)?
                .reference
        } else {
            let handle = Handle::from_raw(u32::try_from(h).map_err(|_| BAD_HANDLE)?);
            let book = self
                .processes
                .inspect(self.process_refs[slot].as_ref().unwrap())
                .unwrap()
                .handles();
            let mask = book.granted_access(handle).map_err(|_| BAD_HANDLE)?;
            let right = match op {
                28 => 0x20,
                22 | 29 => 0x20 | 0x400,
                23 | 24 => 8,
                _ => 0x40 | 0x800,
            };
            if mask & right == 0 {
                return Err(DENIED);
            }
            book.reference(handle, 0).map_err(|_| BAD_HANDLE)?
        };
        let t = self
            .thread_objects
            .inspect(reference)
            .map_err(|_| 0xc0000024u32)?;
        let tid = t.id;
        match op {
            2 => {
                // Both thread query grants permit reading the retained exit
                // status. A suspended or waiting thread is still active.
                let status = t.exit.map_or(259, |code| code as u32);
                self.write(slot, arg, &status).map_err(|_| ADDRESS)?;
                Ok(0)
            }
            18 => Ok(tid.raw()),
            32 => Ok(self.processes.inspect(&t.process).unwrap().id().raw()),
            27 => {
                let cycles = t.ticks[0].saturating_add(t.ticks[1]);
                self.write(slot, arg, &cycles).map_err(|_| ADDRESS)?;
                Ok(0)
            }
            19 => {
                if t.exit.is_some() {
                    return Err(EXITED);
                }
                let mask = self.scheduler.context(tid).map_err(|_| EXITED)?.affinity;
                self.write(slot, arg, &mask).map_err(|_| ADDRESS)?;
                Ok(0)
            }
            20 => {
                let convert = |ticks| {
                    (u128::from(ticks) * 10_000_000 / u128::from(self.clock.frequency())) as u64
                };
                let values = [
                    t.created,
                    t.exited,
                    convert(t.ticks[0]),
                    convert(t.ticks[1]),
                ];
                self.write(slot, arg, &values).map_err(|_| ADDRESS)?;
                Ok(0)
            }
            28 => {
                if t.exit.is_some() {
                    return Err(EXITED);
                }
                if !(1..=5).contains(&arg) {
                    return Err(INVALID);
                }
                self.thread_objects.inspect_mut(reference).unwrap().memory_priority = Some(arg as u8);
                Ok(0)
            }
            29 => {
                if t.exit.is_some() {
                    return Err(EXITED);
                }
                let mut name: [u16; deados_abi::THREAD_DESCRIPTION_UNITS] =
                    self.read(slot, arg).map_err(|_| ADDRESS)?;
                let n = name.iter().position(|&c| c == 0).ok_or(INVALID)?;
                name[n..].fill(0);
                self.thread_objects.inspect_mut(reference).unwrap().description = name;
                Ok(0)
            }
            30 => {
                let name = t.description;
                self.write(slot, arg, &name).map_err(|_| ADDRESS)?;
                Ok(0)
            }
            21 => Ok(u32::from(t.boost_disabled)),
            22 => {
                if t.exit.is_some() {
                    return Err(EXITED);
                }
                self.thread_objects
                    .inspect_mut(reference)
                    .unwrap()
                    .boost_disabled = arg != 0;
                Ok(0)
            }
            23 | 24 => {
                if t.exit.is_some() {
                    return Err(EXITED);
                }
                let task = self.scheduler.context(tid).map_err(|_| EXITED)?;
                let saved = exception_dispatch::registers(&task.registers);
                if saved.compat() != (op == 24) {
                    return Err(INVALID);
                }
                if saved.compat() {
                    self.write(slot, arg, &exceptions::compat_context(&saved))
                        .map_err(|_| ADDRESS)?;
                } else {
                    self.write(slot, arg, &exceptions::native_context(&saved))
                        .map_err(|_| ADDRESS)?;
                }
                Ok(0)
            }
            _ => Err(INVALID),
        }
    }
}
