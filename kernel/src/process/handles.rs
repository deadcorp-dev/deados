//! Duplicate retained objects between process handle tables on the BSP.
use super::{HANDLES, World};
use deados_abi::HandleDuplicate;
use deados_kernel::{
    memory::UserLayout,
    objects::{Error, Handle, HandleFlags, HandleTable, ObjectStore, Secured},
};

const BAD_HANDLE: u32 = 0xc0000008;
const BAD_ADDRESS: u32 = 0xc0000005;
const INVALID: u32 = 0xc000000d;
const ACCESS_DENIED: u32 = 0xc0000022;
const NO_MEMORY: u32 = 0xc000009a;
const TERMINATING: u32 = 0xc000010a;
const PROCESS_DUP_HANDLE: u32 = 0x40;
const CLOSE_SOURCE: u32 = 1;
const SAME_ACCESS: u32 = 2;
const SAME_ATTRIBUTES: u32 = 4;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
type Book = HandleTable<HANDLES>;

fn object_error(error: Error) -> u32 {
    match error {
        Error::AccessDenied | Error::Security(_) => ACCESS_DENIED,
        Error::Capacity | Error::CounterExhausted => NO_MEMORY,
        _ => BAD_HANDLE,
    }
}

fn real_handle(value: u64) -> Result<Handle, u32> {
    u32::try_from(value)
        .map(Handle::from_raw)
        .map_err(|_| BAD_HANDLE)
}

#[derive(Clone, Copy)]
enum Transfer<'a> {
    Duplicate(&'a HandleDuplicate),
    Inherit,
}

fn duplicate_object<T: Secured, const N: usize>(
    store: &mut ObjectStore<T, N>,
    source: &mut Book,
    target: Option<&mut Book>,
    handle: Handle,
    transfer: Transfer<'_>,
) -> Result<Handle, u32> {
    let Transfer::Duplicate(request) = transfer else {
        return source.inherit_into(target.ok_or(INVALID)?, store, handle).map_err(object_error);
    };
    let granted = source.granted_access(handle).map_err(object_error)?;
    let access = if request.options & SAME_ACCESS != 0 {
        granted
    } else {
        let object = store
            .inspect(source.reference(handle, 0).map_err(object_error)?)
            .map_err(object_error)?;
        let desired = object
            .mapping()
            .map(request.desired_access & !MAXIMUM_ALLOWED);
        desired
            | if request.desired_access & MAXIMUM_ALLOWED != 0 {
                granted
            } else {
                0
            }
    };
    let flags = if request.options & SAME_ATTRIBUTES != 0 {
        source.flags(handle).map_err(object_error)?
    } else {
        HandleFlags {
            inherit: request.inherit != 0,
            protect_close: false,
        }
    };
    match target {
        Some(target) => source.duplicate_into(target, store, handle, access, flags),
        None => source.duplicate_within(
            store,
            handle,
            access,
            flags,
            request.options & CLOSE_SOURCE != 0,
        ),
    }
    .map_err(object_error)
}

impl World {
    fn duplicate_process(&self, caller: usize, value: u64) -> Result<usize, u32> {
        let reference = self.process_reference(caller, value, PROCESS_DUP_HANDLE)?;
        let pid = self
            .processes
            .inspect(reference)
            .map_err(object_error)?
            .id()
            .raw();
        self.pids
            .iter()
            .enumerate()
            .position(|(slot, &id)| id == pid && self.process_refs[slot].is_some())
            .ok_or(TERMINATING)
    }

    /// The child owns a private table until spawn publishes the new process.
    /// On failure unwind normal handle accounting, including named sections.
    pub(super) fn inherit_handles(
        &mut self,
        parent: usize,
        child: usize,
        list: &[u32],
    ) -> Result<(), u32> {
        for (index, &value) in list.iter().enumerate() {
            let handle = Handle::from_raw(value);
            if let Err(status) = self.duplicate_real(parent, child, handle, Transfer::Inherit) {
                for &previous in list[..index].iter().rev() {
                    self.close(child, Handle::from_raw(previous), true)
                        .expect("unpublished inherited handle");
                }
                return Err(if status == NO_MEMORY { 8 } else { 6 });
            }
        }
        Ok(())
    }

    fn duplicate_real(
        &mut self,
        source: usize,
        target: usize,
        handle: Handle,
        transfer: Transfer<'_>,
    ) -> Result<Handle, u32> {
        let source_reference = self.process_refs[source].as_ref().unwrap();
        let target_reference = self.process_refs[target].as_ref().unwrap();
        // The BSP stops all user roots before editing the books. Loan the
        // tables so duplicating a process handle can retain into the same store.
        let mut from = core::mem::take(
            self.processes
                .inspect_mut(source_reference)
                .unwrap()
                .handles_mut(),
        );
        let mut into = (target != source).then(|| {
            core::mem::take(
                self.processes
                    .inspect_mut(target_reference)
                    .unwrap()
                    .handles_mut(),
            )
        });
        let result = (|| {
            let object = from.reference(handle, 0).map_err(object_error)?;
            macro_rules! copy_owned {
                ($($store:ident),+) => {
                    $(if self.$store.inspect(object).is_ok() {
                        return duplicate_object(&mut self.$store, &mut from, into.as_mut(), handle, transfer);
                    })+
                };
            }
            // The Windows 26100 power request object refuses duplication,
            // including DUPLICATE_SAME_ACCESS within the creating process.
            if self.power_requests.inspect(object).is_ok() {
                return Err(ACCESS_DENIED);
            }
            if self.section_objects.inspect(object).is_ok() {
                let copy = duplicate_object(
                    self.section_objects, &mut from, into.as_mut(), handle, transfer,
                )?;
                // In-place CLOSE_SOURCE only changes the grant. A distinct
                // handle owns a namespace reference, including until rollback
                // if publishing the result to the caller fails.
                if into.is_some() || copy != handle {
                    let book = into.as_ref().unwrap_or(&from);
                    let reference = book.reference(copy, 0).expect("new section handle");
                    self.section_objects.inspect_mut(reference).unwrap().add_handle();
                }
                return Ok(copy);
            }
            copy_owned!(
                processes,
                thread_objects,
                primary_tokens,
                sync_objects,
                stream_objects,
                file_objects,
                registry_objects,
                jobs,
                endpoints,
                ports,
                snapshots
            );
            Err(BAD_HANDLE)
        })();
        *self
            .processes
            .inspect_mut(source_reference)
            .unwrap()
            .handles_mut() = from;
        if let Some(into) = into {
            *self
                .processes
                .inspect_mut(target_reference)
                .unwrap()
                .handles_mut() = into;
        }
        result
    }

    fn duplicate_pseudo(
        &mut self,
        caller: usize,
        target: usize,
        request: &HandleDuplicate,
    ) -> Result<Handle, u32> {
        let own = self.process_refs[caller].as_ref().unwrap();
        let target = self.process_refs[target].as_ref().unwrap();
        let token = self.effective_token(caller).clone();
        let flags = HandleFlags {
            inherit: request.inherit != 0,
            protect_close: false,
        };
        let mut book = core::mem::take(self.processes.inspect_mut(target).unwrap().handles_mut());
        let result = if request.source == u64::MAX {
            let valid = self.processes.inspect(own).unwrap().valid_access();
            let access = if request.options & SAME_ACCESS != 0 {
                valid
            } else {
                request.desired_access
            };
            book.open(&mut self.processes, own, &token, access, flags)
        } else {
            let tid = self.scheduler.current().unwrap();
            let thread = self
                .live_threads
                .iter()
                .flatten()
                .find(|thread| thread.tid == tid)
                .expect("current thread owns a thread object");
            let valid = self
                .thread_objects
                .inspect(&thread.reference)
                .unwrap()
                .valid_access();
            let access = if request.options & SAME_ACCESS != 0 {
                valid
            } else {
                request.desired_access
            };
            book.open(
                self.thread_objects,
                &thread.reference,
                &token,
                access,
                flags,
            )
        };
        *self.processes.inspect_mut(target).unwrap().handles_mut() = book;
        result.map_err(object_error)
    }

    fn write_duplicate(&mut self, slot: usize, output: u64, value: u32) -> Result<(), u32> {
        if output == 0 {
            return Ok(());
        }
        if self.task(slot).layout == UserLayout::Compat32 {
            self.write(slot, output, &value)
        } else {
            self.write(slot, output, &u64::from(value))
        }
        .map_err(|_| BAD_ADDRESS)
    }

    pub(crate) fn duplicate_handle(&mut self, caller: usize, packet: u64) -> Result<(), u32> {
        let request: HandleDuplicate = self.read(caller, packet).map_err(|_| BAD_ADDRESS)?;
        let cleared = self.write_duplicate(caller, request.output, 0);
        let source = self.duplicate_process(caller, request.source_process)?;
        let handle = if matches!(request.source, u64::MAX | 0xffff_ffff_ffff_fffe) {
            if source != caller {
                return Err(BAD_HANDLE);
            }
            None
        } else {
            Some(real_handle(request.source)?)
        };
        let close_source = request.options & CLOSE_SOURCE != 0;
        let mut can_close = false;
        if let Some(handle) = handle {
            let source = self.process_refs[source].as_ref().unwrap();
            let flags = self
                .processes
                .inspect(source)
                .unwrap()
                .handles()
                .flags(handle)
                .map_err(object_error)?;
            can_close = close_source && !flags.protect_close;
        }

        let created = cleared.and_then(|()| {
            if request.reserved != 0 {
                return Err(INVALID);
            }
            if request.target_process == 0 {
                return if close_source { Ok(None) } else { Err(INVALID) };
            }
            let target = self.duplicate_process(caller, request.target_process)?;
            let copy = match handle {
                Some(handle) => self.duplicate_real(source, target, handle, Transfer::Duplicate(&request)),
                None => self.duplicate_pseudo(caller, target, &request),
            }?;
            Ok(Some((target, copy)))
        });
        let replaced = created.as_ref().is_ok_and(|created| {
            created.is_some_and(|(target, copy)| source == target && handle == Some(copy))
        });
        let closed = if can_close && !replaced {
            self.close(source, handle.expect("closable real handle"), false)
        } else {
            Ok(())
        };
        if let Some((target, copy)) = created? {
            if let Err(status) =
                closed.and_then(|()| self.write_duplicate(caller, request.output, copy.raw()))
            {
                self.close(target, copy, true)
                    .expect("rollback unpublished duplicate");
                return Err(status);
            }
        } else {
            closed?;
        }
        Ok(())
    }

    pub(crate) fn query_object(&mut self, slot: usize, raw: u64, output: u64) -> Result<(), u32> {
        use deados_kernel::executive::dispatcher::Kind;

        let own = self.process_refs[slot].as_ref().unwrap();
        let book = self.processes.inspect(own).unwrap().handles();
        let (reference, access, attributes) = if raw == u64::MAX {
            (own, 0x1fffff, 0)
        } else if raw == u64::MAX - 1 {
            let id = self.scheduler.current().ok_or(BAD_HANDLE)?;
            let t = self.live_threads.iter().flatten().find(|t| t.tid == id).ok_or(BAD_HANDLE)?;
            (&t.reference, 0x1fffff, 0)
        } else {
            let handle = real_handle(raw)?;
            let flags = book.flags(handle).map_err(object_error)?;
            (book.reference(handle, 0).map_err(object_error)?,
             book.granted_access(handle).map_err(object_error)?,
             u32::from(flags.protect_close) | u32::from(flags.inherit) << 1)
        };
        let handles = self.processes.bodies()
            .map(|p| p.handles().count_references(reference)).sum();
        let mut info = deados_abi::ObjectQuery {
            attributes, access, handles, references: 0, kind: [0; 24], units: 0, name: [0; 512],
        };
        let (name, count) = if let Ok(file) = self.file_objects.inspect(reference) {
            let path = self.files.name(file.node()).map_err(|_| BAD_HANDLE)?;
            if let Some(link) = file.link_name() {
                let prefix = deados_kernel::io::foreign::MOUNT_PREFIX.len() + 2;
                if path.len() < prefix || prefix + link.len() > info.name.len() {
                    return Err(0xc0000106);
                }
                info.name[..prefix].copy_from_slice(&path[..prefix]);
                info.name[prefix..prefix + link.len()].copy_from_slice(link);
                info.units = (prefix + link.len()) as u32;
            } else {
                if path.len() > info.name.len() { return Err(0xc0000106); }
                info.name[..path.len()].copy_from_slice(path);
                info.units = path.len() as u32;
            }
            ("File", self.file_objects.references(reference))
        } else if let Ok(sync) = self.sync_objects.inspect(reference) {
            let n = sync.name.iter().position(|v| *v == 0).unwrap_or(sync.name.len());
            info.name[..n].copy_from_slice(&sync.name[..n]);
            info.units = n as u32;
            let name = match sync.state.kind() {
                Kind::Event => "Event",
                Kind::Mutex => "Mutant",
                Kind::Semaphore => "Semaphore",
                Kind::Timer => "Timer",
            };
            (name, self.sync_objects.references(reference))
        } else if let Ok(n) = self.processes.references(reference) {
            ("Process", Ok(n))
        } else if let Ok(n) = self.thread_objects.references(reference) {
            ("Thread", Ok(n))
        } else if let Ok(n) = self.registry_objects.references(reference) {
            ("Key", Ok(n))
        } else if let Ok(n) = self.primary_tokens.references(reference) {
            ("Token", Ok(n))
        } else if let Ok(n) = self.section_objects.references(reference) {
            ("Section", Ok(n))
        } else if let Ok(end) = self.endpoints.inspect(reference) {
            info.units = self.channels.pipe_name(end, &mut info.name)?;
            ("File", self.endpoints.references(reference))
        } else if let Ok(n) = self.stream_objects.references(reference) {
            ("File", Ok(n))
        } else {
            return Err(0xc00000bb);
        };
        info.references = count.map_err(object_error)?;
        for (c, v) in name.encode_utf16().zip(&mut info.kind) { *v = c; }
        self.write(slot, output, &info).map_err(|_| BAD_ADDRESS)
    }

    pub(crate) fn handle_information(
        &mut self,
        slot: usize,
        raw: u64,
        output: u64,
    ) -> Result<(), u32> {
        let reference = self.process_refs[slot].as_ref().unwrap();
        let flags = self
            .processes
            .inspect(reference)
            .unwrap()
            .handles()
            .flags(real_handle(raw)?)
            .map_err(object_error)?;
        let value = u32::from(flags.inherit) | (u32::from(flags.protect_close) << 1);
        self.write(slot, output, &value).map_err(|_| BAD_ADDRESS)
    }

    pub(crate) fn set_handle_information(
        &mut self,
        slot: usize,
        raw: u64,
        mask: u64,
        data: u64,
    ) -> Result<(), u32> {
        let reference = self.process_refs[slot].as_ref().unwrap();
        let book = self.processes.inspect_mut(reference).unwrap().handles_mut();
        let handle = real_handle(raw)?;
        let mut flags = book.flags(handle).map_err(object_error)?;
        if mask & 1 != 0 {
            flags.inherit = data & 1 != 0;
        }
        if mask & 2 != 0 {
            flags.protect_close = data & 2 != 0;
        }
        book.set_flags(handle, flags).map_err(object_error)
    }
}
