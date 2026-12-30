//! Small active-open IPv4 stream, RFC 9293. One segment in flight,
//! cumulative ACKs, no IP fragmentation, SACK, scaling or passive opens.
use super::{transport::Route, *};

const FIN: u8 = 1;
const SYN: u8 = 2;
const RST: u8 = 4;
const ACK: u8 = 16;
const AGAIN: u32 = 10035;
// This Ethernet profile accepts full-size IPv4 datagrams. Outbound
// traffic keeps the conservative limit until we support path MTU discovery.
const RECEIVE_MSS: u16 = (FRAME_BYTES - 14 - 20 - 20) as u16;
pub const MSS: usize = 536;
const WINDOW: usize = 4096;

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
    seq: u32,
    next: u32,
    peer_window: u16,
    mss: usize,
    syn: bool,
    shutdown: bool,
    detached: bool,
    finished: bool,
    eof: bool,
    ack: bool,
    retry: u64,
    attempts: u8,
    deadline: u64,
    keepalive: Option<KeepAlive>,
    error: u32,
    out: [u8; MSS],
    sent: usize,
    input: [u8; WINDOW],
    used: usize,
}

fn number(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().unwrap())
}

impl Stream {
    pub(super) fn owned(&self, owner: u32) -> bool {
        !self.detached && self.owner == owner
    }

    pub(super) fn retired(&self, now: u64) -> bool {
        self.detached
            && (self.error != 0 || now >= self.deadline || self.finished && self.eof && !self.ack)
    }

    pub(super) fn learn(&mut self, ip: Ip, mac: Mac) {
        self.route.learn(ip, mac);
    }

    fn restart_keepalive(&mut self, now: u64) {
        if let Some(timer) = &mut self.keepalive {
            timer.next = now.saturating_add(u64::from(timer.idle_ms));
            timer.probes = 0;
        }
    }

    fn sending_fin(&self) -> bool {
        !self.syn && self.shutdown && self.sent == 0 && !self.finished
    }

    pub(super) fn poll(
        &mut self,
        now: u64,
        mac: Mac,
        c: Config,
        out: &mut [u8; FRAME_BYTES],
    ) -> Option<usize> {
        if self.error != 0 {
            return None;
        }
        let pending = self.syn || self.sent != 0 || self.sending_fin();
        if pending && now >= self.deadline {
            self.error = 10060;
            return None;
        }
        if self.route.mac == [0; 6] {
            return self.route.resolve(now, mac, c.address, out);
        }
        let send = pending && now >= self.retry;
        let probe = !self.ack && !send;
        if probe {
            let timer = self.keepalive.as_mut()?;
            if pending || self.shutdown || self.eof || now < timer.next {
                return None;
            }
            if timer.probes == 10 {
                self.error = 10052; // WSAENETRESET for outstanding operations.
                return None;
            }
            timer.probes += 1;
            timer.next = now.saturating_add(u64::from(timer.interval_ms));
        }
        let mut segment = [0; 20 + MSS];
        segment[..2].copy_from_slice(&self.local.to_be_bytes());
        segment[2..4].copy_from_slice(&self.port.to_be_bytes());
        let seq = if probe {
            // RFC 9293 section 3.8.4. No payload and no sequence space consumed.
            self.seq.wrapping_sub(1)
        } else if send {
            self.seq
        } else {
            self.seq.wrapping_add(
                self.sent as u32 + u32::from(self.sending_fin() && self.attempts != 0),
            )
        };
        segment[4..8].copy_from_slice(&seq.to_be_bytes());
        segment[8..12].copy_from_slice(&self.next.to_be_bytes());
        segment[12] = 5 << 4;
        segment[13] = ACK;
        let mut n = 20;
        if send {
            self.retry = now.saturating_add(1000u64 << self.attempts.min(3));
            self.attempts = self.attempts.saturating_add(1);
            if self.syn {
                segment[13] = SYN;
                segment[12] = 6 << 4;
                segment[20..22].copy_from_slice(&[2, 4]);
                segment[22..24].copy_from_slice(&RECEIVE_MSS.to_be_bytes());
                n += 4;
            } else if self.sent > 0 {
                segment[13] |= 8;
                segment[20..20 + self.sent].copy_from_slice(&self.out[..self.sent]);
                n += self.sent;
            } else {
                segment[13] |= FIN;
            }
        }
        self.ack = false;
        segment[14..16].copy_from_slice(&((WINDOW - self.used) as u16).to_be_bytes());
        let check = transport_checksum(c.address, self.peer, 6, &segment[..n]);
        segment[16..18].copy_from_slice(&check.to_be_bytes());
        Some(ipv4(
            out,
            mac,
            self.route.mac,
            c.address,
            self.peer,
            6,
            &segment[..n],
        ))
    }

    pub(super) fn receive(&mut self, now: u64, c: Config, ip: &Ipv4<'_>) {
        let p = ip.payload;
        // ARP selects the outbound hop. Replies can arrive through another
        // Ethernet peer, so demultiplex TCP by the address and port pair.
        if self.error != 0
            || ip.dst != c.address
            || ip.src != self.peer
            || p.len() < 20
            || be16(p, 0) != Some(self.port)
            || be16(p, 2) != Some(self.local)
            || transport_checksum(ip.src, ip.dst, 6, p) != 0
        {
            return;
        }
        let header = usize::from(p[12] >> 4) * 4;
        if header < 20 || header > p.len() {
            return;
        }
        let flags = p[13];
        let seq = number(&p[4..]);
        let ack = number(&p[8..]);
        let window = u16::from_be_bytes([p[14], p[15]]);
        if self.syn {
            if self.attempts == 0 || flags & ACK == 0 || ack != self.seq.wrapping_add(1) {
                return;
            }
            if flags & RST != 0 {
                self.error = 10061;
                return;
            }
            if flags & (SYN | FIN) != SYN {
                return;
            }
            let mut opts = &p[20..header];
            let mut mss = MSS;
            while let Some(&kind) = opts.first() {
                if kind == 0 {
                    break;
                }
                if kind == 1 {
                    opts = &opts[1..];
                    continue;
                }
                if opts.len() < 2 {
                    return;
                }
                let len = opts[1] as usize;
                if len < 2 || len > opts.len() {
                    return;
                }
                if kind == 2 {
                    if len != 4 {
                        return;
                    }
                    mss = MSS.min(u16::from_be_bytes([opts[2], opts[3]]) as usize);
                    if mss == 0 {
                        return;
                    }
                }
                opts = &opts[len..];
            }
            self.restart_keepalive(now);
            self.mss = mss;
            self.next = seq.wrapping_add(1);
            self.seq = ack;
            self.peer_window = window;
            self.syn = false;
            self.attempts = 0;
            self.ack = true;
            return;
        }
        if seq != self.next || flags & SYN != 0 {
            self.ack |= flags & RST == 0;
            return;
        }
        if flags & RST != 0 {
            self.error = 10054;
            return;
        }
        if flags & ACK == 0 {
            return;
        }
        let acknowledged = ack.wrapping_sub(self.seq) as usize;
        let outstanding = if self.attempts == 0 {
            0
        } else {
            self.sent + usize::from(self.sending_fin())
        };
        if acknowledged > outstanding {
            self.ack = true;
            return;
        }
        self.restart_keepalive(now);
        self.peer_window = window;
        if acknowledged != 0 {
            self.seq = ack;
            if self.sending_fin() {
                self.finished = true;
            } else {
                self.out.copy_within(acknowledged..self.sent, 0);
                self.sent -= acknowledged;
            }
            self.attempts = u8::from(self.sent != 0);
            self.retry = now;
            self.deadline = now.saturating_add(15000);
        }
        let data = &p[header..];
        if data.is_empty() && flags & FIN == 0 {
            return;
        }
        self.ack = true;
        if self.eof {
            return;
        }
        let n = data.len().min(WINDOW - self.used);
        self.input[self.used..self.used + n].copy_from_slice(&data[..n]);
        self.used += n;
        self.next = self.next.wrapping_add(n as u32);
        if n == data.len() && flags & FIN != 0 && self.used < WINDOW {
            self.next = self.next.wrapping_add(1);
            self.eof = true;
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
                if s.error != 0 || (s.finished && s.eof) {
                    return None;
                }
                let state = if s.syn {
                    3 // SYN_SENT
                } else if s.finished {
                    7 // FIN_WAIT_2
                } else if s.sending_fin() {
                    if s.eof { 10 } else { 6 } // LAST_ACK or FIN_WAIT_1
                } else if s.eof {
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
            seq,
            next: 0,
            peer_window: 0,
            mss: MSS,
            syn: true,
            shutdown: false,
            detached: false,
            finished: false,
            eof: false,
            ack: false,
            retry: 0,
            attempts: 0,
            deadline: now.saturating_add(15000),
            keepalive: None,
            error: 0,
            out: [0; MSS],
            sent: 0,
            input: [0; WINDOW],
            used: 0,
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

    fn stream(&mut self, owner: u32, token: u32) -> Result<&mut Stream, u32> {
        self.transport
            .streams
            .iter_mut()
            .flatten()
            .find(|s| s.owned(owner) && s.token == token)
            .ok_or(10057)
    }

    pub fn set_keepalive(
        &mut self,
        now: u64,
        owner: u32,
        token: u32,
        timing: Option<(u32, u32)>,
    ) -> Result<(), u32> {
        let stream = self.stream(owner, token)?;
        if stream.error != 0 {
            return Err(stream.error);
        }
        stream.keepalive = timing.map(|(idle, interval)| KeepAlive::idle(now, idle, interval));
        Ok(())
    }

    pub fn stream_status(&mut self, owner: u32, token: u32) -> Result<(usize, bool, bool), u32> {
        let s = self.stream(owner, token)?;
        if s.error != 0 {
            return Err(s.error);
        }
        if s.syn {
            return Err(AGAIN);
        }
        Ok((
            s.used,
            s.eof,
            !s.shutdown && s.sent == 0 && s.peer_window != 0,
        ))
    }

    pub fn send(&mut self, now: u64, owner: u32, token: u32, bytes: &[u8]) -> Result<usize, u32> {
        let (_, _, ready) = self.stream_status(owner, token)?;
        let s = self.stream(owner, token)?;
        if s.shutdown {
            return Err(10058);
        }
        if !ready {
            return Err(AGAIN);
        }
        let n = bytes.len().min(s.mss).min(s.peer_window as usize);
        s.out[..n].copy_from_slice(&bytes[..n]);
        s.sent = n;
        s.deadline = now.saturating_add(15000);
        s.retry = 0;
        Ok(n)
    }

    pub fn recv(
        &mut self,
        owner: u32,
        token: u32,
        out: &mut [u8],
        peek: bool,
    ) -> Result<usize, u32> {
        let (used, eof, _) = self.stream_status(owner, token)?;
        if used == 0 && !eof && !out.is_empty() {
            return Err(AGAIN);
        }
        let s = self.stream(owner, token)?;
        let n = used.min(out.len());
        out[..n].copy_from_slice(&s.input[..n]);
        if !peek && n != 0 {
            s.input.copy_within(n..used, 0);
            s.used -= n;
            s.ack = true;
        }
        Ok(n)
    }

    pub fn shutdown(&mut self, now: u64, owner: u32, token: u32) -> Result<(), u32> {
        self.stream_status(owner, token)?;
        let s = self.stream(owner, token)?;
        if !s.shutdown {
            s.shutdown = true;
            if s.sent == 0 {
                s.deadline = now.saturating_add(15000);
                s.retry = 0;
            }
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
            let s = self.stream(owner, token)?;
            s.detached = true;
            s.deadline = now.saturating_add(15000);
        }
        Ok(())
    }
}
