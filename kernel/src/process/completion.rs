//! File completion queues. A live file description owns its port reference.
//! Pending operations retain the event and reserve a packet slot up front.
use super::*;
#[path = "directory_changes.rs"]
mod changes;
use deados_kernel::memory::{Access, UserLayout};
const BAD: u32 = 0xc0000008;
const INVALID: u32 = 0xc000000d;
const FAULT: u32 = 0xc0000005;
const FULL: u32 = 0xc000009a;
const MISSING: u32 = 0xc0000225;
const CANCELLED: u32 = 0xc0000120;
const CAPACITY: usize = 128;
pub(super) struct Port {
    owner: Sid,
    level: u32,
    packets: [[u64; 4]; CAPACITY],
    head: usize,
    len: usize,
    reserved: usize,
}
impl Secured for Port {
    fn write_level(&self) -> u32 {
        self.level
    }
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl: None,
        }
    }
    fn mapping(&self) -> GenericMapping {
        GenericMapping {
            read: 0x20001,
            write: 0x20002,
            execute: 0x120000,
            all: 0x1f0003,
        }
    }
    fn valid_access(&self) -> u32 {
        0x1f0003
    }
}
impl Port {
    pub(super) fn queued(&self) -> bool {
        self.len != 0
    }
    pub(super) fn push(&mut self, packet: [u64; 4]) -> Result<(), u32> {
        if self.len + self.reserved >= CAPACITY {
            return Err(FULL);
        }
        self.packets[(self.head + self.len) % CAPACITY] = packet;
        self.len += 1;
        Ok(())
    }
}
struct Binding {
    id: u64,
    socket: Option<(usize, u64)>,
    port: Option<Reference>,
    key: u64,
    modes: u32,
}
pub(super) struct Operation {
    pub id: u64,
    pub slot: usize,
    pub ov: u64,
    thread: ThreadId,
    callback: u64,
    event: Option<Reference>,
    packet: bool,
    immediate: bool,
    pub(super) channel: Option<channels::Work>,
    watch: Option<(u64, usize)>,
}
pub(super) struct Manager {
    watches: [changes::Watch; 16],
    files: [Option<Binding>; 256],
    // A full table fails reads and writes, which breaks the protocol of a
    // program that keeps one read pending on each of its pipes.
    pub(super) pending: [Option<Operation>; 256],
}
impl Manager {
    pub(super) const fn new() -> Self {
        Self {
            watches: [const { changes::Watch::new() }; 16],
            files: [const { None }; 256],
            pending: [const { None }; 256],
        }
    }
    fn socket_id(&self, slot: usize, socket: u64) -> Option<u64> {
        self.files
            .iter()
            .flatten()
            .find(|f| f.socket == Some((slot, socket)))
            .map(|f| f.id)
    }
    fn binding(&self, id: u64) -> Result<&Binding, u32> {
        self.files
            .iter()
            .flatten()
            .find(|f| f.id == id)
            .ok_or(INVALID)
    }
    fn binding_mut(&mut self, id: u64) -> Result<&mut Binding, u32> {
        self.files
            .iter_mut()
            .flatten()
            .find(|f| f.id == id)
            .ok_or(INVALID)
    }
}
impl World {
    pub(crate) fn font_file(&self, slot: usize, h: u64) -> Option<&'static [u8]> {
        let r = self.io_reference(slot, h, 1).ok()?;
        let file = self.file_objects.inspect(r).ok()?;
        self.files.immutable_bytes(file.node())
    }
    pub(super) fn io_reference(&self, slot: usize, h: u64, access: u32) -> Result<&Reference, u32> {
        let book = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .handles();
        let handle = Handle::from_raw(u32::try_from(h).map_err(|_| BAD)?);
        if book.granted_access(handle).map_err(|_| BAD)? & access != access {
            return Err(0xc0000022);
        }
        book.reference(handle, access).map_err(|_| BAD)
    }
    fn io_id(&self, slot: usize, h: u64) -> Result<u64, u32> {
        let r = self.io_reference(slot, h, 0)?;
        if let Ok(end) = self.endpoints.inspect(r) {
            return Ok(end.id);
        }
        self.file_objects
            .inspect(r)
            .map(|d| d.description_id())
            .map_err(|_| BAD)
    }
    pub(super) fn io_attach(&mut self, id: u64) -> Result<(), u32> {
        if self.completions.binding(id).is_ok() {
            return Err(INVALID);
        }
        let entry = self
            .completions
            .files
            .iter_mut()
            .find(|v| v.is_none())
            .ok_or(FULL)?;
        *entry = Some(Binding {
            id,
            socket: None,
            port: None,
            key: 0,
            modes: 0,
        });
        Ok(())
    }
    pub(super) fn io_retire(&mut self, id: u64) {
        self.cancel_requests(|op| op.id == id);
        self.retire_watch(id);
        if let Some(v) = self
            .completions
            .files
            .iter_mut()
            .find(|v| v.as_ref().is_some_and(|f| f.id == id))
        {
            if let Some(port) = v.take().unwrap().port {
                self.ports.release(port).ok().expect("file completion port");
            }
        }
    }
    pub(super) fn cancel_slot_io(&mut self, slot: usize) {
        self.cancel_requests(|op| op.slot == slot);
        // A process can exit without calling closesocket or WSACleanup.
        for i in 0..self.completions.files.len() {
            if let Some(binding) = &self.completions.files[i]
                && binding.socket.is_some_and(|(owner, _)| owner == slot)
            {
                self.io_retire(binding.id);
            }
        }
    }
    fn cancel_requests(&mut self, mut filter: impl FnMut(&Operation) -> bool) -> bool {
        let mut found = false;
        for i in 0..self.completions.pending.len() {
            if self.completions.pending[i]
                .as_ref()
                .is_some_and(&mut filter)
            {
                self.io_finish(i, CANCELLED, 0);
                found = true
            }
        }
        found
    }
    fn io_status(&mut self, slot: usize, ov: u64, status: u32, bytes: u32) -> Result<(), u32> {
        match self.task(slot).layout {
            UserLayout::Native64 => self.write(slot, ov, &[u64::from(status), u64::from(bytes)]),
            UserLayout::Compat32 => self.write(slot, ov, &[status, bytes]),
        }
        .map_err(|_| FAULT)
    }
    pub(super) fn check_apc_capacity(&self, tid: ThreadId) -> Result<(), u32> {
        // Reserve space before issuing I/O. A subsequent QueueUserAPC
        // must never displace a completion already promised to this thread.
        let queued = self
            .scheduler
            .context(tid)
            .map_err(|_| BAD)?
            .user_apcs
            .iter()
            .flatten()
            .count();
        let pending = self
            .completions
            .pending
            .iter()
            .flatten()
            .filter(|op| op.thread == tid && op.callback != 0)
            .count();
        if queued + pending >= USER_APC_SLOTS {
            Err(FULL)
        } else {
            Ok(())
        }
    }
    pub(super) fn cancel_thread_apcs(&mut self, tid: ThreadId) {
        self.cancel_requests(|op| op.thread == tid && op.callback != 0);
    }
    pub(super) fn io_begin(
        &mut self,
        slot: usize,
        id: u64,
        ov: u64,
        immediate: bool,
        callback: u64,
    ) -> Result<usize, u32> {
        if callback != 0 {
            if !self.task(slot).layout.contains(callback, 1)
                || self.completions.binding(id)?.port.is_some()
            {
                return Err(INVALID);
            }
            self.check_apc_capacity(self.scheduler.current().unwrap())?;
        }
        if ov == 0
            || self
                .completions
                .pending
                .iter()
                .flatten()
                .any(|op| op.slot == slot && op.ov == ov)
        {
            return Err(INVALID);
        }
        let index = self
            .completions
            .pending
            .iter()
            .position(Option::is_none)
            .ok_or(FULL)?;
        let word = match self.task(slot).layout {
            UserLayout::Native64 => 8,
            UserLayout::Compat32 => 4,
        };
        if !self
            .task(slot)
            .space
            .as_ref()
            .unwrap()
            .permits(ov, 3 * word + 8, Access::Write)
        {
            return Err(FAULT);
        }
        let at = ov + 2 * word + 8;
        // FileEx leaves hEvent entirely to the caller.
        let raw = if callback != 0 {
            0
        } else if word == 8 {
            self.read::<u64>(slot, at).map_err(|_| FAULT)?
        } else {
            self.read::<u32>(slot, at).map_err(|_| FAULT)? as u64
        };
        // ReadFile/WriteFile may supply an OVERLAPPED byte offset on a
        // synchronous file. Complete the event and status normally, without
        // creating an asynchronous binding or reserving a port packet.
        let binding = match self.completions.binding(id) {
            Ok(binding) => Some(binding),
            Err(INVALID) if immediate => None,
            Err(error) => return Err(error),
        };
        let port = binding
            .filter(|b| raw & 1 == 0 && (!immediate || b.modes & 1 == 0))
            .and_then(|b| b.port.as_ref());
        let packet = port.is_some();
        if let Some(port) = port {
            let p = self.ports.inspect(port).unwrap();
            if p.reserved + p.len >= CAPACITY {
                return Err(FULL);
            }
        }
        let event = if raw & !1 != 0 {
            let r = self.io_reference(slot, raw & !1, 2)?;
            let p = self.sync_objects.inspect(r).map_err(|_| BAD)?;
            if p.state.kind() != deados_kernel::executive::dispatcher::Kind::Event {
                return Err(BAD);
            }
            let r = self
                .processes
                .inspect(self.process_refs[slot].as_ref().unwrap())
                .unwrap()
                .handles()
                .reference(Handle::from_raw((raw & !1) as u32), 2)
                .unwrap();
            Some(self.sync_objects.retain(r).map_err(|_| FULL)?)
        } else {
            None
        };
        if let Err(e) = self.io_status(slot, ov, 0x103, 0) {
            if let Some(r) = event {
                let _ = self.sync_objects.release(r);
            }
            return Err(e);
        }
        if let Some(e) = &event {
            self.sync_objects
                .inspect_mut(e)
                .unwrap()
                .state
                .set_event(false)
                .unwrap();
        }
        if packet {
            let f = self.completions.binding(id).unwrap();
            self.ports
                .inspect_mut(f.port.as_ref().unwrap())
                .unwrap()
                .reserved += 1
        }
        self.completions.pending[index] = Some(Operation {
            id,
            slot,
            ov,
            thread: self.scheduler.current().unwrap(),
            callback,
            event,
            packet,
            immediate,
            channel: None,
            watch: None,
        });
        Ok(index)
    }
    pub(super) fn io_immediate(&mut self, index: usize, status: u32, bytes: u32) {
        self.completions.pending[index].as_mut().unwrap().immediate = true;
        self.io_finish(index, status, bytes);
    }
    pub(super) fn io_finish(&mut self, index: usize, status: u32, bytes: u32) {
        let Some(op) = self.completions.pending[index].take() else {
            return;
        };
        let status = self
            .io_status(op.slot, op.ov, status, bytes)
            .err()
            .unwrap_or(status);
        if op.callback != 0 && !(op.immediate && (status as i32) < 0) {
            let task = self
                .scheduler
                .context_mut(op.thread)
                .expect("issuing thread");
            let entry = task
                .user_apcs
                .iter_mut()
                .find(|e| e.is_none())
                .expect("reserved I/O APC");
            *entry = Some(abi::ApcDelivery {
                routine: abi::UserApc {
                    callback: op.callback,
                    data: op.ov,
                },
                status,
                bytes,
                kind: 2,
                reserved: 0,
            });
        }
        if let Some(r) = op.event {
            self.sync_objects
                .inspect_mut(&r)
                .unwrap()
                .state
                .set_event(true)
                .unwrap();
            self.sync_objects.release(r).ok().expect("completion event");
        }
        if op.packet {
            let binding = self.completions.binding(op.id).unwrap();
            let port = self
                .ports
                .inspect_mut(binding.port.as_ref().unwrap())
                .unwrap();
            port.reserved -= 1;
            if op.immediate && ((status as i32) < 0 || binding.modes & 1 != 0) {
                return;
            }
            port.push([bytes as u64, binding.key, op.ov, status as u64])
                .expect("reserved completion packet")
        }
    }
    fn open_port(&mut self, slot: usize) -> Result<u32, u32> {
        let level = self.creator_level(slot);
        let token = self.effective_token(slot).clone();
        let process = self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let port = Port {
            owner: token.user(),
            level,
            packets: [[0; 4]; CAPACITY],
            head: 0,
            len: 0,
            reserved: 0,
        };
        let r = self.ports.create(port).map_err(|_| FULL)?;
        let result = process
            .handles_mut()
            .open(self.ports, &r, &token, 0x1f0003, HandleFlags::default())
            .map(|h| h.raw())
            .map_err(|_| FULL);
        self.ports
            .release(r)
            .ok()
            .expect("completion port publication");
        result
    }
    /// Block GetQueuedCompletionStatus until a packet is queued or the
    /// timeout ends. Another thread can still take the packet first.
    pub(crate) fn completion_wait(&mut self, slot: usize, h: u64, timeout: u64) -> Option<u32> {
        let book = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .handles();
        let Ok(handle) = u32::try_from(h) else {
            return Some(BAD);
        };
        let Ok(r) = book.reference(Handle::from_raw(handle), 1) else {
            return Some(BAD);
        };
        if self.ports.inspect(r).is_err() {
            return Some(BAD);
        }
        let Ok(port) = self.ports.retain(r) else {
            return Some(FULL);
        };
        let deadline = (timeout != u64::from(u32::MAX))
            .then(|| self.clock.milliseconds().saturating_add(timeout));
        self.wait_port(port, deadline)
    }
    pub(crate) fn completion_service(
        &mut self,
        slot: usize,
        op: u64,
        h: u64,
        arg: u64,
        extra: u64,
    ) -> Result<u32, u32> {
        if op == 0 {
            return self.open_port(slot);
        }
        if (abi::COMPLETION_SOCKET_BEGIN..=abi::COMPLETION_SOCKET_CLOSE).contains(&op) {
            // The caller supplies only its local endpoint identity. It
            // cannot finish an unrelated file request or another slot's I/O.
            let id = self.completions.socket_id(slot, h).ok_or(BAD)?;
            match op {
                abi::COMPLETION_SOCKET_BEGIN => {
                    if extra & !3 != 0 {
                        return Err(INVALID);
                    }
                    self.completions.binding_mut(id)?.modes |= extra as u32;
                    self.io_begin(slot, id, arg, false, 0)?;
                }
                abi::COMPLETION_SOCKET_CLOSE => self.io_retire(id),
                abi::COMPLETION_SOCKET_INLINE | abi::COMPLETION_SOCKET_FINISH => {
                    let i = self
                        .completions
                        .pending
                        .iter()
                        .position(|v| {
                            v.as_ref()
                                .is_some_and(|p| p.slot == slot && p.id == id && p.ov == arg)
                        })
                        .ok_or(MISSING)?;
                    let status = (extra >> 32) as u32;
                    if op == abi::COMPLETION_SOCKET_INLINE {
                        self.io_immediate(i, status, extra as u32);
                    } else {
                        self.io_finish(i, status, extra as u32);
                    }
                }
                _ => return Err(INVALID),
            }
            return Ok(0);
        }
        if matches!(op, 1..=3 | abi::COMPLETION_SOCKET_BIND) {
            let id = if op == 1 {
                Some(self.io_id(slot, arg)?)
            } else {
                None
            };
            let book = self
                .processes
                .inspect(self.process_refs[slot].as_ref().unwrap())
                .unwrap()
                .handles();
            let r = book
                .reference(
                    Handle::from_raw(u32::try_from(h).map_err(|_| BAD)?),
                    if op == 3 { 1 } else { 2 },
                )
                .map_err(|_| BAD)?;
            let port = self.ports.inspect_mut(r).map_err(|_| BAD)?;
            if let Some(id) = id {
                let b = self.completions.binding_mut(id)?;
                if b.port.is_some() {
                    return Err(INVALID);
                }
                b.port = Some(self.ports.retain(r).map_err(|_| FULL)?);
                b.key = extra;
            } else if op == abi::COMPLETION_SOCKET_BIND {
                if arg == 0 || self.completions.socket_id(slot, arg).is_some() {
                    return Err(INVALID);
                }
                let id = deados_kernel::io::FileDescription::next_io_id().map_err(|_| FULL)?;
                let entry = self
                    .completions
                    .files
                    .iter_mut()
                    .find(|f| f.is_none())
                    .ok_or(FULL)?;
                *entry = Some(Binding {
                    socket: Some((slot, arg)),
                    id,
                    port: Some(self.ports.retain(r).map_err(|_| FULL)?),
                    key: extra,
                    modes: 0,
                });
            } else if op == 2 {
                let mut packet = self.read::<[u64; 4]>(slot, arg).map_err(|_| FAULT)?;
                packet[3] = 0;
                let r = self
                    .processes
                    .inspect(self.process_refs[slot].as_ref().unwrap())
                    .unwrap()
                    .handles()
                    .reference(Handle::from_raw(h as u32), 2)
                    .unwrap();
                self.ports.inspect_mut(r).unwrap().push(packet)?;
            } else {
                if port.len == 0 {
                    return Ok(258);
                }
                let packet = port.packets[port.head];
                self.write(slot, arg, &packet).map_err(|_| FAULT)?;
                let r = self
                    .processes
                    .inspect(self.process_refs[slot].as_ref().unwrap())
                    .unwrap()
                    .handles()
                    .reference(Handle::from_raw(h as u32), 1)
                    .unwrap();
                let p = self.ports.inspect_mut(r).unwrap();
                p.len -= 1;
                p.head = (p.head + 1) % CAPACITY;
            }
            return Ok(0);
        }
        if op == 10 {
            return self.watch_directory(slot, h, arg, extra);
        }
        let id = self.io_id(slot, h)?;
        match op {
            4 => self.io_attach(id)?,
            // GetOverlappedResult can also inspect a synchronous transfer.
            // io_id has already checked the live file handle.
            5 => {}
            6 if arg <= 3 => self.completions.binding_mut(id)?.modes |= arg as u32,
            7 => return self.io_begin(slot, id, arg, true, 0).map(|i| i as u32),
            8 => {
                let thread = self.scheduler.current().unwrap();
                if !self.cancel_requests(|v| {
                    !v.immediate
                        && v.slot == slot
                        && v.id == id
                        && (arg == 0 || v.ov == arg)
                        && (extra == 0 || v.thread == thread)
                }) {
                    return Err(MISSING);
                }
            }
            9 => {
                let i = self
                    .completions
                    .pending
                    .iter()
                    .position(|v| {
                        v.as_ref().is_some_and(|p| {
                            p.immediate && p.slot == slot && p.id == id && p.ov == arg
                        })
                    })
                    .ok_or(MISSING)?;
                self.io_finish(i, (extra >> 32) as u32, extra as u32)
            }
            _ => return Err(INVALID),
        }
        Ok(0)
    }
}
