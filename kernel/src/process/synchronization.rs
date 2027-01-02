//! Dispatcher objects and counted wait requests. The calling processor holds
//! the World, so readiness and acquisition are a single serialized step.
use super::*;
use super::sections::{CapturedDacl, RequestedDacl};
use deados_kernel::executive::dispatcher::{self, Kind, State};
use deados_kernel::memory::Access;
use deados_kernel::objects::Error as ObjectError;

const INVALID: u32 = 0xc000000d;
const INVALID_HANDLE: u32 = 0xc0000008;
const TYPE_MISMATCH: u32 = 0xc0000024;
const NO_MEMORY: u32 = 0xc000009a;
const ACCESS_VIOLATION: u32 = 0xc0000005;
const SYNCHRONIZE: u32 = 0x100000;
const NAME_EXISTS: u32 = 0x40000000;
const NOT_FOUND: u32 = 0xc0000034;

#[derive(Debug)]
pub(super) struct SyncObject {
    pub(super) state: State,
    owner: Sid,
    dacl: Option<CapturedDacl>,
    write_level: u32,
    pub(super) name: [u16; 260],
}
impl Secured for SyncObject {
    fn write_level(&self) -> u32 {
        self.write_level
    }
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl: self.dacl.as_ref().map(CapturedDacl::data),
        }
    }
    fn mapping(&self) -> GenericMapping {
        let modify = if self.state.kind() == Kind::Mutex {
            1
        } else {
            2
        };
        GenericMapping {
            read: 0x20001,
            write: 0x20000 | modify,
            execute: 0x120000,
            all: self.valid_access(),
        }
    }
    fn valid_access(&self) -> u32 {
        if self.state.kind() == Kind::Mutex {
            0x1f0001
        } else {
            0x1f0003
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum WaitTarget {
    Process(Reference),
    Thread(Reference),
    Sync(Reference),
    // Private to GetQueuedCompletionStatus: ready while the port has a
    // packet. A port handle is not a waitable object.
    Port(Reference),
}
#[derive(Clone, Copy, Debug)]
struct QueueWait {
    owner: u32,
    thread: u32,
    mask: u32,
    include_seen: bool,
}
#[derive(Debug)]
pub(crate) struct WaitRequest {
    targets: [Option<WaitTarget>; abi::MAX_WAIT_OBJECTS],
    queue: Option<QueueWait>,
    count: usize,
    all: bool,
    alertable: bool,
    pub(super) deadline: Option<u64>,
}
/// A blocked TCP_WAIT.
#[derive(Debug)]
pub(crate) struct StreamWait {
    address: u64,
    deadline: Option<u64>,
    sequence: u64,
    entries: [u64; abi::TCP_WAIT_LIMIT],
    count: usize,
}
impl WaitRequest {
    fn new(count: usize, flags: u64, deadline: Option<u64>) -> Self {
        Self {
            targets: core::array::from_fn(|_| None),
            queue: None,
            count,
            all: flags & abi::WAIT_ALL != 0,
            alertable: flags & abi::WAIT_ALERTABLE != 0,
            deadline,
        }
    }
    /// Whether the wait names a dispatcher object, and anything else.
    pub(super) fn objects(&self) -> (bool, bool) {
        self.targets[..self.count]
            .iter()
            .flatten()
            .fold((false, false), |(object, other), target| {
                let sync = matches!(target, WaitTarget::Sync(_));
                (object | sync, other | !sync)
            })
    }
}
fn handle_error(e: ObjectError) -> u32 {
    if e == ObjectError::AccessDenied {
        0xc0000022
    } else {
        INVALID_HANDLE
    }
}
fn state_error(e: dispatcher::Error) -> u32 {
    match e {
        dispatcher::Error::WrongKind => TYPE_MISMATCH,
        dispatcher::Error::InvalidCount => INVALID,
        dispatcher::Error::Limit => 0xc0000047,
        dispatcher::Error::NotOwner => 0xc0000046,
        dispatcher::Error::RecursionLimit => 0xc0000191,
    }
}
fn kind(raw: u32) -> Result<Kind, u32> {
    match raw {
        0 => Ok(Kind::Event),
        1 => Ok(Kind::Mutex),
        2 => Ok(Kind::Semaphore),
        3 => Ok(Kind::Timer),
        _ => Err(INVALID),
    }
}
impl World {
    fn sync_name(&self, slot: usize, address: u64) -> Result<[u16; 260], u32> {
        let mut name = [0u16; 260];
        if address == 0 {
            return Ok(name);
        }
        let len = (|| {
            for at in 0..name.len() {
                let unit = self
                    .read::<u16>(
                        slot,
                        address
                            .checked_add((at * 2) as u64)
                            .ok_or(ACCESS_VIOLATION)?,
                    )
                    .map_err(|_| ACCESS_VIOLATION)?;
                name[at] = unit;
                if unit == 0 {
                    return Ok(at);
                }
            }
            Err(0xc0000033u32)
        })()?;
        const LOCAL: [u16; 6] = abi::ascii_wide("Local\\");
        const GLOBAL: [u16; 7] = abi::ascii_wide("Global\\");
        let skip = if name[..len].starts_with(&LOCAL) {
            6
        } else if name[..len].starts_with(&GLOBAL) {
            7
        } else {
            0
        };
        if name[skip..len].contains(&92) || (skip != 0 && len == skip) {
            return Err(0xc0000033);
        }
        // The desktop has one session; unprefixed and Local\\ names are
        // aliases. Global\\ remains in the separate global namespace.
        if skip == 6 {
            name.copy_within(6.., 0);
            name[254..].fill(0);
        }
        Ok(name)
    }

    pub(crate) fn sync_call(&mut self, slot: usize, operation: u64, a: u64, b: u64, c: u64) -> u32 {
        let result = match operation {
            abi::SYNC_CREATE | abi::SYNC_OPEN | abi::SYNC_CREATE_EX => {
                let access = (operation == abi::SYNC_CREATE_EX).then_some(b as u32);
                self.sync_create(slot, a, operation == abi::SYNC_OPEN, access, c)
            }
            abi::SYNC_SET_EVENT
            | abi::SYNC_RESET_EVENT
            | abi::SYNC_RELEASE_MUTEX
            | abi::SYNC_SIGNAL
            | abi::SYNC_RELEASE_SEMAPHORE => self.sync_modify(slot, operation, a, b, c).map(|_| 0),
            abi::SYNC_SET_TIMER | abi::SYNC_CANCEL_TIMER => {
                self.timer_control(slot, operation, a, b, c).map(|()| 0)
            }
            _ => Err(INVALID),
        };
        result.unwrap_or_else(|e| e)
    }

    fn sync_create(
        &mut self,
        slot: usize,
        address: u64,
        open: bool,
        access: Option<u32>,
        descriptor: u64,
    ) -> Result<u32, u32> {
        let request: abi::SyncCreate = self.read(slot, address).map_err(|_| ACCESS_VIOLATION)?;
        let kind = kind(request.kind)?;
        if open && descriptor != 0 {
            return Err(INVALID);
        }
        let (dacl, write_level) = self.capture_object_security(slot, descriptor)?;
        if let RequestedDacl::List(acl) = &dacl {
            deados_kernel::security::validate_dacl(acl.data()).map_err(|_| 0xc0000077u32)?;
        }
        if !self
            .task(slot)
            .space
            .as_ref()
            .unwrap()
            .permits(request.output, 8, Access::Write)
        {
            return Err(ACCESS_VIOLATION);
        }
        let name = self.sync_name(slot, request.name)?;
        let dacl = if open {
            None
        } else {
            self.new_object_dacl(slot, dacl, &name)
        };
        if name[0] != 0 && self.section_objects.bodies().any(|s| s.name == name) {
            return Err(TYPE_MISMATCH);
        }
        // An empty string may create an unnamed object, but there is no
        // named object to open. NT 10 reports invalid handle for this case.
        if open && name[0] == 0 {
            return Err(INVALID_HANDLE);
        }
        let process_ref = self.process_refs[slot].as_ref().unwrap();
        let process = self.processes.inspect(process_ref).unwrap();
        if process.handles().available() == 0 {
            return Err(NO_MEMORY);
        }
        let token = self.effective_token(slot).clone();
        let tid = self.scheduler.current().unwrap().raw();
        let initial = if open {
            None
        } else {
            Some(match kind {
                Kind::Event if request.flags <= 1 => {
                    State::event(request.flags != 0, request.initial != 0)
                }
                Kind::Mutex if request.flags == 0 => {
                    State::mutex((request.initial != 0).then_some(tid))
                }
                Kind::Semaphore if request.flags == 0 => {
                    State::semaphore(request.initial, request.maximum).map_err(state_error)?
                }
                Kind::Timer if request.flags <= 1 => State::timer(request.flags != 0),
                _ => return Err(INVALID),
            })
        };
        // Named lookup takes a temporary reference, never an immortal name
        // registry reference. Closing the last handle/wait destroys the name.
        let found = if name[0] != 0 {
            self.sync_objects
                .retain_where(|object| object.name == name)
                .map_err(|_| NO_MEMORY)?
        } else {
            None
        };
        let (reference, existing) = match found {
            Some(reference) => {
                if self.sync_objects.inspect(&reference).unwrap().state.kind() != kind {
                    self.sync_objects.release(reference).unwrap();
                    return Err(TYPE_MISMATCH);
                }
                (reference, true)
            }
            None if open => return Err(NOT_FOUND),
            None => {
                self.check_new_name(slot, &name)?;
                let state = initial.expect("create state");
                (
                    self.sync_objects
                        .create(SyncObject {
                            state,
                            owner: token.user(),
                            dacl: None,
                            write_level,
                            name,
                        })
                        .map_err(|_| NO_MEMORY)?,
                    false,
                )
            }
        };
        let desired = if open {
            request.flags
        } else if let Some(mask) = access {
            mask
        } else {
            self.sync_objects
                .inspect(&reference)
                .unwrap()
                .valid_access()
        };
        let result = self
            .processes
            .inspect_mut(process_ref)
            .unwrap()
            .handles_mut()
            .open(
                &mut self.sync_objects,
                &reference,
                &token,
                desired,
                HandleFlags::default(),
            )
            .map_err(|e| {
                if matches!(e, ObjectError::Security(_) | ObjectError::AccessDenied) {
                    0xc0000022
                } else {
                    NO_MEMORY
                }
            });
        // The creator gets the initial grant. Publish the captured DACL
        // while the World is held, before any subsequent open can run.
        // A second create by name must never replace an existing policy.
        if !existing && result.is_ok() {
            self.sync_objects.inspect_mut(&reference).unwrap().dacl = dacl;
        }
        self.sync_objects.release(reference).unwrap();
        let handle = result?;
        self.write(slot, request.output, &u64::from(handle.raw()))
            .expect("captured sync output");
        Ok(if existing && !open { NAME_EXISTS } else { 0 })
    }

    fn sync_modify(
        &mut self,
        slot: usize,
        op: u64,
        handle: u64,
        amount: u64,
        previous: u64,
    ) -> Result<(), u32> {
        let handle = u32::try_from(handle).map_err(|_| INVALID_HANDLE)?;
        if op == abi::SYNC_SIGNAL && (amount != 1 || previous != 0) {
            return Err(INVALID);
        }
        if op == abi::SYNC_RELEASE_SEMAPHORE
            && previous != 0
            && !self
                .task(slot)
                .space
                .as_ref()
                .unwrap()
                .permits(previous, 4, Access::Write)
        {
            return Err(ACCESS_VIOLATION);
        }
        let process = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let reference = process
            .handles()
            .reference(Handle::from_raw(handle), 0)
            .map_err(handle_error)?;
        let kind = self.sync_objects.inspect(reference).map_err(|_| TYPE_MISMATCH)?.state.kind();
        let op = if op == abi::SYNC_SIGNAL {
            match kind {
                Kind::Event => abi::SYNC_SET_EVENT,
                Kind::Mutex => abi::SYNC_RELEASE_MUTEX,
                Kind::Semaphore => abi::SYNC_RELEASE_SEMAPHORE,
                _ => return Err(TYPE_MISMATCH),
            }
        } else {
            op
        };
        let expected = match op {
            abi::SYNC_SET_EVENT | abi::SYNC_RESET_EVENT => Kind::Event,
            abi::SYNC_RELEASE_MUTEX => Kind::Mutex,
            abi::SYNC_RELEASE_SEMAPHORE => Kind::Semaphore,
            _ => return Err(INVALID),
        };
        if kind != expected {
            return Err(TYPE_MISMATCH);
        }
        let access = if expected == Kind::Mutex { 1 } else { 2 };
        let reference = process
            .handles()
            .reference(Handle::from_raw(handle), access)
            .map_err(handle_error)?;
        let object = self
            .sync_objects
            .inspect_mut(reference)
            .map_err(|_| TYPE_MISMATCH)?;
        match op {
            abi::SYNC_SET_EVENT => object.state.set_event(true).map_err(state_error),
            abi::SYNC_RESET_EVENT => object.state.set_event(false).map_err(state_error),
            abi::SYNC_RELEASE_MUTEX => object
                .state
                .release_mutex(self.scheduler.current().unwrap().raw())
                .map_err(state_error),
            abi::SYNC_RELEASE_SEMAPHORE => {
                let count = object
                    .state
                    .release_semaphore(amount as u32 as i32)
                    .map_err(state_error)?;
                if previous != 0 {
                    self.write(slot, previous, &count)
                        .expect("captured previous count");
                }
                Ok(())
            }
            _ => Err(INVALID),
        }
    }

    fn retain_wait_target(
        &mut self,
        slot: usize,
        handle: u64,
        tid: ThreadId,
    ) -> Result<WaitTarget, u32> {
        let process_ref = self.process_refs[slot].as_ref().unwrap();
        if handle == u64::MAX {
            return self
                .processes
                .retain(process_ref)
                .map(WaitTarget::Process)
                .map_err(|_| NO_MEMORY);
        }
        if handle == u64::MAX - 1 {
            let reference = &self
                .live_threads
                .iter()
                .flatten()
                .find(|t| t.tid == tid)
                .unwrap()
                .reference;
            return self
                .thread_objects
                .retain(reference)
                .map(WaitTarget::Thread)
                .map_err(|_| NO_MEMORY);
        }
        let handle = Handle::from_raw(u32::try_from(handle).map_err(|_| INVALID_HANDLE)?);
        let reference = self
            .processes
            .inspect(process_ref)
            .unwrap()
            .handles()
            .reference(handle, SYNCHRONIZE)
            .map_err(handle_error)?;
        if self.thread_objects.inspect(reference).is_ok() {
            self.thread_objects
                .retain(reference)
                .map(WaitTarget::Thread)
                .map_err(|_| NO_MEMORY)
        } else if self.sync_objects.inspect(reference).is_ok() {
            self.sync_objects
                .retain(reference)
                .map(WaitTarget::Sync)
                .map_err(|_| NO_MEMORY)
        } else if self.processes.inspect(reference).is_ok() {
            self.processes
                .retain_through(process_ref, |caller| {
                    caller.handles().reference(handle, SYNCHRONIZE)
                })
                .map(WaitTarget::Process)
                .map_err(|_| NO_MEMORY)
        } else {
            Err(TYPE_MISMATCH)
        }
    }

    pub(crate) fn wait_handles(
        &mut self,
        slot: usize,
        handles: &[u64],
        flags: u64,
        deadline: Option<u64>,
    ) -> Option<u32> {
        let messages = flags & abi::WAIT_MESSAGES != 0;
        if !(1..=abi::MAX_WAIT_OBJECTS).contains(&(handles.len() + usize::from(messages))) {
            return Some(INVALID);
        }
        let tid = self.scheduler.current().unwrap();
        let mut request = WaitRequest::new(handles.len(), flags, deadline);
        if messages {
            request.queue = Some(QueueWait {
                thread: self.queue_route(slot, tid),
                owner: self.pids[slot],
                mask: (flags >> 16) as u32,
                include_seen: flags & abi::WAIT_INPUT_AVAILABLE != 0,
            });
        }
        for (index, &handle) in handles.iter().enumerate() {
            match self.retain_wait_target(slot, handle, tid) {
                Ok(target) => {
                    // A wait-all cannot consume the same object twice.
                    let duplicate = request.all
                        && request.targets[..index]
                            .iter()
                            .flatten()
                            .any(|old| old == &target);
                    request.targets[index] = Some(target);
                    if duplicate {
                        self.release_wait(request);
                        return Some(INVALID);
                    }
                }
                Err(error) => {
                    self.release_wait(request);
                    return Some(error);
                }
            }
        }
        self.park(tid, request)
    }

    /// Park the caller until the port has a packet or the deadline passes.
    /// The wait takes no packet; the caller dequeues after it wakes.
    pub(crate) fn wait_port(&mut self, port: Reference, deadline: Option<u64>) -> Option<u32> {
        let tid = self.scheduler.current().unwrap();
        let mut request = WaitRequest::new(1, 0, deadline);
        request.targets[0] = Some(WaitTarget::Port(port));
        self.park(tid, request)
    }

    fn park(&mut self, tid: ThreadId, request: WaitRequest) -> Option<u32> {
        match self.try_wait(tid, Some(&request)) {
            Ok(None)
                if !request
                    .deadline
                    .is_some_and(|end| self.clock.milliseconds() >= end) =>
            {
                self.scheduler.current_context_mut().unwrap().pending =
                    Some(Pending::Wait(request));
                self.scheduler
                    .wait_current(u64::from(tid.raw()))
                    .expect("current wait");
                None
            }
            result => {
                self.release_wait(request);
                Some(result.unwrap_or_else(|e| Some(e)).unwrap_or(0x102))
            }
        }
    }

    pub(super) fn try_wait(
        &mut self,
        tid: ThreadId,
        new_request: Option<&WaitRequest>,
    ) -> Result<Option<u32>, u32> {
        let task = self.scheduler.context(tid).unwrap();
        let request = match new_request {
            Some(request) => request,
            None => {
                let Some(Pending::Wait(request)) = &task.pending else {
                    unreachable!("polling without a pending wait");
                };
                request
            }
        };
        if request.alertable && task.user_apcs[0].is_some() {
            return Ok(Some(abi::WAIT_IO_COMPLETION));
        }
        let mut timer_now = None;
        let mut ready = [None; abi::MAX_WAIT_OBJECTS];
        for (index, target) in request.targets[..request.count].iter().enumerate() {
            ready[index] = match target.as_ref().expect("captured wait target") {
                WaitTarget::Process(reference) => matches!(
                    self.processes.inspect(reference).unwrap().state(),
                    deados_kernel::process::State::Exited(_)
                )
                .then_some(false),
                WaitTarget::Thread(reference) => self
                    .thread_objects
                    .inspect(reference)
                    .unwrap()
                    .exit
                    .is_some()
                    .then_some(false),
                WaitTarget::Sync(reference) => {
                    let state = &mut self.sync_objects.inspect_mut(reference).unwrap().state;
                    if state.kind() == Kind::Timer {
                        let now = timer_now.get_or_insert_with(|| self.clock.milliseconds());
                        state.advance_timer(*now);
                    }
                    state.ready(tid.raw()).map_err(state_error)?
                }
                WaitTarget::Port(reference) => self
                    .ports
                    .inspect(reference)
                    .unwrap()
                    .queued()
                    .then_some(false),
            };
        }
        let mut count = request.count;
        if let Some(q) = request.queue {
            if self.gui.thread_input_available(q.owner, q.thread, q.mask, q.include_seen)
                || self.gui.event_available(tid.raw(), q.mask, q.include_seen)
            {
                // With MWMO_INPUTAVAILABLE, Windows 26100 reports existing
                // input before consuming a simultaneously ready event.
                if q.include_seen && !request.all {
                    return Ok(Some(count as u32));
                }
                ready[count] = Some(false);
            }
            count += 1;
        }
        let Some(plan) = dispatcher::plan(&ready[..count], request.all) else {
            return Ok(None);
        };
        // Waiting does not inspect the messages. On Windows 26100 a
        // second zero-timeout wait still sees new input until PeekMessage
        // or a queue status query marks it as seen.
        // No other thread can change the signal states between planning and
        // acquisition. Every reference in a wait-all is distinct.
        for (index, target) in request.targets[..request.count].iter().enumerate() {
            if plan.index.is_none_or(|selected| selected == index) {
                if let Some(WaitTarget::Sync(reference)) = target {
                    self.sync_objects
                        .inspect_mut(reference)
                        .unwrap()
                        .state
                        .acquire(tid.raw())
                        .expect("preflighted wait");
                }
            }
        }
        Ok(Some(plan.status))
    }

    fn timer_control(
        &mut self,
        slot: usize,
        op: u64,
        handle: u64,
        due: u64,
        period: u64,
    ) -> Result<(), u32> {
        let handle = u32::try_from(handle).map_err(|_| INVALID_HANDLE)?;
        let now = self.clock.milliseconds();
        let deadline = if op == abi::SYNC_SET_TIMER {
            if period > i32::MAX as u64 {
                return Err(INVALID);
            }
            let ticks: i64 = self.read(slot, due).map_err(|_| ACCESS_VIOLATION)?;
            let relative = if ticks < 0 {
                ticks.unsigned_abs()
            } else {
                let wall = self.clock.file_time().ok_or(0xc00000bbu32)?;
                ticks.saturating_sub(wall).max(0) as u64
            };
            Some(now.saturating_add(relative.div_ceil(10000)))
        } else {
            None
        };
        let process = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let reference = process
            .handles()
            .reference(Handle::from_raw(handle), 2)
            .map_err(handle_error)?;
        let state = &mut self
            .sync_objects
            .inspect_mut(reference)
            .map_err(|_| TYPE_MISMATCH)?
            .state;
        if let Some(deadline) = deadline {
            state.set_timer(deadline, period).map_err(state_error)
        } else {
            state.cancel_timer(now).map_err(state_error)
        }
    }

    pub(super) fn release_wait(&mut self, request: WaitRequest) {
        for target in request.targets.into_iter().flatten() {
            match target {
                WaitTarget::Process(reference) => self.release_process(reference),
                WaitTarget::Thread(reference) => {
                    if let Some(thread) = self.thread_objects.release(reference).unwrap() {
                        self.release_thread(thread);
                    }
                }
                WaitTarget::Sync(reference) => {
                    self.sync_objects.release(reference).unwrap();
                }
                WaitTarget::Port(reference) => {
                    self.ports.release(reference).unwrap();
                }
            }
        }
    }
    pub(super) fn abandon_mutexes(&mut self, tid: ThreadId) {
        for object in self.sync_objects.bodies_mut() {
            object.state.abandon(tid.raw());
        }
    }
    /// The status that ends a blocked object wait now, if any.
    pub(super) fn poll_wait(&mut self, tid: ThreadId) -> Option<u64> {
        let Some(Pending::Wait(request)) = &self.scheduler.context(tid).unwrap().pending else {
            unreachable!("polling without a pending wait");
        };
        let deadline = request.deadline;
        match self.try_wait(tid, None) {
            Ok(Some(status)) | Err(status) => Some(u64::from(status)),
            Ok(None) if deadline.is_some_and(|end| self.clock.milliseconds() >= end) => Some(0x102),
            Ok(None) => None,
        }
    }
    pub(super) fn end_wait(&mut self, tid: ThreadId, status: u64) {
        if let Some(Pending::Wait(request)) =
            self.scheduler.context_mut(tid).unwrap().pending.take()
        {
            self.release_wait(request);
        }
        self.complete_wait(tid, status);
    }
    pub(super) fn complete_wait(&mut self, tid: ThreadId, status: u64) {
        let registers = &mut self.scheduler.context_mut(tid).unwrap().registers;
        registers.set_result(status);
        registers.split_result();
        self.scheduler
            .wake_thread(tid)
            .expect("waiting thread");
    }

    pub(crate) fn wait_address(
        &mut self,
        slot: usize,
        address: u64,
        compare: u64,
        bytes: u64,
        timeout: u32,
    ) -> Option<u32> {
        if !matches!(bytes, 1 | 2 | 4 | 8) {
            return Some(INVALID);
        }
        let mut current = [0u8; 8];
        let mut expected = [0u8; 8];
        let n = bytes as usize;
        if self.capture_user(slot, address, &mut current[..n]).is_err()
            || self
                .capture_user(slot, compare, &mut expected[..n])
                .is_err()
        {
            return Some(ACCESS_VIOLATION);
        }
        if current[..n] != expected[..n] {
            return Some(0);
        }
        if timeout == 0 {
            return Some(0x102);
        }
        let deadline = (timeout != u32::MAX)
            .then(|| self.clock.milliseconds().saturating_add(u64::from(timeout)));
        let sequence = self.address_wait_order;
        let Some(next) = sequence.checked_add(1) else {
            return Some(NO_MEMORY);
        };
        self.address_wait_order = next;
        let tid = self.scheduler.current().unwrap();
        self.scheduler.current_context_mut().unwrap().pending = Some(Pending::Address {
            address,
            deadline,
            sequence,
        });
        self.scheduler
            .wait_current(u64::from(tid.raw()))
            .expect("address wait");
        None
    }
    /// Park until the waiters of an address are woken or an entry holds.
    pub(crate) fn wait_streams(
        &mut self,
        slot: usize,
        request: u64,
        count: u64,
        bytes: u64,
    ) -> Option<u64> {
        let count = count as usize;
        if count > abi::TCP_WAIT_LIMIT || !matches!(bytes, 4 | 8) {
            return Some(abi::TCP_ERROR | 10022);
        }
        let Ok(request) = self.read::<abi::TcpWait>(slot, request) else {
            return Some(abi::TCP_ERROR | 10014);
        };
        if request.address != 0 {
            let mut word = [0; 8];
            if self
                .capture_user(slot, request.address, &mut word[..bytes as usize])
                .is_err()
            {
                return Some(abi::TCP_ERROR | 10014);
            }
            if u64::from_le_bytes(word) != request.seen {
                return Some(0);
            }
        }
        let now = self.clock.milliseconds();
        let wait = StreamWait {
            address: request.address,
            deadline: (request.timeout != u64::MAX).then(|| now.saturating_add(request.timeout)),
            sequence: self.address_wait_order,
            entries: request.entries,
            count,
        };
        if let Some(status) = self.poll_streams(slot, &wait, true) {
            return Some(status);
        }
        let Some(next) = wait.sequence.checked_add(1) else {
            return Some(abi::TCP_ERROR | 10055);
        };
        self.address_wait_order = next;
        let tid = self.scheduler.current().unwrap();
        self.scheduler.current_context_mut().unwrap().pending = Some(Pending::Streams(wait));
        self.scheduler
            .wait_current(u64::from(tid.raw()))
            .expect("stream wait");
        None
    }

    /// The result of a stream wait that is over. The entries count only if
    /// something may have changed for them.
    pub(super) fn poll_streams(
        &self,
        slot: usize,
        wait: &StreamWait,
        changed: bool,
    ) -> Option<u64> {
        let now = self.clock.milliseconds();
        if changed && wait.entries[..wait.count].iter().any(|&e| self.stream_ready(slot, e, now)) {
            return Some(1);
        }
        wait.deadline.is_some_and(|end| now >= end).then_some(0x102)
    }

    fn stream_ready(&self, slot: usize, entry: u64, now: u64) -> bool {
        let (owner, token) = (self.pids[slot], entry as u32);
        if entry & abi::TCP_WAIT_LOCAL != 0 {
            return self.loopback.ready(owner, token, entry);
        }
        let mut clients = self.devices.networks.iter().flatten().map(|(_, net)| &net.ip.client);
        if entry & abi::TCP_WAIT_DNS != 0 {
            clients.all(|client| client.lookup_ready(now, owner, token))
        } else {
            match clients.find(|client| client.owns_stream(owner, token)) {
                Some(client) => client.stream_ready(owner, token, entry),
                None => entry & abi::TCP_WAIT_ERROR != 0,
            }
        }
    }

    pub(crate) fn wake_address(&mut self, slot: usize, address: u64, all: bool) {
        loop {
            let first = self
                .live_threads
                .iter()
                .flatten()
                .filter(|t| t.slot == slot)
                .filter_map(|t| match self.scheduler.context(t.tid).unwrap().pending {
                    Some(Pending::Address {
                        address: at,
                        sequence,
                        ..
                    }) if at == address => Some((sequence, t.tid)),
                    Some(Pending::Streams(ref wait)) if wait.address == address => {
                        Some((wait.sequence, t.tid))
                    }
                    _ => None,
                })
                .min_by_key(|(sequence, _)| *sequence);
            let Some((_, tid)) = first else {
                break;
            };
            self.scheduler.context_mut(tid).unwrap().pending = None;
            self.complete_wait(tid, 0);
            if !all {
                break;
            }
        }
    }
}
