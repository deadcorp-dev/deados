//! Bounded Ethernet, ARP, IPv4, DHCP, ICMP, DNS and active TCP opens.
//! Packet parsing is independent of the hardware. RFC 826, 791, 792,
//! 768, 2131/2132, 5227, 1035 and 9293. No forwarding or IP reassembly.
mod dns;
pub mod loopback;
mod tcp;
#[cfg(test)]
pub(crate) mod tests;
mod transport;
mod wire;
pub use tcp::Rings;
pub use transport::{Buffers, Loan};
use wire::*;

pub const FRAME_BYTES: usize = 1514;
pub type Mac = [u8; 6];
pub type Ip = [u8; 4];
const BROADCAST: Mac = [255; 6];
const ZERO: Ip = [0; 4];
const ALL: Ip = [255; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub address: Ip,
    pub mask: Ip,
    pub router: Ip,
    pub dns: Ip,
    pub server: Ip,
    pub lease_seconds: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Discover,
    Request(Config),
    Probe(Config, u8, u64),
    Bound(Config, u64, u64),
    Hold,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gateway {
    None,
    Arp,
    Echo,
    Reachable,
    Timeout,
}
pub struct Client {
    mac: Mac,
    xid: u32,
    state: State,
    next: u64,
    retry: u64,
    link: bool,
    gateway: Gateway,
    gateway_mac: Mac,
    gateway_next: u64,
    echo_after: u64,
    dhcp_offers: u64,
    dhcp_acks: u64,
    transport: transport::Transport,
}
impl Client {
    pub const fn new(mac: Mac, seed: u32) -> Self {
        Self {
            mac,
            xid: seed,
            state: State::Discover,
            next: 0,
            retry: 4000,
            link: false,
            gateway: Gateway::None,
            gateway_mac: [0; 6],
            gateway_next: 0,
            echo_after: 0,
            dhcp_offers: 0,
            dhcp_acks: 0,
            transport: transport::Transport::new(),
        }
    }
    /// Replace the seed of a client that has not sent anything yet.
    pub fn reseed(&mut self, seed: u32) {
        self.xid = seed;
    }
    pub fn config(&self) -> Option<(Config, u64)> {
        match self.state {
            State::Bound(c, start, _) => Some((c, start)),
            _ => None,
        }
    }
    /// Phase and matched DHCP replies, retained across discovery retries.
    pub fn diagnostics(&self) -> (u32, u64, u64) {
        let phase = if !self.link {
            0
        } else {
            match self.state {
                State::Discover => 1,
                State::Request(_) => 2,
                State::Probe(..) => 3,
                State::Bound(..) => 4,
                State::Hold => 5,
            }
        };
        (phase, self.dhcp_offers, self.dhcp_acks)
    }
    pub fn gateway(&self) -> Gateway {
        self.gateway
    }
    fn restart(&mut self, now: u64, delay: u64) {
        self.xid = self.xid.wrapping_mul(1664525).wrapping_add(1013904223);
        self.transport.clear();
        self.state = State::Discover;
        self.next = now.saturating_add(delay);
        self.retry = 4000;
        self.gateway = Gateway::None;
        self.gateway_mac = [0; 6];
    }
    pub fn set_link(&mut self, now: u64, link: bool) {
        if link != self.link {
            self.link = link;
            self.restart(now, 0);
        }
    }
    fn backoff(&mut self, now: u64) {
        self.next = now.saturating_add(self.retry);
        self.retry = (self.retry * 2).min(64000);
    }
    fn bind(&mut self, now: u64, c: Config, start: u64) {
        if self.config().is_some_and(|(old, _)| {
            old.address != c.address
                || old.mask != c.mask
                || old.router != c.router
                || old.dns != c.dns
        }) {
            self.transport.clear();
        }
        self.state = State::Bound(
            c,
            start,
            start.saturating_add(u64::from(c.lease_seconds) * 1000),
        );
        self.gateway = if c.router != ZERO {
            Gateway::Arp
        } else {
            Gateway::None
        };
        self.gateway_next = now;
        self.gateway_mac = [0; 6];
        // A broadcast rebind at the standard T2 time; no unicast renewal
        // until the stack supports next-hop state outside this interface.
        self.next = start.saturating_add(u64::from(c.lease_seconds) * 875);
        self.retry = 4000;
    }
    pub fn poll(&mut self, now: u64, out: &mut [u8; FRAME_BYTES]) -> Option<usize> {
        if !self.link {
            return None;
        }
        match self.state {
            State::Discover if now >= self.next => {
                self.backoff(now);
                Some(dhcp(out, self.mac, self.xid, 1, ZERO, None))
            }
            State::Request(c) if now >= self.next => {
                if self.retry >= 32000 {
                    self.restart(now, 0);
                    return None;
                }
                self.backoff(now);
                Some(dhcp(out, self.mac, self.xid, 3, ZERO, Some(c)))
            }
            State::Probe(c, count, start) if now >= self.next => {
                if now >= start.saturating_add(u64::from(c.lease_seconds) * 1000) {
                    self.restart(now, 0);
                    return None;
                }
                if count < 3 {
                    self.state = State::Probe(c, count + 1, start);
                    self.next = now.saturating_add(if count == 2 { 2000 } else { 1000 });
                    Some(arp(out, self.mac, BROADCAST, ZERO, [0; 6], c.address, 1))
                } else {
                    self.bind(now, c, start);
                    // Announce only an admitted address after conflict probing.
                    Some(arp(
                        out, self.mac, BROADCAST, c.address, [0; 6], c.address, 1,
                    ))
                }
            }
            State::Bound(c, _, expiry) => {
                if now >= expiry {
                    self.restart(now, 0);
                    return None;
                }
                if now >= self.next {
                    if self.retry == 4000 {
                        self.xid = self.xid.wrapping_mul(1664525).wrapping_add(1013904223);
                    }
                    self.backoff(now);
                    return Some(dhcp(out, self.mac, self.xid, 3, c.address, None));
                }
                if self.gateway == Gateway::Arp && now >= self.gateway_next {
                    // One diagnostic for the DHCP-provided local gateway, not
                    // a scan or periodic traffic to arbitrary destinations.
                    self.gateway_next = now.saturating_add(3000);
                    self.gateway = Gateway::Echo;
                    return Some(arp(
                        out, self.mac, BROADCAST, c.address, [0; 6], c.router, 1,
                    ));
                }
                if self.gateway == Gateway::Echo && now >= self.gateway_next {
                    self.gateway = Gateway::Timeout;
                }
                self.transport.poll(now, self.mac, c, out)
            }
            State::Hold if now >= self.next => {
                self.restart(now, 0);
                None
            }
            _ => None,
        }
    }
    pub fn receive(
        &mut self,
        now: u64,
        frame: &[u8],
        out: &mut [u8; FRAME_BYTES],
    ) -> Option<usize> {
        if !self.link || frame.len() < 14 || frame.len() > FRAME_BYTES {
            return None;
        }
        let dst: Mac = frame[..6].try_into().ok()?;
        let src: Mac = frame[6..12].try_into().ok()?;
        if (dst != BROADCAST && dst != self.mac)
            || src[0] & 1 != 0
            || src == self.mac
            || src == [0; 6]
        {
            return None;
        }
        match be16(frame, 12)? {
            0x0806 => {
                let p = frame.get(14..42)?;
                if p[..6] != [0, 1, 8, 0, 6, 4] || p[8..14] != src {
                    return None;
                }
                let op = be16(p, 6)?;
                if op != 1 && op != 2 {
                    return None;
                }
                let sender: Ip = p[14..18].try_into().ok()?;
                let target: Ip = p[24..28].try_into().ok()?;
                if let State::Probe(c, _, _) = self.state {
                    if sender == c.address || sender == ZERO && target == c.address {
                        self.transport.clear();
                        self.state = State::Hold;
                        self.next = now.saturating_add(10000);
                        return Some(dhcp(out, self.mac, self.xid, 4, ZERO, Some(c)));
                    }
                }
                let (c, _) = self.config()?;
                if sender == c.address {
                    // A different station claims our leased address. Withdraw
                    // rather than continue with a conflicting configuration.
                    self.transport.clear();
                    self.state = State::Hold;
                    self.next = now.saturating_add(10000);
                    self.gateway = Gateway::None;
                    return Some(dhcp(out, self.mac, self.xid, 4, ZERO, Some(c)));
                }
                if op == 1 && target == c.address {
                    return Some(arp(out, self.mac, src, c.address, src, sender, 2));
                }
                if op == 2 && target == c.address && p[18..24] == self.mac {
                    self.transport.learn(sender, src);
                }
                if op == 2
                    && self.gateway == Gateway::Echo
                    && self.gateway_mac == [0; 6]
                    && sender == c.router
                    && target == c.address
                    && p[18..24] == self.mac
                {
                    self.gateway_mac = src;
                    self.gateway_next = now.saturating_add(3000);
                    let mut echo = [0; 16];
                    echo[0] = 8;
                    echo[4..8].copy_from_slice(&self.xid.to_be_bytes());
                    echo[8..].copy_from_slice(b"DeadOS !");
                    let sum = checksum(&echo);
                    echo[2..4].copy_from_slice(&sum.to_be_bytes());
                    return Some(ipv4(out, self.mac, src, c.address, c.router, 1, &echo));
                }
            }
            0x0800 => {
                let ip = Ipv4::parse(&frame[14..])?;
                if dst == self.mac
                    && let Some((c, _)) = self.config()
                {
                    self.transport.receive(now, c, &ip);
                }
                if ip.protocol == 17 {
                    let payload = ip.dhcp_payload()?;
                    let (kind, lease) = parse_dhcp(payload, self.mac, self.xid)?;
                    if !unicast(lease.server)
                        || !unicast(ip.src)
                        || (ip.dst != ALL
                            && ip.dst != lease.address
                            && self.config().is_none_or(|(c, _)| ip.dst != c.address))
                    {
                        return None;
                    }
                    match kind {
                        2 => self.dhcp_offers = self.dhcp_offers.saturating_add(1),
                        5 => self.dhcp_acks = self.dhcp_acks.saturating_add(1),
                        _ => {}
                    }
                    match self.state {
                        State::Discover if kind == 2 && valid_offer(&lease) => {
                            self.state = State::Request(lease);
                            self.next = now;
                            self.retry = 4000;
                        }
                        State::Request(offer) if lease.server == offer.server => {
                            if kind == 6 {
                                self.restart(now, 4000);
                            } else if kind == 5
                                && lease.address == offer.address
                                && valid_offer(&lease)
                            {
                                self.state = State::Probe(lease, 0, now);
                                self.next = now;
                            }
                        }
                        State::Bound(c, _, expiry) if self.retry > 4000 && now < expiry => {
                            if kind == 6 {
                                self.restart(now, 4000);
                            } else if kind == 5 && lease.address == c.address && valid_offer(&lease)
                            {
                                // Refresh an already probed address without interrupting the link.
                                let old_gateway = self.gateway;
                                let old_mac = self.gateway_mac;
                                self.bind(now, lease, now);
                                if lease.router == c.router {
                                    self.gateway = old_gateway;
                                    self.gateway_mac = old_mac;
                                }
                            }
                        }
                        _ => {}
                    }
                } else if ip.protocol == 1 {
                    let (c, _) = self.config()?;
                    let body = ip.payload;
                    if dst != self.mac
                        || ip.dst != c.address
                        || body.len() < 8
                        || checksum(body) != 0
                    {
                        return None;
                    }
                    if body[0] == 0
                        && body[1] == 0
                        && self.gateway == Gateway::Echo
                        && ip.src == c.router
                        && src == self.gateway_mac
                        && body.len() == 16
                        && body[4..8] == self.xid.to_be_bytes()
                        && body[8..] == *b"DeadOS !"
                    {
                        self.gateway = Gateway::Reachable;
                    } else if body[..2] == [3, 4] {
                        self.transport.too_big(c, body);
                    } else if body[0] == 8
                        && body[1] == 0
                        && now >= self.echo_after
                        && host_address(ip.src, c.mask)
                        && ip.src != c.address
                        && on_link(ip.src, c.address, c.mask)
                    {
                        // Reply only to unicast echo addressed to this started
                        // interface, from the local subnet. Rate-limit replies.
                        self.echo_after = now.saturating_add(10);
                        let mut reply = [0; FRAME_BYTES - 34];
                        reply[..body.len()].copy_from_slice(body);
                        reply[0] = 0;
                        reply[2..4].fill(0);
                        let sum = checksum(&reply[..body.len()]);
                        reply[2..4].copy_from_slice(&sum.to_be_bytes());
                        return Some(ipv4(
                            out,
                            self.mac,
                            src,
                            c.address,
                            ip.src,
                            1,
                            &reply[..body.len()],
                        ));
                    }
                }
            }
            _ => {}
        }
        None
    }
}
fn valid_offer(c: &Config) -> bool {
    let mask = u32::from_be_bytes(c.mask);
    let inverse = !mask;
    mask != 0
        && inverse & inverse.wrapping_add(1) == 0
        && host_address(c.address, c.mask)
        && unicast(c.server)
        && c.lease_seconds > 0
        && (c.router == ZERO
            || unicast(c.router) && c.router != c.address && on_link(c.router, c.address, c.mask))
}
fn host_address(ip: Ip, mask: Ip) -> bool {
    let inverse = !u32::from_be_bytes(mask);
    let host = u32::from_be_bytes(ip) & inverse;
    unicast(ip) && (inverse <= 1 || host != 0 && host != inverse)
}
fn on_link(a: Ip, b: Ip, mask: Ip) -> bool {
    u32::from_be_bytes(a) & u32::from_be_bytes(mask)
        == u32::from_be_bytes(b) & u32::from_be_bytes(mask)
}
fn unicast(ip: Ip) -> bool {
    ip[0] != 0 && ip[0] != 127 && ip[0] < 224 && ip != ALL
}
