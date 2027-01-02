//! Outbound IPv4 endpoint ownership. Never use a previous lease's route.
use super::{
    dns::{Answer, Question},
    tcp::Rings,
    *,
};
use core::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Route {
    next_hop: Ip,
    pub(super) mac: Mac,
    retry: u64,
}

impl Route {
    pub(super) fn new(config: Config, destination: Ip) -> Option<Self> {
        if destination == config.address || !unicast(destination) {
            return None;
        }
        let next_hop = if on_link(destination, config.address, config.mask) {
            destination
        } else {
            config.router
        };
        if !host_address(next_hop, config.mask) {
            return None;
        }
        Some(Self {
            next_hop,
            mac: [0; 6],
            retry: 0,
        })
    }

    pub(super) fn learn(&mut self, ip: Ip, mac: Mac) {
        if ip == self.next_hop && self.retry != 0 && self.mac == [0; 6] {
            self.mac = mac;
        }
    }

    pub(super) fn resolve(
        &mut self,
        now: u64,
        mac: Mac,
        local: Ip,
        out: &mut [u8; FRAME_BYTES],
    ) -> Option<usize> {
        if now < self.retry {
            return None;
        }
        self.retry = now.saturating_add(1000);
        Some(arp(out, mac, BROADCAST, local, [0; 6], self.next_hop, 1))
    }
}

struct Lookup {
    owner: u32,
    token: u32,
    route: Route,
    port: u16,
    query: Question,
    answer: Option<Answer>,
    retry: u64,
    deadline: u64,
    // The owner knows that there is an answer or that none came in time.
    reported: bool,
}

impl Lookup {
    fn poll(
        &mut self,
        now: u64,
        mac: Mac,
        config: Config,
        out: &mut [u8; FRAME_BYTES],
    ) -> Option<usize> {
        if self.answer.is_some() || now >= self.deadline || now < self.retry {
            return None;
        }
        if self.route.mac == [0; 6] {
            return self.route.resolve(now, mac, config.address, out);
        }
        self.retry = now.saturating_add(1500);
        let mut udp = [0; 520];
        let n = 8 + self.query.encode(&mut udp[8..])?;
        udp[..2].copy_from_slice(&self.port.to_be_bytes());
        udp[2..4].copy_from_slice(&53u16.to_be_bytes());
        udp[4..6].copy_from_slice(&(n as u16).to_be_bytes());
        let sum = transport_checksum(config.address, config.dns, 17, &udp[..n]);
        udp[6..8].copy_from_slice(&if sum == 0 { 0xffff } else { sum }.to_be_bytes());
        Some(ipv4(
            out,
            mac,
            self.route.mac,
            config.address,
            config.dns,
            17,
            &udp[..n],
        ))
    }

    fn receive(&mut self, config: Config, ip: &Ipv4<'_>) {
        let p = ip.payload;
        if self.answer.is_none()
            // The ARP result selects the outbound hop. A DNS proxy
            // can return the response through a different Ethernet peer.
            && self.retry != 0
            && ip.src == config.dns
            && ip.dst == config.address
            && p.len() >= 20
            && p.len() <= 520
            && be16(p, 0) == Some(53)
            && be16(p, 2) == Some(self.port)
            && be16(p, 4) == Some(p.len() as u16)
            && (be16(p, 6) == Some(0) || transport_checksum(ip.src, ip.dst, 17, p) == 0)
        {
            self.answer = self.query.decode(&p[8..]);
        }
    }
}

// Keep the per-adapter allocation bounded, including streams draining a FIN.
const STREAMS: usize = deados_abi::TCP_ADAPTER_LIMIT;

/// Storage for every stream of one adapter.
pub type Buffers = [Rings; STREAMS];

/// Stream storage on loan from the kernel, which has no general allocator.
/// Dropping the loan frees it for the next adapter.
pub struct Loan {
    buffers: &'static mut Buffers,
    taken: &'static AtomicBool,
}
impl Loan {
    /// `taken` belongs to `buffers`, and the caller has just set it.
    pub fn new(buffers: &'static mut Buffers, taken: &'static AtomicBool) -> Self {
        Self { buffers, taken }
    }
}
impl Drop for Loan {
    fn drop(&mut self) {
        self.taken.store(false, Ordering::Release);
    }
}

pub(super) struct Transport {
    lookup: Option<Lookup>,
    pub(super) streams: [Option<tcp::Stream>; STREAMS],
    next: usize,
    // Without storage there are only lookups.
    loan: Option<Loan>,
    /// When the latest frame of a stream or lookup was sent or received.
    active: u64,
    // Streams or lookups ended without a word to their owners.
    lost: bool,
}

impl Transport {
    pub(super) const fn new() -> Self {
        Self {
            lookup: None,
            streams: [const { None }; STREAMS],
            next: 0,
            loan: None,
            active: 0,
            lost: false,
        }
    }

    pub(super) fn lent(&self) -> bool {
        self.loan.is_some()
    }

    /// End every stream and lookup, for example with the lease.
    pub(super) fn clear(&mut self) {
        self.lost |= self.lookup.is_some() || self.streams.iter().any(Option::is_some);
        self.lookup = None;
        self.streams = [const { None }; STREAMS];
    }

    pub(super) fn streams(&mut self) -> impl Iterator<Item = (&mut tcp::Stream, &mut Rings)> {
        let rings = self.loan.iter_mut().flat_map(|loan| loan.buffers.iter_mut());
        self.streams
            .iter_mut()
            .zip(rings)
            .filter_map(|(stream, rings)| Some((stream.as_mut()?, rings)))
    }

    pub(super) fn poll(
        &mut self,
        now: u64,
        mac: Mac,
        config: Config,
        out: &mut [u8; FRAME_BYTES],
    ) -> Option<usize> {
        let size = self.next_frame(now, mac, config, out)?;
        self.active = now;
        Some(size)
    }

    fn next_frame(
        &mut self,
        now: u64,
        mac: Mac,
        config: Config,
        out: &mut [u8; FRAME_BYTES],
    ) -> Option<usize> {
        if let Some(q) = &mut self.lookup {
            if now >= q.deadline.saturating_add(1000) {
                self.lookup = None;
            } else if let Some(n) = q.poll(now, mac, config, out) {
                return Some(n);
            }
        }
        // A busy sender must leave turns for other flows' ACKs and retransmits.
        let loan = self.loan.as_ref()?;
        for _ in 0..STREAMS {
            let slot = &mut self.streams[self.next];
            let rings = &loan.buffers[self.next];
            self.next = (self.next + 1) % STREAMS;
            if let Some(stream) = slot {
                if stream.retired(now) {
                    *slot = None;
                } else if let Some(size) = stream.poll(now, mac, config, rings, out) {
                    return Some(size);
                }
            }
        }
        None
    }

    pub(super) fn learn(&mut self, ip: Ip, mac: Mac) {
        for s in self.streams.iter_mut().flatten() {
            s.learn(ip, mac);
        }
        if let Some(q) = &mut self.lookup {
            q.route.learn(ip, mac);
        }
    }

    pub(super) fn receive(&mut self, now: u64, config: Config, ip: &Ipv4<'_>) {
        let mut ours = false;
        if ip.protocol == 6 {
            for (s, rings) in self.streams() {
                if s.matches(config, ip) {
                    s.receive(now, ip.payload, rings);
                    ours = true;
                }
            }
        }
        if ip.protocol == 17
            && let Some(q) = &mut self.lookup
        {
            q.receive(config, ip);
            ours |= q.answer.is_some();
        }
        if ours {
            self.active = now;
        }
    }

    /// An ICMP "fragmentation needed" report, RFC 1191. It quotes the packet.
    pub(super) fn too_big(&mut self, config: Config, report: &[u8]) {
        let (Some(mtu), Some(packet)) = (be16(report, 6), report.get(8..)) else {
            return;
        };
        let header = usize::from(packet.first().map_or(0, |byte| byte & 15)) * 4;
        let Some(head) = packet.get(header.max(20)..header.max(20) + 8) else {
            return;
        };
        if packet[9] == 6 && packet[12..16] == config.address {
            let peer = packet[16..20].try_into().unwrap();
            for s in self.streams.iter_mut().flatten() {
                s.too_big(peer, head, mtu.into());
            }
        }
    }
}

impl Client {
    /// Accept stream storage. Connections need it.
    pub fn lend(&mut self, loan: Loan) {
        self.transport.loan = Some(loan);
    }

    /// Name each process that waits for something which has happened to one of
    /// its streams or lookups since the last call. None stands for all of them.
    pub fn changes(&mut self, now: u64, mut wake: impl FnMut(Option<u32>)) {
        if core::mem::take(&mut self.transport.lost) {
            wake(None);
        }
        for s in self.transport.streams.iter_mut().flatten() {
            if let Some(owner) = s.take_change() {
                wake(Some(owner));
            }
        }
        if let Some(q) = &mut self.transport.lookup
            && !q.reported
            && (q.answer.is_some() || now >= q.deadline)
        {
            q.reported = true;
            wake(Some(q.owner));
        }
    }

    /// How many milliseconds an idle processor may let pass before it looks for
    /// frames again. An answer is soon found after a short wait, and one that
    /// takes long is delayed by no more than an eighth of its time.
    pub fn patience(&self, now: u64) -> Option<u64> {
        let transport = &self.transport;
        (transport.lookup.is_some() || transport.streams.iter().any(Option::is_some))
            .then(|| (now.saturating_sub(transport.active) / 8).max(1))
    }

    pub fn release(&mut self, owner: u32) {
        for slot in &mut self.transport.streams {
            if slot.as_ref().is_some_and(|s| s.owned(owner)) {
                *slot = None;
            }
        }
        if self
            .transport
            .lookup
            .as_ref()
            .is_some_and(|q| q.owner == owner)
        {
            self.transport.lookup = None;
        }
    }

    pub fn lookup(&mut self, now: u64, owner: u32, token: u32, name: &[u8]) -> Result<(), u32> {
        let (config, _) = self.config().ok_or(11001u32)?;
        let route = Route::new(config, config.dns).ok_or(11001u32)?;
        let query = Question::new(token as u16, name).ok_or(11001u32)?;
        if self
            .transport
            .lookup
            .as_ref()
            .is_some_and(|q| now < q.deadline)
        {
            return Err(11002);
        }
        self.transport.lookup = Some(Lookup {
            owner,
            token,
            route,
            port: 49152 | (token >> 16) as u16,
            query,
            answer: None,
            retry: 0,
            deadline: now.saturating_add(5000),
            reported: false,
        });
        Ok(())
    }

    pub fn owns_lookup(&self, owner: u32, token: u32) -> bool {
        self.transport
            .lookup
            .as_ref()
            .is_some_and(|q| q.owner == owner && q.token == token)
    }

    /// Whether `lookup_result` has a result.
    pub fn lookup_ready(&self, now: u64, owner: u32, token: u32) -> bool {
        self.transport
            .lookup
            .as_ref()
            .filter(|q| q.owner == owner && q.token == token)
            .is_none_or(|q| q.answer.is_some() || now >= q.deadline)
    }

    pub fn lookup_result(&mut self, now: u64, owner: u32, token: u32) -> Result<Option<Ip>, u32> {
        let q = self
            .transport
            .lookup
            .as_ref()
            .filter(|q| q.owner == owner && q.token == token)
            .ok_or(11002u32)?;
        let result = match q.answer {
            Some(Answer::Address(ip)) => Ok(Some(ip)),
            Some(Answer::NotFound) => Err(11001),
            None if now < q.deadline => return Ok(None),
            _ => Err(11002),
        };
        self.transport.lookup = None;
        result
    }
}
