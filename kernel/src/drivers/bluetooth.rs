//! USB HCI, BR/EDR Secure Simple Pairing and two-channel profiles.
//! One local inquiry or outgoing pairing at a time. Never accept incoming
//! baseband connections, persist keys or expose raw commands to applications.
use super::{
    input::{Channel, Event, hid},
    xhci_protocol::InterruptEndpoint,
};
mod link;
mod playback;
mod sbc;
use link::Link;
pub use playback::Playback;
type Address = [u8; 6];
type Result<T> = core::result::Result<T, &'static str>;

pub struct Plan {
    pub config: u8,
    pub notify: InterruptEndpoint,
    pub input: u8,
    pub output: u8,
    pub packet: u16,
}
impl Plan {
    pub fn parse(raw: &[u8], speed: u8) -> Option<Self> {
        if raw.len() < 9
            || raw[..2] != [9, 2]
            || word(&raw[2..]) as usize != raw.len()
            || raw[5] == 0
        {
            return None;
        }
        let packet = match speed {
            1 => 64,
            3 => 512,
            _ => return None,
        };
        let (mut active, mut found) = (false, false);
        let (mut event, mut input, mut output) = (None, None, None);
        let mut tail = &raw[9..];
        while !tail.is_empty() {
            let size = usize::from(tail[0]);
            if size < 2 || size > tail.len() {
                return None;
            }
            let d = &tail[..size];
            tail = &tail[size..];
            match d[1] {
                4 => {
                    if size < 9 {
                        return None;
                    }
                    active = d[2..4] == [0, 0];
                    if active {
                        if found || d[4..8] != [3, 0xe0, 1, 1] {
                            return None;
                        }
                        found = true;
                    }
                }
                5 if active => {
                    if size < 7 || d[2] & 0x70 != 0 || d[2] & 15 == 0 {
                        return None;
                    }
                    let address = d[2];
                    let n = word(&d[4..]);
                    match (d[3], address >> 7) {
                        (3, 1) if event.is_none() && (1..=64).contains(&n) => {
                            let ep = InterruptEndpoint {
                                address,
                                packet: n,
                                interval: d[6],
                            };
                            ep.interval_exponent(speed)?;
                            event = Some(ep);
                        }
                        (2, 1) if n == packet && input.is_none() => input = Some(address),
                        (2, 0) if n == packet && output.is_none() => output = Some(address),
                        _ => return None,
                    }
                }
                _ => {}
            }
        }
        let notify = event?;
        if notify.address == input? {
            return None;
        }
        Some(Self {
            config: raw[5],
            notify,
            input: input?,
            output: output?,
            packet,
        })
    }
}
fn word(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

#[derive(Clone, Copy)]
struct Peer {
    addr: Address,
    kind: usize,
    page: u8,
}
impl Peer {
    fn id(self) -> u64 {
        let mut bytes = [0; 8];
        bytes[..6].copy_from_slice(&self.addr);
        bytes[6] = self.kind as u8 + 1;
        u64::from_le_bytes(bytes)
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum State {
    Absent,
    Idle,
    Finding,
    Pairing,
    Confirm,
    Passkey,
    Failed,
    Offline,
    Disconnecting,
}
const KEYS: usize = 0;
const MOUSE: usize = 1;
const AUDIO: usize = 2;
const EMPTY: [u8; 48] = [0; 48];

/// Small fixed FIFO for signaling. Media never waits in front of signaling.
struct Queue {
    entries: [[u8; 48]; 12],
    head: usize,
    len: usize,
}
impl Queue {
    const fn new() -> Self {
        Self {
            entries: [EMPTY; 12],
            head: 0,
            len: 0,
        }
    }
    fn reserve(&mut self) -> Result<&mut [u8; 48]> {
        if self.len == self.entries.len() {
            return Err("Bluetooth queue full");
        }
        let i = (self.head + self.len) % self.entries.len();
        self.len += 1;
        Ok(&mut self.entries[i])
    }
    fn pop(&mut self) -> Option<[u8; 48]> {
        if self.len == 0 {
            return None;
        }
        let i = self.head;
        self.head = (self.head + 1) % self.entries.len();
        self.len -= 1;
        Some(self.entries[i])
    }
    fn send(&mut self, handle: u16, cid: u16, body: &[u8]) -> Result<()> {
        if body.len() > 40 {
            return Err("Bluetooth signaling size");
        }
        let p = self.reserve()?;
        header(p, handle, cid, body.len());
        p[8..8 + body.len()].copy_from_slice(body);
        Ok(())
    }
}
fn header(p: &mut [u8], handle: u16, cid: u16, len: usize) {
    p[..2].copy_from_slice(&(handle | 0x2000).to_le_bytes());
    p[2..4].copy_from_slice(&(len as u16 + 4).to_le_bytes());
    p[4..6].copy_from_slice(&(len as u16).to_le_bytes());
    p[6..8].copy_from_slice(&cid.to_le_bytes());
}

/// USB packet boundaries can split both the HCI header and its payload.
struct Packet<const N: usize> {
    bytes: [u8; N],
    used: usize,
}
impl<const N: usize> Packet<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            used: 0,
        }
    }
    fn feed(&mut self, b: u8, header: usize) -> Result<bool> {
        self.bytes[self.used] = b;
        self.used += 1;
        if self.used < header {
            return Ok(false);
        }
        let n = header
            + if header == 2 {
                usize::from(self.bytes[1])
            } else {
                usize::from(word(&self.bytes[2..]))
            };
        if n > N {
            return Err("HCI size");
        }
        if self.used != n {
            return Ok(false);
        }
        self.used = 0;
        Ok(true)
    }
}

pub struct Radio {
    port: Option<(usize, u64)>,
    state: State,
    deadline: u64,
    number: u32,
    disconnect_requested: bool,
    peers: [Option<Peer>; 6],
    links: [Option<Link>; 3],
    target: Option<Peer>,
    events: Packet<257>,
    data: Packet<1032>,
    commands: Queue,
    signals: Queue,
    waiting: Option<u16>,
    allowed: bool,
    credits: u16,
    limit: u16,
    keys: Option<hid::Keyboard>,
    pointer: Option<Event>,
    lost: u8,
}
impl Radio {
    pub const fn new() -> Self {
        Self {
            port: None,
            state: State::Absent,
            deadline: 0,
            number: 0,
            disconnect_requested: false,
            peers: [None; 6],
            links: [const { None }; 3],
            target: None,
            events: Packet::new(),
            data: Packet::new(),
            commands: Queue::new(),
            signals: Queue::new(),
            waiting: None,
            allowed: true,
            credits: 0,
            limit: 0,
            keys: None,
            pointer: None,
            lost: 0,
        }
    }
    pub fn attach(&mut self, port: Option<(usize, u64)>) {
        if self.port == port {
            return;
        }
        self.reset();
        self.port = port;
        self.state = if port.is_some() {
            State::Idle
        } else {
            State::Absent
        };
    }
    fn reset(&mut self) {
        for i in 0..3 {
            self.remove(i)
        }
        self.peers = [None; 6];
        self.number = 0;
        self.disconnect_requested = false;
        self.target = None;
        self.commands = Queue::new();
        self.signals = Queue::new();
        self.waiting = None;
        self.allowed = true;
        self.limit = 0;
        self.credits = 0;
        self.events = Packet::new();
        self.data = Packet::new();
    }
    fn remove(&mut self, i: usize) {
        if self.links[i].take().is_some() {
            if i == KEYS {
                self.keys = None;
                self.lost |= 1
            }
            if i == MOUSE {
                self.pointer = None;
                self.lost |= 2
            }
        }
    }
    pub fn input(&mut self, now: u64) -> Option<Event> {
        if self.lost & 1 != 0 {
            self.lost &= !1;
            return Some(Event::Lost(Channel::Keyboard));
        }
        if self.lost & 2 != 0 {
            self.lost &= !2;
            return Some(Event::Lost(Channel::Mouse));
        }
        if let Some(e) = self.pointer.take() {
            return Some(e);
        }
        let k = self.keys.as_mut()?;
        k.pending().or_else(|| k.repeat(now)).map(Event::Key)
    }
    pub fn streaming(&self) -> bool {
        self.links[AUDIO].as_ref().is_some_and(|l| l.ready)
    }
    pub fn active(&self) -> bool {
        self.limit != 0 || self.state == State::Finding
    }
    pub fn pairing_audio(&self) -> bool {
        self.target.is_some_and(|p| p.kind == AUDIO)
    }
    pub fn fail(&mut self) {
        self.reset();
        self.state = State::Offline;
    }
    fn command(&mut self, op: u16, args: &[u8]) -> Result<()> {
        let p = self.commands.reserve()?;
        p[..2].copy_from_slice(&op.to_le_bytes());
        p[2] = args.len() as u8;
        p[3..3 + args.len()].copy_from_slice(args);
        Ok(())
    }
    pub fn next_command(&mut self) -> Option<[u8; 48]> {
        if !self.allowed || self.waiting.is_some() {
            return None;
        }
        let p = self.commands.pop()?;
        self.waiting = Some(word(&p));
        self.allowed = false;
        Some(p)
    }
    fn find(&mut self) -> Result<()> {
        self.command(0x0401, &[0x33, 0x8b, 0x9e, 5, 0])
    }
    fn done(&mut self, ok: bool) {
        self.target = None;
        self.number = 0;
        self.disconnect_requested = false;
        self.state = if ok { State::Idle } else { State::Failed };
    }
    fn drop_target(&mut self) -> Result<()> {
        let peer = self.target.ok_or("no Bluetooth target")?;
        if let Some(link) = &mut self.links[peer.kind] {
            link.ready = false;
            link.encrypted = false;
            let [a, b] = link.handle.to_le_bytes();
            self.state = State::Disconnecting;
            self.command(0x0406, &[a, b, 0x13])
        } else {
            self.done(false);
            Ok(())
        }
    }

    /// The shell passes back the displayed identity, never a mutable list index.
    /// Status packs state, SSP number and stereo readiness in bits 0, 8 and 40.
    /// Rows pack address, kind and connection state in bits 0, 48 and 56.
    /// Actions are Find, Connect, Yes, No and Disconnect (2 through 6).
    /// The shell host handles the test sound (7) on the render endpoint.
    pub fn panel(&mut self, op: u64, arg: u64, now: u64) -> u64 {
        let idle = matches!(self.state, State::Idle | State::Failed);
        match op {
            0 => {
                return self.state as u64
                    | (u64::from(self.number) << 8)
                    | (u64::from(self.streaming()) << 40);
            }
            1 => {
                let Some(Some(p)) = self.peers.get(arg as usize) else {
                    return 0;
                };
                let active = self.links[p.kind]
                    .as_ref()
                    .is_some_and(|l| l.peer.addr == p.addr && l.ready);
                return p.id() | (u64::from(active) << 56);
            }
            2 if idle || self.state == State::Offline => {
                self.state = State::Finding;
                self.deadline = now + 15000;
                for p in &mut self.peers {
                    if p.is_some_and(|p| {
                        self.links[p.kind]
                            .as_ref()
                            .is_none_or(|l| l.peer.addr != p.addr)
                    }) {
                        *p = None
                    }
                }
                if self.limit == 0 {
                    self.command(0x0c03, &[])
                } else {
                    self.find()
                }
            }
            3 | 6 if idle => {
                let Some(peer) = self.peers.iter().flatten().find(|p| p.id() == arg).copied()
                else {
                    return 0;
                };
                if let Some(link) = &self.links[peer.kind] {
                    if op != 6 || link.peer.addr != peer.addr {
                        return 0;
                    }
                    self.target = Some(peer);
                    self.deadline = now + 5000;
                    self.disconnect_requested = true;
                    self.drop_target()
                } else {
                    if op != 3 {
                        return 0;
                    }
                    self.target = Some(peer);
                    self.state = State::Pairing;
                    self.deadline = now + 60000;
                    let mut args = [0; 13];
                    args[..6].copy_from_slice(&peer.addr);
                    args[6..9].copy_from_slice(&[0x18, 0xcc, peer.page]);
                    args[12] = 1;
                    self.command(0x405, &args)
                }
            }
            4 | 5 if self.state == State::Confirm && arg == u64::from(self.number) => {
                self.state = State::Pairing;
                let peer = self.target.unwrap();
                if let Some(link) = &mut self.links[peer.kind] {
                    link.approved = op == 4;
                }
                self.command(if op == 4 { 0x42c } else { 0x42d }, &peer.addr)
            }
            _ => return 0,
        }
        .is_ok() as u64
    }

    pub fn event_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        for &b in bytes {
            if self.events.feed(b, 2)? {
                let p = self.events.bytes;
                self.events.bytes.fill(0);
                self.event(p[0], &p[2..2 + usize::from(p[1])])?;
            }
        }
        Ok(())
    }
    fn discovered(&mut self, addr: &[u8], page: u8, class: &[u8]) {
        if self.state != State::Finding
            || addr == [0; 6]
            || addr == [255; 6]
            || page > 2
            || self.peers.iter().flatten().any(|p| p.addr == addr)
        {
            return;
        }
        let kind = match (class[1] & 31, class[0] & 0xc0) {
            (5, 64) => KEYS,
            (5, 128) => MOUSE,
            (4, _) => AUDIO,
            _ => return,
        };
        if let Some(p) = self.peers.iter_mut().find(|p| p.is_none()) {
            *p = Some(Peer {
                addr: addr.try_into().unwrap(),
                page,
                kind,
            });
        }
    }
    fn completed(&mut self, op: u16, status: u8, reply: &[u8]) -> Result<()> {
        if op == 0 {
            return Ok(());
        }
        if self.waiting != Some(op) {
            return Err("unexpected HCI completion");
        }
        self.waiting = None;
        if status != 0 {
            if op == 0x406 || self.target.is_none() {
                return Err("HCI command failed");
            }
            return self.drop_target();
        }
        match op {
            0x0c03 => self.command(0x1005, &[]),
            0x1005 => {
                if reply.len() != 7 || word(reply) < 321 || word(&reply[3..]) == 0 {
                    return Err("HCI buffers");
                }
                self.limit = word(&reply[3..]);
                self.credits = self.limit;
                // Core 6.0 Vol 4 Part E 7.3.1. Select Classic discovery,
                // connection, security and error events. Leave LE and reserved bits clear.
                self.command(0x0c01, &[0xb7, 0x80, 0xe0, 0x02, 0x02, 0x40, 0x2f, 0x04])
            }
            0x0c01 => self.command(0x0c56, &[1]),
            0x0c56 => self.find(),
            _ => Ok(()),
        }
    }
    fn event(&mut self, code: u8, p: &[u8]) -> Result<()> {
        match (code, p) {
            (0x10 | 0x1a, _) => return Err("Bluetooth controller error"),
            (0x0e, [n, 0, 0]) => self.allowed = *n != 0,
            (0x0e, [n, a, b, status, reply @ ..]) => {
                self.allowed = *n != 0;
                self.completed(u16::from_le_bytes([*a, *b]), *status, reply)?
            }
            (0x0f, [status, n, a, b]) => {
                self.allowed = *n != 0;
                self.completed(u16::from_le_bytes([*a, *b]), *status, &[])?
            }
            (0x13, [n, entries @ ..]) if entries.len() == usize::from(*n) * 4 => {
                for e in entries.chunks_exact(4) {
                    if let Some(l) = self
                        .links
                        .iter_mut()
                        .flatten()
                        .find(|l| l.handle == word(e))
                    {
                        let count = word(&e[2..]).min(l.outstanding);
                        l.outstanding -= count;
                        self.credits += count;
                    }
                }
            }
            (1, [status]) if self.state == State::Finding => self.done(*status == 0),
            (2, [n, entries @ ..]) if entries.len() == usize::from(*n) * 14 => {
                let n = usize::from(*n);
                for i in 0..n {
                    self.discovered(
                        &entries[6 * i..6 * i + 6],
                        entries[6 * n + i],
                        &entries[9 * n + 3 * i..],
                    )
                }
            }
            (0x22 | 0x2f, [1, rest @ ..]) if rest.len() >= 14 => {
                self.discovered(&rest[..6], rest[6], &rest[8..])
            }
            (3, _) if p.len() == 11 => {
                let handle = word(&p[1..]);
                let Some(t) = self.target.filter(|t| {
                    t.addr == p[3..9]
                        && self.state == State::Pairing
                        && self.links[t.kind].is_none()
                }) else {
                    if p[0] == 0 {
                        return self.command(0x406, &[p[1], p[2], 0x13]);
                    }
                    return Ok(());
                };
                if p[0] != 0 {
                    self.done(false)
                } else if p[9] != 1
                    || handle > 0xeff
                    || self.links.iter().flatten().any(|l| l.handle == handle)
                {
                    return Err("unexpected HCI connection");
                } else {
                    self.links[t.kind] = Some(Link::new(t, handle));
                    self.command(0x411, &p[1..3])?;
                }
            }
            (5, [0, a, b, _]) => {
                if let Some(i) = self.links.iter().position(|l| {
                    l.as_ref()
                        .is_some_and(|l| l.handle == u16::from_le_bytes([*a, *b]))
                }) {
                    self.credits += self.links[i].as_ref().unwrap().outstanding;
                    self.remove(i);
                    if self.target.is_some_and(|t| t.kind == i) {
                        self.done(self.disconnect_requested)
                    }
                }
            }
            (0x17, _) if p.len() == 6 => self.command(0x40c, p)?,
            (0x16, _) if p.len() == 6 => self.command(0x40e, p)?,
            (0x34, _) if p.len() == 6 => self.command(0x42f, p)?,
            (0x31 | 0x33 | 0x3b, _)
                if p.len() >= 6
                    && self
                        .target
                        .is_some_and(|t| t.addr == p[..6] && self.links[t.kind].is_some())
                    && self.state == State::Pairing =>
            {
                if code == 0x31 {
                    let mut args = [0; 9];
                    args[..6].copy_from_slice(&p[..6]);
                    args[6] = 1; // DisplayYesNo, no OOB, no bonding
                    args[8] = u8::from(self.target.unwrap().kind == KEYS); // Require MITM for keyboards.
                    self.command(0x42b, &args)?;
                } else if p.len() == 10 {
                    self.number = u32::from_le_bytes(p[6..].try_into().unwrap());
                    if self.number > 999999 {
                        return Err("SSP number");
                    }
                    if code == 0x3b {
                        let peer = self.target.unwrap();
                        self.links[peer.kind].as_mut().unwrap().approved = true;
                    }
                    self.state = if code == 0x33 {
                        State::Confirm
                    } else {
                        State::Passkey
                    };
                }
            }
            (6 | 8, _) if p.len() >= 3 => {
                let Some(i) = self
                    .links
                    .iter()
                    .position(|l| l.as_ref().is_some_and(|l| l.handle == word(&p[1..])))
                else {
                    return Ok(());
                };
                if self.target.is_none_or(|t| t.kind != i) || self.state == State::Disconnecting {
                    if code == 8 && (p[0] != 0 || !matches!(p.get(3), Some(1 | 2))) {
                        return Err("encryption lost");
                    }
                    return Ok(());
                }
                if p[0] != 0 || self.state == State::Confirm {
                    return self.drop_target();
                }
                let link = self.links[i].as_mut().unwrap();
                if code == 6 {
                    if !link.approved {
                        return self.drop_target();
                    }
                    link.authenticated = true;
                    self.state = State::Pairing;
                    self.command(0x413, &[p[1], p[2], 1])?;
                } else if link.authenticated && matches!(p.get(3), Some(1 | 2)) {
                    if !link.encrypted {
                        link.encrypted = true;
                        link.connect(0, &mut self.signals)?
                    }
                } else {
                    return self.drop_target();
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn acl_bytes(&mut self, bytes: &[u8], now: u64) -> Result<bool> {
        let mut input = false;
        for &b in bytes {
            if !self.data.feed(b, 4)? {
                continue;
            }
            let tag = word(&self.data.bytes);
            if tag >> 12 != 1 && tag >> 12 != 2 {
                continue;
            }
            let Some(i) = self
                .links
                .iter()
                .position(|l| l.as_ref().is_some_and(|l| l.handle == tag & 0xfff))
            else {
                continue;
            };
            let link = self.links[i].as_mut().unwrap();
            let n = usize::from(word(&self.data.bytes[2..]));
            let report = link.receive(
                tag >> 12 == 2,
                &self.data.bytes[4..4 + n],
                &mut self.signals,
            );
            if let Err(reason) = report {
                if self.target.is_some_and(|p| p.kind != i) {
                    return Err(reason);
                }
                self.target = Some(link.peer);
                self.deadline = now + 5000;
                self.drop_target()?;
                continue;
            }
            if link.ready && self.target.is_some_and(|t| t.kind == i) {
                self.done(true)
            }
            if let Ok(Some(report)) = report {
                if i == KEYS {
                    self.keys
                        .get_or_insert_with(hid::Keyboard::default)
                        .report(&report[2..], now)
                } else {
                    self.pointer = hid::mouse(&report[2..5], None).map(Event::Pointer)
                }
                input = true;
            }
        }
        Ok(input)
    }
    pub fn tick(&mut self, now: u64) -> Result<()> {
        if !matches!(
            self.state,
            State::Absent | State::Idle | State::Offline | State::Failed
        ) && now >= self.deadline
        {
            return Err("Bluetooth timeout");
        }
        Ok(())
    }
    pub fn outgoing(&mut self, now: u64, audio: &mut Playback, p: &mut [u8; 512]) -> usize {
        if self.credits == 0 {
            return 0;
        }
        while let Some(signal) = self.signals.pop() {
            let Some(l) = self
                .links
                .iter_mut()
                .flatten()
                .find(|l| l.handle == word(&signal) & 0xfff && l.encrypted)
            else {
                continue;
            };
            let n = usize::from(word(&signal[2..])) + 4;
            p[..n].copy_from_slice(&signal[..n]);
            l.outstanding += 1;
            self.credits -= 1;
            return n;
        }
        if let Some(l) = &mut self.links[AUDIO]
            && l.ready
            && audio.media(now, &mut p[8..])
        {
            header(p, l.handle, l.media(), playback::SIZE);
            l.outstanding += 1;
            self.credits -= 1;
            return 8 + playback::SIZE;
        }
        0
    }
}
