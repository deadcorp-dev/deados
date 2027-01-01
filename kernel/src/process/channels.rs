//! Local named pipes. Each open end has an object identity independent of
//! the instance slot. Disconnecting invalidates an old client even if the
//! server reuses that slot before the old client closes its handle.
use super::*;
const INVALID: u32 = 0xc000000d;
const BAD: u32 = 0xc0000008;
const FAULT: u32 = 0xc0000005;
const FULL: u32 = 0xc000009a;
const DENIED: u32 = 0xc0000022;
const GONE: u32 = 0xc00000b0;
const CLOSING: u32 = 0xc00000b1;
const BROKEN: u32 = 0xc000014b;
const MORE: u32 = 0x80000005;
const WAIT: u32 = 0x103;
const CAP: usize = 65536;
// Leave the serial pair outside the pool of named pipe instances.
const SERIAL: usize = 96;
const COUNT: usize = SERIAL + 1;
/// Both ends of every pipe, duplicates excluded, and directory handles.
pub(super) const ENDPOINTS: usize = 256;
#[path = "pipe_security.rs"]
mod pipe_security;
#[path = "serial.rs"]
mod serial;
use pipe_security::PipeAcl;
const READ: u32 = 1;
const WRITE: u32 = 2;
const CONNECT: u64 = 8;
const RECEIVE: u64 = 9;
const SEND: u64 = 10;
const TRANSACT: u64 = 11;
const LOW: u32 = 0x1000;
const MEDIUM: u32 = 0x2000;

#[derive(Clone, Copy)]
pub(super) struct End {
    pub(super) id: u64,
    owner: Sid,
    level: u32,
    rights: u32,
    directory: bool,
}
impl Secured for End {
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
            read: READ,
            write: WRITE,
            execute: 0x100000,
            all: self.valid_access(),
        }
    }
    fn valid_access(&self) -> u32 {
        self.rights | 0x120180
    }
}

// The bytes queued for each end. Zeroed storage of its own stays out of the
// kernel image.
type Bytes = [[[u8; CAP]; 2]; COUNT];
static mut BYTES: Bytes = [[[0; CAP]; 2]; COUNT];
struct Queue {
    used: usize,
    lengths: [usize; 64],
    count: usize,
}
impl Queue {
    const fn new() -> Self {
        Self {
            used: 0,
            lengths: [0; 64],
            count: 0,
        }
    }
    fn clear(&mut self) {
        self.used = 0;
        self.count = 0;
    }
    fn consume(&mut self, data: &mut [u8; CAP], n: usize) {
        data.copy_within(n..self.used, 0);
        self.used -= n;
        let mut remaining = n;
        while self.count != 0 {
            if self.lengths[0] > remaining {
                self.lengths[0] -= remaining;
                break;
            }
            remaining -= self.lengths[0];
            self.lengths.copy_within(1..self.count, 0);
            self.count -= 1;
            if remaining == 0 {
                break;
            }
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Free,
    Listening,
    Connected,
    Closed,
    Disconnected,
}
struct Instance {
    name: [u16; 256],
    state: State,
    id: [u64; 2],
    pid: [u32; 2],
    owner: Option<Sid>,
    policy: Option<PipeAcl>,
    level: u32,
    access: u32,
    message: bool,
    max: u32,
    quota: [u32; 2],
    timeout: u32,
    mode: [u32; 2],
    incoming: [Queue; 2],
}
impl Instance {
    const fn new() -> Self {
        Self {
            name: [0; 256],
            state: State::Free,
            id: [0; 2],
            pid: [0; 2],
            owner: None,
            policy: None,
            level: 0,
            access: 0,
            message: false,
            max: 0,
            quota: [0; 2],
            timeout: 0,
            mode: [0; 2],
            incoming: [Queue::new(), Queue::new()],
        }
    }
    fn reset(&mut self) {
        for q in &mut self.incoming {
            q.clear()
        }
    }
}
pub(super) struct Channels {
    pipes: [Instance; COUNT],
    bytes: &'static mut Bytes,
    sequence: u64,
    serial: [serial::Port; 2],
}
impl Channels {
    pub(super) const fn new() -> Self {
        Self {
            pipes: [const { Instance::new() }; COUNT],
            // SAFETY: the session owns the only Channels value.
            bytes: unsafe { &mut *(&raw mut BYTES) },
            sequence: 1 << 63,
            serial: [serial::Port::new(); 2],
        }
    }
    fn next(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
    fn consume(&mut self, i: usize, side: usize, n: usize) {
        self.pipes[i].incoming[side].consume(&mut self.bytes[i][side], n);
    }
    pub(super) fn pipe_name(&self, end: &End, out: &mut [u16; 512]) -> Result<u32, u32> {
        if end.directory {
            return Err(0xc00000bb);
        }
        // An old client can outlive DisconnectNamedPipe and reuse of the
        // instance. Its handle counts remain valid independently of the name.
        let Ok((i, _)) = self.locate(end.id) else {
            return Ok(0);
        };
        if i == SERIAL {
            return Err(0xc00000bb);
        }
        let name = &self.pipes[i].name;
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        if len == 0 {
            return Ok(0);
        }
        let prefix = deados_abi::ascii_wide::<18>(r"\Device\NamedPipe\");
        out[..prefix.len()].copy_from_slice(&prefix);
        out[prefix.len()..prefix.len() + len].copy_from_slice(&name[..len]);
        Ok((prefix.len() + len) as u32)
    }

    fn locate(&self, id: u64) -> Result<(usize, usize), u32> {
        self.pipes
            .iter()
            .enumerate()
            .find_map(|(i, p)| p.id.iter().position(|v| *v == id).map(|side| (i, side)))
            .ok_or(GONE)
    }
}
#[derive(Clone, Copy)]
pub(super) struct Work {
    kind: u64,
    address: u64,
    size: usize,
    reply: u64,
    capacity: usize,
    // Bytes of a byte-mode write already queued for the reader.
    sent: usize,
    order: u64,
    started: u64,
}

impl World {
    fn channel_handle(
        &mut self,
        slot: usize,
        rights: u32,
        inherit: bool,
        overlapped: bool,
    ) -> Result<(u32, u64), u32> {
        self.open_endpoint(slot, rights, inherit, overlapped, false, MEDIUM)
    }
    fn open_endpoint(
        &mut self,
        slot: usize,
        rights: u32,
        inherit: bool,
        overlapped: bool,
        directory: bool,
        level: u32,
    ) -> Result<(u32, u64), u32> {
        let id = self.channels.next();
        if overlapped {
            self.io_attach(id)?
        }
        let result = (|| {
            let token = self.effective_token(slot).clone();
            let process = self
                .processes
                .inspect_mut(self.process_refs[slot].as_ref().unwrap())
                .unwrap();
            let end = End {
                id,
                owner: token.user(),
                level,
                rights,
                directory,
            };
            let r = self.endpoints.create(end).map_err(|_| FULL)?;
            let h = process.handles_mut().open(
                self.endpoints,
                &r,
                &token,
                end.valid_access(),
                HandleFlags {
                    inherit,
                    protect_close: false,
                },
            );
            self.endpoints
                .release(r)
                .ok()
                .expect("endpoint publication");
            h.map(|v| (v.raw(), id)).map_err(|_| FULL)
        })();
        if result.is_err() && overlapped {
            self.io_retire(id)
        }
        result
    }
    fn named_open(
        &mut self,
        slot: usize,
        op: u64,
        descriptor: u64,
        a: [u64; 8],
        out: u64,
    ) -> Result<u32, u32> {
        let len = usize::try_from(a[1]).map_err(|_| INVALID)?;
        if !(1..=247).contains(&len) {
            return Err(INVALID);
        }
        let mut name = [0u16; 256];
        name[..len].copy_from_slice(&self.text(slot, a[0], len).map_err(|_| FAULT)?[..len]);
        if name[..len].contains(&0) {
            return Err(INVALID);
        }
        // Preserve the server's spelling for ObjectNameInformation.
        fn fold(&c: &u16) -> u16 {
            if (97..=122).contains(&c) { c - 32 } else { c }
        }
        let owner = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .token()
            .user();
        let (mut policy, mut level) = if op == 1 {
            PipeAcl::capture(self, slot, descriptor, owner)?
        } else {
            (None, MEDIUM)
        };
        let mut found = 0;
        let mut available = None;
        let mut timeout = 0;
        let flags = a[2] as u32;
        let rights = flags & 3;
        let mode = a[3] as u32;
        let max = a[4] as u32;
        for (i, p) in self.channels.pipes.iter().enumerate() {
            if p.state == State::Free
                || p.id[0] == 0
                || !p.name.iter().map(fold).eq(name.iter().map(fold))
            {
                continue;
            }
            if p.owner != Some(owner) {
                return Err(DENIED);
            }
            found += 1;
            // Each additional server handle requires FILE_CREATE_PIPE_INSTANCE.
            if op == 1 {
                policy = p.policy;
                level = p.level;
                let desired = 4
                    | if rights & READ != 0 { 0x80000000 } else { 0 }
                    | if rights & WRITE != 0 { 0x40000000 } else { 0 };
                PipeAcl::check(policy.as_ref(), level, self, slot, owner, desired)?;
            }
            timeout = p.timeout;
            if op == 1
                && (flags & 0x80000 != 0
                    || p.access != rights
                    || p.max != max
                    || p.message != (mode & 4 != 0)
                    || a[6] as u32 != timeout)
            {
                return Err(DENIED);
            }
            if p.state == State::Listening {
                available = Some(i)
            }
        }
        if op == 1 {
            if !(1..=255).contains(&max)
                || rights == 0
                || mode & !15 != 0
                || mode & 6 == 2
                || flags & !0xc0080003 != 0
            {
                return Err(INVALID);
            }
            if found >= max {
                return Err(0xc00000ab);
            }
            // The pipe namespace does not admit names from below low integrity.
            if found == 0 && self.effective_token(slot).integrity() < LOW {
                return Err(DENIED);
            }
            return self.new_server(slot, name, owner, policy, level, a);
        }
        if found == 0 {
            return Err(0xc0000034);
        }
        if op == 3 {
            self.write(slot, out, &timeout).map_err(|_| FAULT)?;
            return Ok(if available.is_some() { 0 } else { WAIT });
        }
        let i = available.ok_or(0xc00000aeu32)?;
        // Derive minimum rights from the actual endpoint, independently
        // of the caller's additional requested file access.
        let pipe = &self.channels.pipes[i];
        let access = if pipe.policy.is_some() {
            a[3] as u32 | rights
        } else {
            rights
        };
        PipeAcl::check(pipe.policy.as_ref(), pipe.level, self, slot, owner, access)?;
        self.connect_pipe(slot, i, rights, a[7] != 0, flags & 0x40000000 != 0)
    }
    fn connect_pipe(
        &mut self,
        slot: usize,
        i: usize,
        rights: u32,
        inherit: bool,
        overlapped: bool,
    ) -> Result<u32, u32> {
        let server = self.channels.pipes[i].access;
        if rights & READ != 0 && server & WRITE == 0 || rights & WRITE != 0 && server & READ == 0 {
            return Err(DENIED);
        }
        let level = self.creator_level(slot);
        let (h, id) = self.open_endpoint(slot, rights, inherit, overlapped, false, level)?;
        let p = &mut self.channels.pipes[i];
        p.id[1] = id;
        p.pid[1] = self.pids[slot];
        p.mode[1] = 0;
        p.state = State::Connected;
        let ids = p.id;
        self.pump_channels(ids);
        Ok(h)
    }
    fn new_server(
        &mut self,
        slot: usize,
        name: [u16; 256],
        owner: Sid,
        policy: Option<PipeAcl>,
        level: u32,
        a: [u64; 8],
    ) -> Result<u32, u32> {
        let flags = a[2] as u32;
        let rights = flags & 3;
        let mode = a[3] as u32;
        let max = a[4] as u32;
        let i = self
            .channels
            .pipes
            .iter()
            .take(SERIAL)
            .position(|p| p.state == State::Free)
            .ok_or(FULL)?;
        let overlapped = flags & 0x40000000 != 0;
        let own = self.creator_level(slot);
        let (h, id) = self.open_endpoint(slot, rights, a[7] != 0, overlapped, false, own)?;
        let p = &mut self.channels.pipes[i];
        p.reset();
        p.name = name;
        p.state = State::Listening;
        p.owner = Some(owner);
        p.policy = policy;
        p.level = level;
        p.access = rights;
        p.id = [id, 0];
        p.pid = [self.pids[slot], 0];
        p.mode = [mode & 3, 0];
        p.message = mode & 4 != 0;
        p.max = max;
        p.quota = [
            (a[5] as u32).clamp(4096, CAP as u32),
            ((a[5] >> 32) as u32).clamp(4096, CAP as u32),
        ];
        p.timeout = a[6] as u32;
        Ok(h)
    }

    pub(crate) fn is_pipe_endpoint(&self, slot: usize, handle: u64) -> bool {
        self.io_reference(slot, handle, 0)
            .is_ok_and(|r| self.endpoints.inspect(r).is_ok())
    }

    pub(crate) fn open_pipe_directory(&mut self, slot: usize, inherit: bool) -> Result<u32, u32> {
        self.open_endpoint(slot, READ, inherit, false, true, MEDIUM)
            .map(|(h, _)| h)
    }

    // An empty relative name creates an instance accessible only by
    // handle. It can't collide with a nonempty Win32 pipe name.
    pub(crate) fn create_unnamed_pipe(
        &mut self,
        slot: usize,
        directory: u64,
        rights: u32,
        inherit: bool,
        quotas: u64,
        ms: u32,
    ) -> Result<u32, u32> {
        let r = self.io_reference(slot, directory, READ)?;
        let end = self.endpoints.inspect(r).map_err(|_| BAD)?;
        if !end.directory {
            return Err(INVALID);
        }
        let owner = self.effective_token(slot).user();
        let args = [
            0,
            0,
            u64::from(rights) | 0x40000000,
            0,
            1,
            quotas,
            ms.into(),
            inherit.into(),
        ];
        let level = self.creator_level(slot);
        self.new_server(slot, [0; 256], owner, None, level, args)
    }

    pub(crate) fn connect_unnamed_pipe(
        &mut self,
        slot: usize,
        server: u64,
        rights: u32,
        inherit: bool,
    ) -> Result<u32, u32> {
        let r = self.io_reference(slot, server, 0)?;
        let end = self.endpoints.inspect(r).map_err(|_| BAD)?;
        let (i, side) = self.channels.locate(end.id)?;
        let pipe = &self.channels.pipes[i];
        if i == SERIAL || side != 0 || pipe.name[0] != 0 || pipe.state != State::Listening {
            return Err(INVALID);
        }
        if pipe.owner != Some(self.effective_token(slot).user()) {
            return Err(DENIED);
        }
        self.connect_pipe(slot, i, rights, inherit, false)
    }

    pub(super) fn close_channel(&mut self, end: End) {
        self.io_retire(end.id);
        if let Ok((i, side)) = self.channels.locate(end.id) {
            let p = &mut self.channels.pipes[i];
            p.id[side] = 0;
            let ids = p.id;
            if i == SERIAL {
                p.incoming[side].clear();
                self.channels.serial[side] = serial::Port::new();
                self.pump_channels(ids);
                return;
            }
            p.state = if p.id[1 - side] == 0 {
                State::Free
            } else {
                State::Closed
            };
            self.pump_channels(ids);
        }
    }

    // Outputs are committed before consuming bytes. Unpublished writes occupy
    // only the unused tail of the queue, even when a user copy faults midway.
    fn channel_copy(
        &mut self,
        slot: usize,
        i: usize,
        side: usize,
        address: u64,
        n: usize,
        send: bool,
    ) -> Result<(), u32> {
        if !send {
            self.prepare_user_write(slot, address, n as u64)
                .map_err(|_| FAULT)?
        }
        let mut buffer = [0u8; 1024];
        let start = if send {
            self.channels.pipes[i].incoming[side].used
        } else {
            0
        };
        for k in (0..n).step_by(buffer.len()) {
            let len = (n - k).min(buffer.len());
            let addr = address.checked_add(k as u64).ok_or(FAULT)?;
            let range = start + k..start + k + len;
            if send {
                self.capture_user(slot, addr, &mut buffer[..len])
                    .map_err(|_| FAULT)?;
                self.channels.bytes[i][side][range].copy_from_slice(&buffer[..len]);
            } else {
                buffer[..len].copy_from_slice(&self.channels.bytes[i][side][range]);
                self.copy_to_user(slot, addr, &buffer[..len])
                    .map_err(|_| FAULT)?;
            }
        }
        Ok(())
    }
    fn channel_step(&mut self, slot: usize, id: u64, work: &mut Work) -> Result<(u32, u32), u32> {
        let (i, side) = self.channels.locate(id)?;
        let p = &self.channels.pipes[i];
        let mode = p.mode[side];
        if i == SERIAL {
            return self.serial_step(slot, side, work);
        }
        if work.kind == CONNECT {
            if side != 0 {
                return Err(INVALID);
            }
            return match p.state {
                State::Connected => Ok((0, 0)),
                State::Listening if mode & 1 != 0 => Err(0xc00000b3),
                State::Listening => Ok((WAIT, 0)),
                State::Closed => Err(CLOSING),
                _ => Err(GONE),
            };
        }
        if matches!(p.state, State::Disconnected | State::Listening) {
            return Err(GONE);
        }
        if work.kind == TRANSACT && mode & 2 == 0 {
            return Err(INVALID);
        }
        if matches!(work.kind, SEND | TRANSACT) {
            if p.state != State::Connected {
                return Err(CLOSING);
            }
            if p.message && work.size > CAP {
                return Err(FULL);
            }
            // Writes leave one end in order, so a later write cannot overtake
            // or split an unfinished byte-mode write.
            let order = work.order;
            let queued = self.completions.pending.iter().flatten().any(|op| {
                op.id == id
                    && op
                        .channel
                        .is_some_and(|w| matches!(w.kind, SEND | TRANSACT) && w.order < order)
            });
            let peer = 1 - side;
            let queue = &p.incoming[peer];
            let room = CAP - queue.used;
            // A message is queued whole. A byte-mode write of any size queues
            // what fits and waits for the reader to make room for the rest.
            let (n, blocked) = if p.message {
                let full = queue.count == queue.lengths.len();
                (work.size, room < work.size || full)
            } else {
                let n = room.min(work.size - work.sent);
                (n, n == 0 && work.sent < work.size)
            };
            if queued || blocked {
                return Ok((if mode & 1 == 0 { WAIT } else { 0 }, 0));
            }
            let address = work.address.checked_add(work.sent as u64).ok_or(FAULT)?;
            self.channel_copy(slot, i, peer, address, n, true)?;
            let p = &mut self.channels.pipes[i];
            let q = &mut p.incoming[peer];
            q.used += n;
            if p.message {
                q.lengths[q.count] = n;
                q.count += 1
            }
            work.sent += n;
            if work.sent < work.size && mode & 1 == 0 {
                return Ok((WAIT, n as u32));
            }
            if work.kind == SEND {
                return Ok((0, work.sent as u32));
            }
            work.kind = RECEIVE;
            work.address = work.reply;
            work.size = work.capacity;
        }
        let p = &self.channels.pipes[i];
        let q = &p.incoming[side];
        if q.used == 0 && q.count == 0 {
            if p.state == State::Closed {
                return Err(BROKEN);
            }
            if mode & 1 != 0 {
                return Err(0xc00000d9);
            }
            return Ok((WAIT, 0));
        }
        let offered = if mode & 2 != 0 { q.lengths[0] } else { q.used };
        let n = work.size.min(offered);
        self.channel_copy(slot, i, side, work.address, n, false)?;
        self.channels.consume(i, side, n);
        Ok((
            if mode & 2 != 0 && n < offered {
                MORE
            } else {
                0
            },
            n as u32,
        ))
    }

    /// Complete what a change to one pipe allows. `ids` names both its ends.
    fn pump_channels(&mut self, ids: [u64; 2]) {
        // Process in submission order even after a hole is reused by another
        // request. A read may unblock a write in the same pass or vice versa.
        loop {
            let mut after = 0;
            let mut progress = false;
            while let Some((index, id, slot, mut work)) = self
                .completions
                .pending
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| {
                    let op = entry.as_ref()?;
                    let work = op.channel?;
                    (ids.contains(&op.id) && work.order > after)
                        .then_some((i, op.id, op.slot, work))
                })
                .min_by_key(|v| v.3.order)
            {
                after = work.order;
                let old = work.kind;
                let (s, n) = self
                    .channel_step(slot, id, &mut work)
                    .unwrap_or_else(|e| (e, 0));
                if s == WAIT {
                    progress |= old != work.kind || n != 0;
                    self.completions.pending[index].as_mut().unwrap().channel = Some(work);
                } else {
                    self.io_finish(index, s, n);
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
    }
    pub(crate) fn channel_service(
        &mut self,
        slot: usize,
        op: u64,
        h: u64,
        arg: u64,
        out: u64,
    ) -> Result<u32, u32> {
        let a = if arg == 0 {
            [0; 8]
        } else {
            self.read::<[u64; 8]>(slot, arg).map_err(|_| FAULT)?
        };
        if (1..=3).contains(&op) {
            return self.named_open(slot, op, h, a, out);
        }
        if op == 12 {
            return self.serial_open(slot, a);
        }
        let access = match op {
            7 | RECEIVE => READ,
            SEND => WRITE,
            TRANSACT => READ | WRITE,
            _ => 0,
        };
        let r = self.io_reference(slot, h, access)?;
        if op == 0
            && let Ok(stream) = self.stream_objects.inspect(r)
        {
            return Ok(if stream.is_null_device() { 4 } else { 2 });
        }
        let id = self.endpoints.inspect(r).map_err(|_| BAD)?.id;
        if op == 0 {
            return Ok(if self.channels.pipes[SERIAL].id.contains(&id) {
                3
            } else {
                1
            });
        }
        let (i, side) = self.channels.locate(id)?;
        if op >= 13 || i == SERIAL && !matches!(op, RECEIVE | SEND) {
            if i != SERIAL || op < 13 {
                return Err(BAD);
            }
            return self.serial_control(slot, side, op, a, out);
        }
        let p = &mut self.channels.pipes[i];
        match op {
            4 => {
                let info = [
                    u32::from(side == 0) | if p.message { 4 } else { 0 },
                    p.quota[0],
                    p.quota[1],
                    p.max,
                    p.pid[0],
                    p.pid[1],
                ];
                self.write(slot, out, &info).map_err(|_| FAULT)?;
            }
            5 => {
                if a[0] > 3 || a[0] & 2 != 0 && !p.message {
                    return Err(INVALID);
                }
                p.mode[side] = a[0] as u32;
            }
            6 => {
                if side != 0 || !matches!(p.state, State::Connected | State::Closed) {
                    return Err(GONE);
                }
                p.state = State::Disconnected;
                let ids = p.id;
                p.id[1] = 0;
                p.pid[1] = 0;
                p.reset();
                self.pump_channels(ids)
            }
            7 => {
                let q = &p.incoming[side];
                if q.used == 0 && q.count == 0 && p.state == State::Closed {
                    return Err(BROKEN);
                }
                let first = if p.message && q.count != 0 {
                    q.lengths[0]
                } else {
                    q.used
                };
                let n = first.min(a[1] as usize);
                let remaining = if p.message { first as u32 } else { 0 };
                let info = [n as u32, q.used as u32, remaining.wrapping_sub(n as u32)];
                self.channel_copy(slot, i, side, a[0], n, false)?;
                self.write(slot, out, &info).map_err(|_| FAULT)?;
            }
            CONNECT..=TRANSACT => {
                if op == CONNECT {
                    if side != 0 {
                        return Err(INVALID);
                    }
                    if p.state == State::Connected {
                        if a[5] != 0 {
                            return Ok(0);
                        }
                        return Err(0xc00000b2);
                    }
                    if p.state == State::Disconnected {
                        p.state = State::Listening
                    }
                }
                self.prepare_user_write(slot, out, 4).map_err(|_| FAULT)?;
                let ov = a[2];
                let mut work = Work {
                    kind: op,
                    address: a[0],
                    size: a[1] as usize,
                    reply: a[3],
                    capacity: a[4] as usize,
                    sent: 0,
                    order: self.channels.next(),
                    started: if ov == 0 {
                        a[6]
                    } else {
                        self.clock.milliseconds()
                    },
                };
                let index = if ov != 0 {
                    let callback = if matches!(op, RECEIVE | SEND) {
                        a[7]
                    } else {
                        0
                    };
                    Some(self.io_begin(slot, id, ov, false, callback)?)
                } else {
                    None
                };
                let (status, n) = self
                    .channel_step(slot, id, &mut work)
                    .unwrap_or_else(|e| (e, 0));
                if let Some(index) = index {
                    if status == WAIT {
                        self.completions.pending[index].as_mut().unwrap().channel = Some(work);
                    } else {
                        self.io_immediate(index, status, n);
                    }
                }
                // A pending overlapped write reports its count on completion.
                let n = if index.is_some() && status == WAIT {
                    0
                } else {
                    n
                };
                let ids = self.channels.pipes[i].id;
                self.pump_channels(ids);
                self.write(slot, out, &n).map_err(|_| FAULT)?;
                if ov == 0 && status == WAIT && work.kind != op {
                    return Ok(0x104);
                }
                return Ok(status);
            }
            _ => return Err(INVALID),
        }
        Ok(0)
    }
}
