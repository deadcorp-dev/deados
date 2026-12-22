//! Kernel-owned immutable process snapshot and enumeration cursor. The public
//! PROCESSENTRY32W layout remains in the Win32 provider, not this object.
use super::*;
use deados_abi::{ModuleSnapshotEntry, ProcessSnapshotEntry, ThreadSnapshotEntry};

#[derive(Clone, Copy, Default)]
struct Image {
    base: u64,
    bytes: u32,
    from: u16,
    end: u16,
    usage: u32,
}

struct Images {
    pid: u32,
    entries: [Image; loader::MODULES],
    paths: [u16; 2048],
    next: usize,
}
impl Images {
    fn capture(world: &World, slot: usize) -> Result<Self, u32> {
        let catalog = &world.modules[slot];
        let mut images = Images {
            pid: world.pids[slot],
            entries: [Image::default(); loader::MODULES],
            paths: [0; 2048],
            next: 0,
        };
        let mut from = 0;
        for i in 0..catalog.len() {
            let module = catalog.get(i).ok_or(299u32)?;
            let mut dos = [0; 512];
            let length = world.module_file_name(slot, module.base, &mut dos)?;
            let path = &dos[..length];
            let end = from + path.len();
            images
                .paths
                .get_mut(from..end)
                .ok_or(8u32)?
                .copy_from_slice(path);
            images.entries[i] = Image {
                base: module.base,
                bytes: module.file.image_bytes,
                from: from as u16,
                end: end as u16,
                usage: catalog.load_count(i).ok_or(299u32)?,
            };
            from = end;
        }
        Ok(images)
    }

    fn entry(&self, at: usize) -> Result<ModuleSnapshotEntry, u32> {
        let image = self.entries.get(at).filter(|v| v.bytes != 0).ok_or(18u32)?;
        let mut entry = ModuleSnapshotEntry {
            pid: self.pid,
            base: image.base,
            bytes: image.bytes,
            usage: u64::from(image.usage),
            entry: 0,
            path: [0; 512],
        };
        let path = &self.paths[image.from as usize..image.end as usize];
        entry.path[..path.len()].copy_from_slice(path);
        Ok(entry)
    }
}

pub(super) struct Snapshot {
    entries: [Option<ProcessSnapshotEntry>; SLOTS],
    next: usize,
    images: Option<Images>,
    threads: [ThreadSnapshotEntry; THREAD_SLOTS],
    thread_count: usize,
    thread_next: usize,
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
    fn take_snapshot(&mut self, caller: usize, flags: u64, pid: u64) -> Result<u32, u32> {
        if flags == 0 || flags & !(2 | 4 | 8 | 16) != 0 {
            return Err(50);
        }
        let images = if flags & (8 | 16) != 0 {
            let slot = if pid == 0 {
                caller
            } else {
                self.pids
                    .iter()
                    .position(|v| u64::from(*v) == pid)
                    .ok_or(87u32)?
            };
            if self.threads[slot].is_none() {
                return Err(87);
            }
            self.check_module_width(caller, slot)?;
            Some(Images::capture(self, slot)?)
        } else {
            None
        };
        let reference = self.process_refs[caller].as_ref().unwrap();
        let token = self.effective_token(caller).clone();
        let mut entries = [None; SLOTS];
        let mut count = 0;
        for slot in 0..SLOTS {
            if flags & 2 == 0 {
                break;
            }
            let (Some(process), Some(_)) = (&self.process_refs[slot], self.threads[slot]) else {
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
        let mut threads = [ThreadSnapshotEntry { tid: 0, pid: 0, priority: 0 }; THREAD_SLOTS];
        let mut thread_count = 0;
        if flags & 4 != 0 {
            for t in self.live_threads.iter().flatten() {
                threads[thread_count] = ThreadSnapshotEntry {
                    tid: t.tid.raw(),
                    pid: self.pids[t.slot],
                    priority: i32::from(self.scheduler.priority(t.tid).map_err(|_| 31u32)?),
                };
                thread_count += 1;
            }
        }
        let snapshot = Snapshot {
            threads,
            thread_count,
            thread_next: 0,
            entries,
            images,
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
        operation: u64,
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
        // Advance only the requested cursor and only after a successful copy.
        let at = if operation == 48 || operation == 49 {
            let at = if first { 0 } else { snapshot.thread_next };
            let entry = snapshot.threads[..snapshot.thread_count].get(at).copied().ok_or(18u32)?;
            self.write(caller, address, &entry).map_err(|_| 998u32)?;
            at
        } else if operation >= 6 {
            let images = snapshot.images.as_ref().ok_or(18u32)?;
            let at = if first { 0 } else { images.next };
            let entry = images.entry(at)?;
            self.write(caller, address, &entry).map_err(|_| 998u32)?;
            at
        } else {
            let at = if first { 0 } else { snapshot.next };
            let entry = snapshot.entries.get(at).copied().flatten().ok_or(18u32)?;
            self.write(caller, address, &entry).map_err(|_| 998u32)?;
            at
        };
        let object = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap()
            .handles()
            .reference(Handle::from_raw(handle as u32), 1)
            .expect("retained snapshot handle");
        let snapshot = self.snapshots.inspect_mut(object).unwrap();
        if operation == 48 || operation == 49 {
            snapshot.thread_next = at + 1
        } else if operation >= 6 {
            snapshot.images.as_mut().unwrap().next = at + 1
        } else {
            snapshot.next = at + 1
        }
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
        if caller != target
            && self.compositor.channel.owns(self.pids[target])
            && access & !(0x100000 | 0x1000 | 0x400 | 1) != 0
        {
            return Err(5);
        }
        let subject = self.process_refs[caller].as_ref().unwrap();
        let token = self.effective_token(caller).clone();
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

    fn wow64(&self, slot: usize) -> Result<bool, u32> {
        Ok(self.modules[slot].get(0).ok_or(299u32)?.file.machine() == deados_pe::Machine::I386)
    }
    fn check_module_width(&self, caller: usize, slot: usize) -> Result<(), u32> {
        if self.wow64(caller)? && !self.wow64(slot)? {
            Err(299)
        } else {
            Ok(())
        }
    }

    fn query_catalog(
        &mut self,
        caller: usize,
        op: u64,
        handle: u64,
        out: u64,
        base: u64,
    ) -> Result<u32, u32> {
        if op == 19 { self.account_cpu(1); }
        let own = self.process_refs[caller].as_ref().unwrap();
        let process = if handle == u64::MAX {
            self.processes.inspect(own).unwrap()
        } else {
            let book = self.processes.inspect(own).unwrap().handles();
            let h = Handle::from_raw(u32::try_from(handle).map_err(|_| 6u32)?);
            let rights = book.granted_access(h).map_err(|_| 6u32)?;
            let target = self
                .processes
                .inspect(book.reference(h, 0).map_err(|_| 6u32)?)
                .map_err(|_| 6u32)?;
            if rights & (0x400 | 0x1000) == 0 {
                return Err(5);
            }
            if (matches!(op, 11 | 14 | 15) || op == 12 && base != 0) && rights & 0x410 != 0x410 {
                return Err(5);
            }
            if op == 13 && rights & 0x400 == 0 {
                return Err(5);
            }
            target
        };
        let pid = process.id().raw();
        if op == 19 {
            let a = &process.accounting;
            let cycles = a.user_ticks.saturating_add(a.kernel_ticks);
            self.write(caller, out, &cycles).map_err(|_| 998u32)?;
            return Ok(1);
        }
        if op == 8 {
            return Ok(pid);
        }
        if op == 9 {
            return Ok(process.handles().len() as u32);
        }
        let target = self
            .pids
            .iter()
            .position(|v| *v == pid)
            .filter(|i| self.runtimes[*i].is_some())
            .ok_or(299u32)?;
        if op == 10 {
            return Ok(u32::from(self.wow64(target)?));
        }
        if op == 13 {
            let debug = self
                .read::<u8>(target, self.task(target).peb + 2)
                .map_err(|_| 299u32)?;
            return Ok(u32::from(debug != 0));
        }
        if !matches!(op, 17 | 18) {
            self.check_module_width(caller, target)?;
        }
        let catalog = &self.modules[target];
        if op == 11 {
            let mut list = [0u64; loader::MODULES];
            let count = catalog.len();
            for (i, p) in list.iter_mut().enumerate().take(count) {
                *p = catalog.get(i).ok_or(299u32)?.base;
            }
            for (i, p) in list.iter().enumerate().take(count.min(base as usize)) {
                let address = out.checked_add((i * 8) as u64).ok_or(998u32)?;
                self.write(caller, address, p).map_err(|_| 998u32)?;
            }
            return Ok(count as u32);
        }
        let i = if op == 14 {
            (0..catalog.len())
                .find(|&i| {
                    catalog
                        .get(i)
                        .is_some_and(|m| base.wrapping_sub(m.base) < u64::from(m.file.image_bytes))
                })
                .ok_or(1006u32)?
        } else if base == 0 {
            0
        } else {
            catalog.index(base).map_err(|_| 6u32)?
        };
        let m = catalog.get(i).ok_or(6u32)?;
        let path = catalog.path(i).ok_or(6u32)?;
        let mut info = ModuleSnapshotEntry {
            pid,
            base: m.base,
            bytes: m.file.image_bytes,
            usage: u64::from(catalog.load_count(i).ok_or(6u32)?),
            entry: if m.file.entry_rva == 0 {
                0
            } else {
                m.base + u64::from(m.file.entry_rva)
            },
            path: [0; 512],
        };
        if op == 14 || op == 18 {
            info.path[..path.len()].copy_from_slice(path);
        } else {
            self.module_file_name(target, m.base, &mut info.path)?;
        }
        self.write(caller, out, &info).map_err(|_| 998u32)?;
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
            0 => self.take_snapshot(caller, a, b),
            1 | 2 | 6 | 7 | 48 | 49 => {
                self.snapshot_entry(caller, a, b, matches!(operation, 1 | 6 | 48), operation)
            }
            16 => self
                .write(caller, a, &arch::smp::processor_ids())
                .map(|_| arch::smp::online_count())
                .map_err(|_| 998u32),
            20 => self.pids.iter().enumerate()
                .find(|(i, pid)| **pid != 0 && u64::from(**pid) == a && self.runtimes[*i].is_some())
                .map(|_| 0).ok_or(87u32),
            // The caller's loader uses this self-only list to populate the
            // PEB without imposing kernel trust on mutable user records.
            21 => {
                let catalog = &self.modules[caller];
                let mut bases = [0u64; loader::MODULES];
                let mut count = 0;
                for i in catalog.initialization_order().into_iter().flatten() {
                    if i != 0 {
                        bases[count] = catalog.get(i).unwrap().base;
                        count += 1;
                    }
                }
                self.write(caller, a, &bases).map(|_| count as u32).map_err(|_| 998u32)
            }
            // Capture the process user's SID for CURRENT_USER trustees.
            22 => {
                let sid = self.processes.inspect(self.process_refs[caller].as_ref().unwrap())
                    .unwrap().token().user();
                if b < sid.bytes().len() as u64 {
                    Err(122u32)
                } else {
                    self.copy_to_user(caller, a, sid.bytes())
                        .map(|_| sid.bytes().len() as u32).map_err(|_| 998u32)
                }
            }
            23 => self.open_primary(caller, a, b),
            24 => self.primary_info(caller, a, b),
            33 => self.token_membership(caller, a, b),
            35 => self.filter_primary(caller, a, b),
            36 => self.primary_groups(caller, a, b, c),
            37 => self.remove_token_privileges(caller, a, b),
            38 => self.token_default_dacl(caller,a,b),
            39 => self.replace_default_dacl(caller,a,b,c),
            40 => self.lower_integrity(caller,a,b),
            41 => self.duplicate_token(caller,a,b,c),
            42 => self.token_kind(caller,a),
            45 => self.set_thread_token(caller,a,b),
            46 => self.open_thread_token(caller,a,b,c),
            47 => self.token_statistics(caller,a,b),
            50 => super::tokens::next_luid().and_then(|id| {
                self.write(caller, a, &id).map(|_| 0).map_err(|_| 998u32)
            }),
            25..=32 | 34 | 43 | 44 => self.user_object(caller, operation, a, b),
            8..=15 | 17..=19 => self.query_catalog(caller, operation, a, b, c),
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
