//! Active-open IPv4 streams, RFC 9293. Each direction has one ring that a
//! window without scaling can fill. No SACK, passive opens or fragmentation.
use super::{transport::Route, *};

mod receiver;
mod sender;
#[cfg(test)]
mod tests;
use receiver::Receiver;
use sender::Sender;

const FIN: u8 = 1;
const SYN: u8 = 2;
const RST: u8 = 4;
const PSH: u8 = 8;
const ACK: u8 = 16;
const AGAIN: u32 = 10035;
const SEGMENT: usize = FRAME_BYTES - 14 - 20;
const MAXIMUM_MSS: usize = SEGMENT - 20;
// The limit for a peer that states none, and for paths that lose larger
// packets without a report.
const DEFAULT_MSS: usize = 536;
const CAPACITY: usize = 65536;
// A sender waits for this much room, or it would wake for every segment.
const WRITABLE: usize = 2048;
// Give up after this long without progress.
const PATIENCE: u64 = 15000;

type Ring = [u8; CAPACITY];

/// Both rings of one stream.
pub struct Rings {
    send: Ring,
    receive: Ring,
}
impl Rings {
    pub const EMPTY: Self = Self {
        send: [0; CAPACITY],
        receive: [0; CAPACITY],
    };
}

fn store(ring: &mut Ring, sequence: u32, bytes: &[u8]) {
    let start = sequence as usize % CAPACITY;
    let first = bytes.len().min(CAPACITY - start);
    ring[start..start + first].copy_from_slice(&bytes[..first]);
    ring[..bytes.len() - first].copy_from_slice(&bytes[first..]);
}

fn load(ring: &Ring, sequence: u32, bytes: &mut [u8]) {
    let start = sequence as usize % CAPACITY;
    let (first, rest) = bytes.split_at_mut(bytes.len().min(CAPACITY - start));
    first.copy_from_slice(&ring[start..start + first.len()]);
    rest.copy_from_slice(&ring[..rest.len()]);
}

/// Whether sequence number `a` comes after `b`.
fn after(a: u32, b: u32) -> bool {
    a.wrapping_sub(b) as i32 > 0
}

// The probe timer is independent of retransmission
// for application data, SYN and FIN. All deadlines use monotonic milliseconds.
struct KeepAlive {
    next: u64,
    idle_ms: u32,
    interval_ms: u32,
    probes: u8,
}

impl KeepAlive {
    fn idle(now: u64, idle_ms: u32, interval_ms: u32) -> Self {
        Self {
            next: now.saturating_add(u64::from(idle_ms)),
            idle_ms,
            interval_ms,
            probes: 0,
        }
    }
}

pub(super) struct Stream {
    owner: u32,
    token: u32,
    route: Route,
    peer: Ip,
    port: u16,
    local: u16,
    // Until the peer answers the SYN, `first` is its sequence number.
    send: Sender,
    receive: Receiver,
    syn: bool,
    retry: u64,
    attempts: u8,
    shutdown: bool,
    detached: bool,
    finished: bool,
    deadline: u64,
    keepalive: Option<KeepAlive>,
    error: u32,
    // A waiting program could go on since this was last reported.
    changed: bool,
}

fn number(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().unwrap())
}

/// The peer's largest segment from the options of its SYN.
fn peer_mss(mut options: &[u8]) -> Option<usize> {
    let mut mss = DEFAULT_MSS;
    while let Some(&kind) = options.first() {
        if kind == 0 {
            break;
        }
        if kind == 1 {
            options = &options[1..];
            continue;
        }
        let length = usize::from(*options.get(1)?);
        if length < 2 || length > options.len() {
            return None;
        }
        if kind == 2 {
            if length != 4 {
                return None;
            }
            mss = MAXIMUM_MSS.min(be16(options, 2)?.into());
            if mss == 0 {
                return None;
            }
        }
        options = &options[length..];
    }
    Some(mss)
}

impl Stream {
    pub(super) fn owned(&self, owner: u32) -> bool {
        !self.detached && self.owner == owner
    }

    pub(super) fn retired(&self, now: u64) -> bool {
        self.detached
            && (self.error != 0
                || now >= self.deadline
                || self.finished && self.receive.eof && self.receive.acks == 0)
    }

    pub(super) fn learn(&mut self, ip: Ip, mac: Mac) {
        self.route.learn(ip, mac);
    }

    fn fail(&mut self, error: u32) {
        self.error = error;
        self.changed = true;
    }

    fn writable(&self) -> bool {
        !self.shutdown && self.send.room() >= WRITABLE
    }

    /// The owner, if something changed for it since the last call.
    pub(super) fn take_change(&mut self) -> Option<u32> {
        core::mem::take(&mut self.changed).then_some(self.owner)
    }

    fn restart_keepalive(&mut self, now: u64) {
        if let Some(timer) = &mut self.keepalive {
            timer.next = now.saturating_add(u64::from(timer.idle_ms));
            timer.probes = 0;
        }
    }

    pub(super) fn poll(
        &mut self,
        now: u64,
        mac: Mac,
        c: Config,
        rings: &Rings,
        out: &mut [u8; FRAME_BYTES],
    ) -> Option<usize> {
        if self.error != 0 {
            return None;
        }
        let pending = self.syn || self.send.pending();
        if pending && now >= self.deadline {
            self.fail(10060);
            return None;
        }
        if self.route.mac == [0; 6] {
            return self.route.resolve(now, mac, c.address, out);
        }
        let segment = &mut out[34..];
        let mut flags = ACK;
        let mut seq = self.send.end();
        let mut n = 20;
        if self.syn {
            if now < self.retry {
                return None;
            }
            self.retry = now.saturating_add(1000u64 << self.attempts.min(3));
            self.attempts = self.attempts.saturating_add(1);
            flags = SYN;
            seq = self.send.first;
            segment[20..22].copy_from_slice(&[2, 4]);
            segment[22..24].copy_from_slice(&(MAXIMUM_MSS as u16).to_be_bytes());
            n += 4;
        } else if let Some(part) = self.send.poll(now) {
            seq = self.send.first.wrapping_add(part.offset as u32);
            load(&rings.send, seq, &mut segment[20..20 + part.length]);
            n += part.length;
            if part.fin {
                flags |= FIN;
            }
            if part.length != 0 && part.offset + part.length == self.send.queued {
                flags |= PSH;
            }
            // Repeated acknowledgments count only without data.
            if self.receive.acks == 1 {
                self.receive.acks = 0;
            }
        } else if self.receive.acks != 0 {
            self.receive.acks -= 1;
        } else {
            let timer = self.keepalive.as_mut()?;
            if pending || self.shutdown || self.receive.eof || now < timer.next {
                return None;
            }
            if timer.probes == 10 {
                self.fail(10052); // WSAENETRESET for outstanding operations.
                return None;
            }
            timer.probes += 1;
            timer.next = now.saturating_add(u64::from(timer.interval_ms));
            // RFC 9293 section 3.8.4. No payload and no sequence space consumed.
            seq = seq.wrapping_sub(1);
        }
        let window = if self.syn { u16::MAX } else { self.receive.window(self.send.mss) };
        segment[..2].copy_from_slice(&self.local.to_be_bytes());
        segment[2..4].copy_from_slice(&self.port.to_be_bytes());
        segment[4..8].copy_from_slice(&seq.to_be_bytes());
        segment[8..12].copy_from_slice(&self.receive.next.to_be_bytes());
        segment[12] = if self.syn { 6 << 4 } else { 5 << 4 };
        segment[13] = flags;
        segment[14..16].copy_from_slice(&window.to_be_bytes());
        segment[16..20].fill(0);
        let check = transport_checksum(c.address, self.peer, 6, &segment[..n]);
        segment[16..18].copy_from_slice(&check.to_be_bytes());
        Some(ipv4_header(
            out,
            mac,
            self.route.mac,
            c.address,
            self.peer,
            6,
            n,
        ))
    }

    fn connected(&mut self, now: u64, p: &[u8], options: &[u8]) {
        let (flags, seq, ack) = (p[13], number(&p[4..]), number(&p[8..]));
        if self.attempts == 0 || flags & ACK == 0 || ack != self.send.first.wrapping_add(1) {
            return;
        }
        if flags & RST != 0 {
            self.fail(10061);
            return;
        }
        if flags & (SYN | FIN) != SYN {
            return;
        }
        let Some(mss) = peer_mss(options) else {
            return;
        };
        let window = u16::from_be_bytes([p[14], p[15]]).into();
        self.restart_keepalive(now);
        self.send.start(now, seq, ack, window, mss, self.attempts > 1);
        self.receive.start(seq.wrapping_add(1));
        self.syn = false;
        self.changed = true;
    }

    /// Whether a packet belongs to this stream and is intact.
    pub(super) fn matches(&self, c: Config, ip: &Ipv4<'_>) -> bool {
        let p = ip.payload;
        // ARP selects the outbound hop. Replies can arrive through another
        // Ethernet peer, so demultiplex TCP by the address and port pair.
        self.error == 0
            && ip.dst == c.address
            && ip.src == self.peer
            && p.len() >= 20
            && be16(p, 0) == Some(self.port)
            && be16(p, 2) == Some(self.local)
            && transport_checksum(ip.src, ip.dst, 6, p) == 0
    }

    /// Process a segment that `matches` has accepted.
    pub(super) fn receive(&mut self, now: u64, p: &[u8], rings: &mut Rings) {
        let header = usize::from(p[12] >> 4) * 4;
        if header < 20 || header > p.len() {
            return;
        }
        if self.syn {
            self.connected(now, p, &p[20..header]);
            return;
        }
        let flags = p[13];
        let seq = number(&p[4..]);
        let ack = number(&p[8..]);
        let data = &p[header..];
        let fin = flags & FIN != 0;
        let admitted = self.receive.admits(seq, data.len() + usize::from(fin));
        if flags & RST != 0 {
            // Only the exact position proves that the peer sent this. It
            // repeats a real reset in answer to our acknowledgment (RFC 5961).
            if seq == self.receive.next {
                // After both FINs nothing is lost (RFC 9293, 3.10.7.4).
                if !(self.finished && self.receive.eof) {
                    self.fail(10054);
                }
            } else if admitted {
                self.receive.owe();
            }
            return;
        }
        let advance = ack.wrapping_sub(self.send.first) as i32;
        if !admitted
            || flags & SYN != 0
            || advance > self.send.highest as i32
            || advance < -i32::from(u16::MAX)
        {
            self.receive.owe();
            return;
        }
        if flags & ACK == 0 {
            return;
        }
        self.restart_keepalive(now);
        let before = (self.receive.next, self.writable());
        if advance >= 0 {
            let window = u16::from_be_bytes([p[14], p[15]]).into();
            let fin_sent = self.send.fin;
            if self.send.acknowledge(now, seq, ack, window, data.is_empty() && !fin)
                || window == 0 && !self.detached
            {
                // A peer that answers but has no room is still alive. After
                // a close it must not hold one of the few streams for that.
                self.deadline = now.saturating_add(PATIENCE);
            }
            self.finished |= fin_sent && !self.send.fin;
        }
        self.receive.accept(&mut rings.receive, seq, data, fin);
        self.changed |= before != (self.receive.next, self.writable());
    }

    /// A router reported that a packet of this stream did not fit into `mtu`.
    pub(super) fn too_big(&mut self, peer: Ip, head: &[u8], mtu: usize) {
        if !self.syn
            && peer == self.peer
            && be16(head, 0) == Some(self.local)
            && be16(head, 2) == Some(self.port)
            // Only a router on the path knows what is in flight.
            && (number(&head[4..]).wrapping_sub(self.send.first) as usize) < self.send.highest
        {
            self.send.shrink(mtu.saturating_sub(40));
        }
    }
}

impl Client {
    pub fn endpoints(&self) -> impl Iterator<Item = deados_abi::TcpEndpoint> + '_ {
        let address = self.config().map(|(config, _)| config.address);
        self.transport
            .streams
            .iter()
            .flatten()
            .filter_map(move |s| {
                if s.error != 0 || (s.finished && s.receive.eof) {
                    return None;
                }
                let state = if s.syn {
                    3 // SYN_SENT
                } else if s.finished {
                    7 // FIN_WAIT_2
                } else if s.shutdown {
                    if s.receive.eof { 10 } else { 6 } // LAST_ACK or FIN_WAIT_1
                } else if s.receive.eof {
                    8 // CLOSE_WAIT
                } else {
                    5 // ESTABLISHED
                };
                Some(deados_abi::TcpEndpoint {
                    local: address?,
                    remote: s.peer,
                    local_port: s.local,
                    remote_port: s.port,
                    owner: s.owner,
                    state,
                })
            })
    }

    pub fn port_in_use(&self, port: u16) -> bool {
        self.transport.streams.iter().flatten().any(|s| s.local == port)
    }

    pub fn connect(
        &mut self,
        now: u64,
        owner: u32,
        token: u32,
        peer: Ip,
        port: u16,
        seq: u32,
    ) -> Result<(Ip, u16), u32> {
        self.connect_from(now, owner, token, peer, port, seq, None, |_| true)
    }

    pub fn connect_from(
        &mut self,
        now: u64,
        owner: u32,
        token: u32,
        peer: Ip,
        port: u16,
        seq: u32,
        bound: Option<u16>,
        available: impl Fn(u16) -> bool,
    ) -> Result<(Ip, u16), u32> {
        let (c, _) = self.config().ok_or(10051u32)?;
        let route = Route::new(c, peer).ok_or(10051u32)?;
        if port == 0 {
            return Err(10049);
        }
        if self.owns_stream(owner, token) {
            return Err(10055);
        }
        if !self.transport.lent() {
            return Err(10055);
        }
        let streams = &mut self.transport.streams;
        let index = streams.iter().position(Option::is_none).ok_or(10055u32)?;
        // Tokens are process-local. Even identical low bits must produce
        // distinct local ports, including during another flow's teardown.
        let occupied = |p| streams.iter().flatten().any(|s| s.local == p);
        let local = match bound {
            Some(p) if p == 0 || occupied(p) => return Err(10048),
            Some(p) => p,
            None => (0..16384)
                .map(|i| 49152 | (token as u16).wrapping_add(i))
                .find(|&p| !occupied(p) && available(p))
                .ok_or(10048u32)?,
        };
        streams[index] = Some(Stream {
            owner,
            token,
            route,
            peer,
            port,
            local,
            send: Sender::new(seq),
            receive: Receiver::default(),
            syn: true,
            retry: 0,
            attempts: 0,
            shutdown: false,
            detached: false,
            finished: false,
            deadline: now.saturating_add(PATIENCE),
            keepalive: None,
            error: 0,
            changed: false,
        });
        Ok((c.address, local))
    }

    pub fn owns_stream(&self, owner: u32, token: u32) -> bool {
        self.transport
            .streams
            .iter()
            .flatten()
            .any(|s| s.owned(owner) && s.token == token)
    }

    fn stream(&mut self, owner: u32, token: u32) -> Result<(&mut Stream, &mut Rings), u32> {
        self.transport
            .streams()
            .find(|(s, _)| s.owned(owner) && s.token == token)
            .ok_or(10057)
    }

    /// The stream, once it is connected and unless it has failed.
    fn open_stream(&mut self, owner: u32, token: u32) -> Result<(&mut Stream, &mut Rings), u32> {
        let (stream, rings) = self.stream(owner, token)?;
        match stream.error {
            0 if stream.syn => Err(AGAIN),
            0 => Ok((stream, rings)),
            error => Err(error),
        }
    }

    pub fn set_keepalive(
        &mut self,
        now: u64,
        owner: u32,
        token: u32,
        timing: Option<(u32, u32)>,
    ) -> Result<(), u32> {
        let (stream, _) = self.stream(owner, token)?;
        if stream.error != 0 {
            return Err(stream.error);
        }
        stream.keepalive = timing.map(|(idle, interval)| KeepAlive::idle(now, idle, interval));
        Ok(())
    }

    /// Send short segments at once instead of waiting for acknowledgments.
    pub fn set_nodelay(&mut self, owner: u32, token: u32, on: bool) -> Result<(), u32> {
        let (stream, _) = self.stream(owner, token)?;
        stream.send.nodelay = on;
        Ok(())
    }

    /// Unread bytes, end of stream and whether there is room to send.
    pub fn stream_status(&mut self, owner: u32, token: u32) -> Result<(usize, bool, bool), u32> {
        let (s, _) = self.open_stream(owner, token)?;
        Ok((
            s.receive.used,
            s.receive.eof,
            s.writable(),
        ))
    }

    /// Whether one of the TCP_WAIT conditions in `wanted` holds. `changes`
    /// reports whenever this could have become true.
    pub fn stream_ready(&self, owner: u32, token: u32, wanted: u64) -> bool {
        use deados_abi::{TCP_WAIT_CONNECTED, TCP_WAIT_ERROR, TCP_WAIT_READ, TCP_WAIT_WRITE};
        let mut streams = self.transport.streams.iter().flatten();
        let holds = match streams.find(|s| s.owned(owner) && s.token == token) {
            Some(s) if s.error == 0 => {
                if s.syn {
                    return false;
                }
                let read = s.receive.used != 0 || s.receive.eof;
                TCP_WAIT_CONNECTED
                    | if read { TCP_WAIT_READ } else { 0 }
                    | if s.writable() { TCP_WAIT_WRITE } else { 0 }
            }
            _ => TCP_WAIT_ERROR,
        };
        holds & wanted != 0
    }

    /// How much `send` accepts now.
    pub fn send_room(&mut self, owner: u32, token: u32) -> Result<usize, u32> {
        let (s, _) = self.open_stream(owner, token)?;
        if s.shutdown {
            return Err(10058);
        }
        match s.send.room() {
            0 => Err(AGAIN),
            room => Ok(room),
        }
    }

    pub fn send(&mut self, now: u64, owner: u32, token: u32, bytes: &[u8]) -> Result<usize, u32> {
        self.send_room(owner, token)?;
        let (s, rings) = self.stream(owner, token)?;
        if !s.send.pending() {
            s.deadline = now.saturating_add(PATIENCE);
        }
        Ok(s.send.queue(&mut rings.send, bytes))
    }

    /// Copy unread bytes after the first `skip` ones. They stay unread.
    pub fn peek(
        &mut self,
        owner: u32,
        token: u32,
        skip: usize,
        out: &mut [u8],
    ) -> Result<usize, u32> {
        let (s, rings) = self.open_stream(owner, token)?;
        if s.receive.used == 0 && !s.receive.eof && !out.is_empty() {
            return Err(AGAIN);
        }
        Ok(s.receive.read(&rings.receive, skip, out))
    }

    /// Drop bytes that `peek` has returned. Returns whether the peer should
    /// hear about the space.
    pub fn consume(&mut self, owner: u32, token: u32, count: usize) -> Result<bool, u32> {
        let (s, _) = self.open_stream(owner, token)?;
        if count > s.receive.used {
            return Err(10022);
        }
        s.receive.consume(count, s.send.mss);
        Ok(s.receive.acks != 0)
    }

    pub fn shutdown(&mut self, now: u64, owner: u32, token: u32) -> Result<(), u32> {
        let (s, _) = self.open_stream(owner, token)?;
        if !s.shutdown {
            s.shutdown = true;
            if !s.send.pending() {
                s.deadline = now.saturating_add(PATIENCE);
            }
            s.send.fin = true;
        }
        Ok(())
    }

    pub fn close_stream(&mut self, now: u64, owner: u32, token: u32) -> Result<(), u32> {
        let slot = self
            .transport
            .streams
            .iter_mut()
            .find(|slot| {
                slot.as_ref()
                    .is_some_and(|s| s.owned(owner) && s.token == token)
            })
            .ok_or(10057u32)?;
        if slot.as_ref().is_some_and(|s| s.syn || s.error != 0) {
            *slot = None;
        } else {
            // Detach the application immediately. The NIC still owes the
            // peer any acknowledged-to-user data followed by a FIN.
            self.shutdown(now, owner, token)?;
            let (s, _) = self.stream(owner, token)?;
            s.detached = true;
            s.deadline = now.saturating_add(PATIENCE);
        }
        Ok(())
    }
}
