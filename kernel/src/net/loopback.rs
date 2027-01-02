//! Adapter-independent IPv4 loopback. The session dispatcher serializes operations.
//! Tokens identify kernel endpoints, never process-local Winsock handles. The
//! receiving process owns a queued child, but cannot address it before accept.
use deados_abi as abi;
type Result<T> = core::result::Result<T, u32>;
const INVALID: u32 = 10022;
const AGAIN: u32 = 10035;
const NO_BUFFERS: u32 = 10055;
const RESET: u32 = 10054;
const NOT_CONNECTED: u32 = 10057;
const LOCAL: u32 = u32::from_ne_bytes([127, 0, 0, 1]);

// The private TCP service packs IPv4 in the low word and a host-order port above.
fn address(ip: u32, port: u16) -> u64 {
    u64::from(ip) | (u64::from(port) << 32)
}
fn port(a: u64) -> u16 {
    (a >> 32) as u16
}
fn matches(a: u64, b: u64) -> bool {
    port(a) == port(b) && (a as u32 == 0 || b as u32 == 0 || a == b)
}

#[derive(Clone, Copy)]
struct Socket {
    token: u32,
    owner: u32,
    local: u64,
    remote: u64,
    peer: u32,
    listener: u32,
    backlog: usize,
    head: usize,
    bytes: usize,
    limit: usize,
    fin: bool,
    reset: bool,
    changed: bool,
}
impl Socket {
    const EMPTY: Self = Self {
        token: 0,
        owner: 0,
        local: 0,
        remote: 0,
        peer: 0,
        listener: 0,
        backlog: 0,
        head: 0,
        bytes: 0,
        limit: 0,
        fin: false,
        reset: false,
        changed: false,
    };
}

// Keep payload storage separate. Retiring a socket invalidates the occupied
// range without copying or clearing a receive window on the boot stack.
pub struct Loopback<const N: usize = { abi::TCP_LOCAL_LIMIT }, const CAP: usize = 16384> {
    sockets: [Socket; N],
    data: [[u8; CAP]; N],
    last: u32,
    ephemeral: u16,
    // Some socket has `changed` set.
    changed: bool,
}
impl<const N: usize, const CAP: usize> Loopback<N, CAP> {
    pub const fn empty() -> Self {
        assert!(CAP > 0 && CAP <= u32::MAX as usize);
        Self {
            sockets: [Socket::EMPTY; N],
            data: [[0; CAP]; N],
            last: 0,
            ephemeral: 0,
            changed: false,
        }
    }

    /// A program that waits for socket `i` could go on.
    fn change(&mut self, i: usize) {
        self.sockets[i].changed = true;
        self.changed = true;
    }

    /// Name the owner of each socket that changed since the last call.
    pub fn changes(&mut self, mut wake: impl FnMut(u32)) {
        if core::mem::take(&mut self.changed) {
            for s in &mut self.sockets {
                if core::mem::take(&mut s.changed) {
                    wake(s.owner);
                }
            }
        }
    }
    fn find(&self, token: u32) -> Option<usize> {
        if token == 0 {
            return None;
        }
        self.sockets.iter().position(|s| s.token == token)
    }
    pub fn endpoints(&self) -> impl Iterator<Item = abi::TcpEndpoint> + '_ {
        self.sockets.iter().filter_map(|s| {
            // A bind alone has no TCP control block. Queued children
            // already have both endpoints and belong to the listener.
            if s.token == 0 || s.reset || (s.backlog == 0 && s.remote == 0) {
                return None;
            }
            let state = if s.backlog != 0 {
                2 // LISTEN
            } else {
                // Loopback acknowledges a half close immediately.
                let eof = self.find(s.peer).is_none_or(|i| self.sockets[i].fin);
                match (s.fin, eof) {
                    (false, false) => 5, // ESTABLISHED
                    (true, false) => 7,  // FIN_WAIT_2
                    (false, true) => 8,  // CLOSE_WAIT
                    (true, true) => return None,
                }
            };
            Some(abi::TcpEndpoint {
                local: (s.local as u32).to_ne_bytes(),
                remote: (s.remote as u32).to_ne_bytes(),
                local_port: port(s.local),
                remote_port: port(s.remote),
                owner: s.owner,
                state,
            })
        })
    }

    fn index(&self, owner: u32, token: u32) -> Result<usize> {
        self.find(token)
            .filter(|&i| self.sockets[i].owner == owner && self.sockets[i].listener == 0)
            .ok_or(10038)
    }
    fn alloc(&mut self, owner: u32, local: u64, limit: usize) -> Result<usize> {
        let i = self
            .sockets
            .iter()
            .position(|s| s.token == 0)
            .ok_or(NO_BUFFERS)?;
        // Monotone tokens also give FIFO order within each listener's backlog.
        self.last = self.last.checked_add(1).ok_or(NO_BUFFERS)?;
        self.sockets[i] = Socket {
            owner,
            local,
            limit,
            token: self.last,
            ..Socket::EMPTY
        };
        Ok(i)
    }
    fn taken(&self, local: u64) -> bool {
        self.sockets
            .iter()
            .any(|s| s.token != 0 && matches(s.local, local))
    }
    #[cfg(test)]
    fn bind(&mut self, owner: u32, local: u64, limit: usize) -> Result<u32> {
        self.bind_available(owner, local, limit, |_| true)
    }
    pub fn bind_available(
        &mut self,
        owner: u32,
        mut local: u64,
        limit: usize,
        available: impl Fn(u16) -> bool,
    ) -> Result<u32> {
        let ip = local as u32;
        if local >> 48 != 0 || (ip != 0 && ip as u8 != 127) {
            return Err(10049);
        }
        if limit == 0 {
            return Err(INVALID);
        }
        if port(local) == 0 {
            for _ in 0..16384 {
                let p = 49152 | self.ephemeral;
                self.ephemeral = (self.ephemeral + 1) & 16383;
                local = address(ip, p);
                if !self.taken(local) && (ip != 0 || available(p)) {
                    break;
                }
            }
        }
        if self.taken(local) || (ip == 0 && !available(port(local))) {
            return Err(10048);
        }
        let i = self.alloc(owner, local, limit.min(CAP))?;
        Ok(self.sockets[i].token)
    }
    pub fn wildcard_bound(&self, p: u16) -> bool {
        self.sockets.iter().any(|s| s.token != 0 && s.local == address(0, p))
    }
    pub fn adapter_port(&self, owner: u32, token: u32) -> Result<u16> {
        let s = &self.sockets[self.index(owner, token)?];
        if s.local as u32 != 0 || s.remote != 0 || s.backlog != 0 {
            return Err(10049);
        }
        Ok(port(s.local))
    }
    pub fn listen(&mut self, owner: u32, token: u32, backlog: usize) -> Result<()> {
        let i = self.index(owner, token)?;
        if self.sockets[i].remote != 0 || backlog == 0 {
            return Err(INVALID);
        }
        self.sockets[i].backlog = backlog.min(N);
        Ok(())
    }
    pub fn name(&self, owner: u32, token: u32, peer: bool) -> Result<u64> {
        let s = &self.sockets[self.index(owner, token)?];
        if !peer {
            return Ok(s.local);
        }
        if s.remote == 0 {
            return Err(NOT_CONNECTED);
        }
        Ok(s.remote)
    }
    pub fn set_limit(&mut self, owner: u32, token: u32, limit: usize) -> Result<()> {
        if limit == 0 {
            return Err(INVALID);
        }
        let i = self.index(owner, token)?;
        self.resize(i, |s| s.limit = limit.min(CAP));
        Ok(())
    }

    /// Change a receive queue, and tell a peer that waited for space in it.
    fn resize(&mut self, i: usize, change: impl FnOnce(&mut Socket)) {
        let s = &mut self.sockets[i];
        let full = s.bytes >= s.limit;
        change(s);
        let (room, peer) = (s.bytes < s.limit, s.peer);
        if full && room && let Some(j) = self.find(peer) {
            self.change(j);
        }
    }
    fn queued(&self, token: u32) -> impl Iterator<Item = &Socket> {
        self.sockets.iter().filter(move |s| s.listener == token)
    }
    pub fn connect(&mut self, owner: u32, token: u32, dst: u64) -> Result<()> {
        let i = self.index(owner, token)?;
        let client = self.sockets[i];
        if client.remote != 0 {
            return Err(10056);
        }
        if client.backlog != 0 || dst >> 48 != 0 || dst as u8 != 127 || port(dst) == 0 {
            return Err(INVALID);
        }
        let index = self
            .sockets
            .iter()
            .position(|s| s.backlog != 0 && matches(s.local, dst))
            .ok_or(10061u32)?;
        let l = self.sockets[index];
        if self.queued(l.token).count() >= l.backlog {
            return Err(10061);
        }
        let src = if client.local as u32 == 0 {
            address(LOCAL, port(client.local))
        } else {
            client.local
        };
        let j = self.alloc(l.owner, dst, l.limit)?;
        self.sockets[j].listener = l.token;
        self.sockets[j].remote = src;
        self.sockets[j].peer = token;
        self.sockets[i].peer = self.sockets[j].token;
        self.sockets[i].local = src;
        self.sockets[i].remote = dst;
        self.change(index);
        self.change(i);
        Ok(())
    }
    pub fn accept(&mut self, owner: u32, token: u32, wait_data: bool) -> Result<u32> {
        let i = self.index(owner, token)?;
        if self.sockets[i].backlog == 0 {
            return Err(INVALID);
        }
        let child = self.queued(token).map(|s| s.token).min().ok_or(AGAIN)?;
        let j = self.find(child).ok_or(AGAIN)?;
        let s = &self.sockets[j];
        if wait_data && s.bytes == 0 && self.find(s.peer).is_some_and(|p| !self.sockets[p].fin) {
            return Err(AGAIN);
        }
        self.sockets[j].listener = 0;
        Ok(child)
    }
    pub fn status(&self, owner: u32, token: u32) -> Result<u64> {
        let s = &self.sockets[self.index(owner, token)?];
        if s.backlog != 0 {
            return Ok(self.queued(token).count() as u64);
        }
        if s.reset {
            return Err(RESET);
        }
        let mut status = s.bytes as u64;
        if s.remote != 0 {
            let peer = self.find(s.peer).map(|i| &self.sockets[i]);
            if peer.is_none_or(|p| p.fin) {
                status |= abi::TCP_EOF
            }
            if !s.fin && peer.is_some_and(|p| p.bytes < p.limit) {
                status |= abi::TCP_WRITABLE
            }
        }
        Ok(status)
    }
    /// Whether one of the TCP_WAIT conditions in `wanted` holds. `changes`
    /// reports whenever this could have become true.
    pub fn ready(&self, owner: u32, token: u32, wanted: u64) -> bool {
        let holds = match self.status(owner, token) {
            Ok(status) => {
                let read = status as u32 != 0 || status & abi::TCP_EOF != 0;
                let s = self.index(owner, token).map(|i| self.sockets[i]);
                let alone = s.is_ok_and(|s| s.remote != 0 && self.find(s.peer).is_none());
                abi::TCP_WAIT_CONNECTED
                    | if read { abi::TCP_WAIT_READ } else { 0 }
                    | if status & abi::TCP_WRITABLE != 0 { abi::TCP_WAIT_WRITE } else { 0 }
                    | if alone { abi::TCP_WAIT_ERROR } else { 0 }
            }
            Err(_) => abi::TCP_WAIT_ERROR,
        };
        holds & wanted != 0
    }
    pub fn send(&mut self, owner: u32, token: u32, input: &[u8]) -> Result<usize> {
        let s = self.sockets[self.index(owner, token)?];
        if s.remote == 0 {
            return Err(NOT_CONNECTED);
        }
        if s.fin {
            return Err(10058);
        }
        let j = self.find(s.peer).ok_or(RESET)?;
        let dst = &mut self.sockets[j];
        let len = input.len().min(dst.limit.saturating_sub(dst.bytes));
        if len == 0 && !input.is_empty() {
            return Err(AGAIN);
        }
        let tail = (dst.head + dst.bytes) % CAP;
        let first = len.min(CAP - tail);
        self.data[j][tail..tail + first].copy_from_slice(&input[..first]);
        self.data[j][..len - first].copy_from_slice(&input[first..len]);
        dst.bytes += len;
        if len != 0 {
            self.change(j);
        }
        Ok(len)
    }
    pub fn recv(&mut self, owner: u32, token: u32, out: &mut [u8], peek: bool) -> Result<usize> {
        let i = self.index(owner, token)?;
        let status = self.status(owner, token)?;
        let s = &mut self.sockets[i];
        if s.remote == 0 {
            return Err(NOT_CONNECTED);
        }
        if s.bytes == 0 && status & abi::TCP_EOF == 0 && !out.is_empty() {
            return Err(AGAIN);
        }
        let len = out.len().min(s.bytes);
        let first = len.min(CAP - s.head);
        out[..first].copy_from_slice(&self.data[i][s.head..s.head + first]);
        out[first..len].copy_from_slice(&self.data[i][..len - first]);
        if !peek {
            self.resize(i, |s| {
                s.head = (s.head + len) % CAP;
                s.bytes -= len;
            });
        }
        Ok(len)
    }
    pub fn shutdown(&mut self, owner: u32, token: u32) -> Result<()> {
        let i = self.index(owner, token)?;
        if self.sockets[i].remote == 0 {
            return Err(NOT_CONNECTED);
        }
        self.sockets[i].fin = true;
        if let Some(j) = self.find(self.sockets[i].peer) {
            self.change(j);
        }
        Ok(())
    }
    fn retire(&mut self, i: usize, reset: bool) {
        let old = core::mem::replace(&mut self.sockets[i], Socket::EMPTY);
        if let Some(j) = self.find(old.peer) {
            self.sockets[j].peer = 0;
            self.sockets[j].reset = reset;
            self.change(j);
        }
    }
    fn drop_socket(&mut self, i: usize) {
        let s = self.sockets[i];
        if s.backlog != 0 {
            for j in 0..N {
                if self.sockets[j].listener == s.token {
                    self.retire(j, true)
                }
            }
        }
        self.retire(i, false)
    }
    pub fn close(&mut self, owner: u32, token: u32) -> Result<()> {
        let i = self.index(owner, token)?;
        self.drop_socket(i);
        Ok(())
    }
    pub fn release(&mut self, owner: u32) {
        for i in 0..N {
            let s = &self.sockets[i];
            if s.token != 0 && s.owner == owner && s.listener == 0 {
                self.drop_socket(i)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    type Net = Loopback<8, 8>;
    const SERVER: u32 = 17;
    const CLIENT: u32 = 44;
    fn listener(n: &mut Net) -> u32 {
        let s = n.bind(SERVER, address(0, 1234), 8).unwrap();
        n.listen(SERVER, s, 2).unwrap();
        s
    }
    fn dial(n: &mut Net) -> u32 {
        let c = n.bind(CLIENT, address(0, 0), 8).unwrap();
        n.connect(CLIENT, c, address(LOCAL, 1234)).unwrap();
        c
    }
    #[test]
    fn snapshot_tracks_both_owners_through_accept_and_exit() {
        let mut n = Net::empty();
        let l = listener(&mut n);
        let c = n.bind(CLIENT, address(0, 0), 8).unwrap();
        let listener = n.endpoints().next().unwrap();
        assert_eq!(
            (listener.state, listener.owner, listener.local_port),
            (2, SERVER, 1234)
        );
        assert_eq!(n.endpoints().count(), 1);
        n.connect(CLIENT, c, address(LOCAL, 1234)).unwrap();
        let client = n.endpoints().find(|row| row.owner == CLIENT).unwrap();
        assert_eq!((client.state, client.remote_port), (5, 1234));
        let server = n
            .endpoints()
            .find(|row| row.remote_port == client.local_port)
            .unwrap();
        assert_eq!((server.owner, server.state), (SERVER, 5));
        assert_eq!((server.local, server.remote), (client.remote, client.local));
        let a = n.accept(SERVER, l, false).unwrap();
        n.close(SERVER, l).unwrap();
        assert_eq!(n.endpoints().count(), 2);
        assert!(n.endpoints().any(|row| row == server));
        n.shutdown(CLIENT, c).unwrap();
        assert!(
            n.endpoints()
                .any(|row| row.state == 7 && row.owner == CLIENT)
        );
        n.release(CLIENT);
        let mut remaining = n.endpoints();
        assert_eq!(
            remaining.next(),
            Some(abi::TcpEndpoint { state: 8, ..server })
        );
        assert_eq!(remaining.next(), None);
        drop(remaining);
        n.close(SERVER, a).unwrap();
        assert_eq!(n.endpoints().count(), 0);
    }

    #[test]
    fn adapter_binds_respect_owner_address_and_lifetime() {
        let mut n = Net::empty();
        let free = |p| p != 49152;
        assert_eq!(n.bind_available(CLIENT, address(0, 49152), 8, free), Err(10048));
        let c = n.bind_available(CLIENT, 0, 8, free).unwrap();
        assert_eq!(n.adapter_port(CLIENT, c), Ok(49153));
        assert_eq!(n.adapter_port(SERVER, c), Err(10038));
        assert!(n.wildcard_bound(49153));
        n.listen(CLIENT, c, 1).unwrap();
        assert_eq!(n.adapter_port(CLIENT, c), Err(10049));
        n.close(CLIENT, c).unwrap();
        assert!(!n.wildcard_bound(49153));
        let local = n.bind_available(CLIENT, address(LOCAL, 49152), 8, free).unwrap();
        assert_eq!(n.adapter_port(CLIENT, local), Err(10049));
    }
    fn woken(n: &mut Net) -> std::vec::Vec<u32> {
        let mut owners = std::vec::Vec::new();
        n.changes(|owner| owners.push(owner));
        owners
    }

    #[test]
    fn each_change_wakes_the_process_that_can_go_on() {
        let mut n = Net::empty();
        let l = listener(&mut n);
        assert_eq!(woken(&mut n), []);
        let c = dial(&mut n);
        assert_eq!(woken(&mut n), [SERVER, CLIENT]);
        assert_eq!(woken(&mut n), []);
        // AcceptEx can wait for data on a connection that is still queued.
        n.send(CLIENT, c, b"12").unwrap();
        assert_eq!(woken(&mut n), [SERVER]);
        let s = n.accept(SERVER, l, true).unwrap();
        let mut buf = [0; 8];
        n.recv(SERVER, s, &mut buf, false).unwrap();
        assert_eq!(woken(&mut n), []);
        // Space counts only after the queue was full.
        n.send(CLIENT, c, b"12345678").unwrap();
        assert_eq!(n.send(CLIENT, c, b"9"), Err(AGAIN));
        assert_eq!(woken(&mut n), [SERVER]);
        n.recv(SERVER, s, &mut buf, true).unwrap();
        assert_eq!(woken(&mut n), []);
        n.recv(SERVER, s, &mut buf[..1], false).unwrap();
        assert_eq!(woken(&mut n), [CLIENT]);
        n.recv(SERVER, s, &mut buf[..1], false).unwrap();
        assert_eq!(woken(&mut n), []);
        n.set_limit(SERVER, s, 4).unwrap();
        assert_eq!(woken(&mut n), []);
        n.set_limit(SERVER, s, 8).unwrap();
        assert_eq!(woken(&mut n), [CLIENT]);
        n.shutdown(SERVER, s).unwrap();
        assert_eq!(woken(&mut n), [CLIENT]);
        n.release(CLIENT);
        assert_eq!(woken(&mut n), [SERVER]);
        // A listener resets the connections that it never accepted.
        dial(&mut n);
        woken(&mut n);
        n.close(SERVER, l).unwrap();
        assert_eq!(woken(&mut n), [CLIENT]);
    }

    #[test]
    fn a_sleeping_thread_hears_of_each_condition_that_comes_true() {
        const BITS: [u64; 3] = [abi::TCP_WAIT_READ, abi::TCP_WAIT_WRITE, abi::TCP_WAIT_ERROR];
        let holds = |n: &Net, owner, token| -> u64 {
            BITS.into_iter().filter(|&bit| n.ready(owner, token, bit)).sum()
        };
        let mut n = Net::empty();
        let mut random = 1u32;
        // Owner, token and the conditions that hold.
        let mut sockets = std::vec::Vec::<(u32, u32, u64)>::new();
        let mut seen = [0; 3];
        for _ in 0..50_000 {
            let mut roll = |limit: usize| {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                random as usize % limit
            };
            let owner = [SERVER, CLIENT][roll(2)];
            let some = (!sockets.is_empty()).then(|| roll(sockets.len()));
            let (user, token, _) = some.map_or((owner, 0, 0), |i| sockets[i]);
            let size = 1 + roll(8);
            let mut buffer = [0; 8];
            let action = roll(40);
            let mut new = None;
            // Most attempts are for a socket in another state, and fail.
            let _ = match action {
                0..4 => n.bind(owner, address(0, 0), 8).map(|t| new = Some((owner, t, 0))).is_ok(),
                4 | 5 => {
                    let bound = n.bind(owner, address(0, 1234), 8);
                    bound.map(|t| n.listen(owner, t, 2).map(|()| new = Some((owner, t, 0)))).is_ok()
                }
                6..14 => n.connect(user, token, address(LOCAL, 1234)).is_ok(),
                14..18 => n.accept(user, token, size > 4).map(|t| new = Some((user, t, 0))).is_ok(),
                18..27 => n.send(user, token, &buffer[..size]).is_ok(),
                27..36 => n.recv(user, token, &mut buffer[..size], size == 3).is_ok(),
                36 => n.set_limit(user, token, size).is_ok(),
                37 => n.shutdown(user, token).is_ok(),
                38 => n.close(user, token).is_ok(),
                _ if size == 1 => {
                    n.release(owner);
                    true
                }
                _ => false,
            };
            if let Some((owner, token, _)) = new {
                sockets.push((owner, token, holds(&n, owner, token)));
            }
            let told = woken(&mut n);
            sockets.retain(|&(owner, token, _)| n.status(owner, token) != Err(10038));
            for (owner, token, before) in &mut sockets {
                let after = holds(&n, *owner, *token);
                let risen = after & !*before;
                assert!(risen == 0 || told.contains(owner), "{action}: {risen:x}");
                for (count, bit) in seen.iter_mut().zip(BITS) {
                    *count += u32::from(risen & bit != 0);
                }
                *before = after;
            }
        }
        assert!(seen.iter().all(|&count| count > 200), "{seen:?}");
    }

    #[test]
    fn process_ownership_and_exit() {
        let mut n = Net::empty();
        let l = listener(&mut n);
        assert_eq!(n.bind(CLIENT, address(LOCAL, 1234), 8), Err(10048));
        assert_eq!(n.accept(CLIENT, l, false), Err(10038));
        let c = dial(&mut n);
        assert_eq!(n.close(SERVER, c), Err(10038));
        assert_eq!(n.accept(SERVER, l, true), Err(AGAIN));
        assert_eq!(n.status(SERVER, l), Ok(1));
        assert_eq!(n.send(CLIENT, c, b"ok"), Ok(2));
        let a = n.accept(SERVER, l, true).unwrap();
        assert_eq!(n.name(SERVER, a, true), n.name(CLIENT, c, false));
        assert_eq!(n.name(SERVER, a, false), Ok(address(LOCAL, 1234)));
        assert_eq!(n.send(CLIENT, a, b"x"), Err(10038));
        n.release(CLIENT);
        let mut buf = [0; 8];
        assert_eq!(n.recv(SERVER, a, &mut buf, false), Ok(2));
        assert_eq!(&buf[..2], b"ok");
        assert_eq!(n.recv(SERVER, a, &mut buf, false), Ok(0));
        assert_eq!(n.send(SERVER, a, b"later"), Err(RESET));
        n.release(SERVER);
        assert_eq!(n.status(SERVER, l), Err(10038));
        assert_ne!(listener(&mut n), l);
    }
    #[test]
    fn fifo_backlog_and_listener_retirement() {
        let mut n = Net::empty();
        let l = listener(&mut n);
        let c = dial(&mut n);
        let other = dial(&mut n);
        let third = n.bind(CLIENT, address(LOCAL, 0), 8).unwrap();
        let destination = address(LOCAL, 1234);
        assert_eq!(n.connect(CLIENT, third, destination), Err(10061));
        let a = n.accept(SERVER, l, false).unwrap();
        assert_eq!(n.name(SERVER, a, true), n.name(CLIENT, c, false));
        n.connect(CLIENT, third, destination).unwrap();
        n.close(SERVER, l).unwrap();
        assert_eq!(n.status(CLIENT, other), Err(RESET));
        assert_eq!(n.status(CLIENT, third), Err(RESET));
        assert_eq!(n.send(CLIENT, c, b"ok"), Ok(2));
        n.release(SERVER);
        n.release(CLIENT);
        assert!(n.sockets.iter().all(|s| s.token == 0));
    }
    #[test]
    fn wraparound_backpressure_and_half_close() {
        let mut n = Net::empty();
        let l = listener(&mut n);
        let c = dial(&mut n);
        let a = n.accept(SERVER, l, false).unwrap();
        assert_eq!(n.send(CLIENT, c, b"123456789"), Ok(8));
        assert_eq!(n.send(CLIENT, c, b"x"), Err(AGAIN));
        assert_eq!(n.status(CLIENT, c), Ok(0));
        let mut buf = [0; 8];
        assert_eq!(n.recv(SERVER, a, &mut buf[..5], false), Ok(5));
        n.set_limit(SERVER, a, 2).unwrap();
        assert_eq!(n.send(CLIENT, c, b"x"), Err(AGAIN));
        n.set_limit(SERVER, a, 8).unwrap();
        assert_eq!(n.status(CLIENT, c), Ok(abi::TCP_WRITABLE));
        assert_eq!(n.send(CLIENT, c, b"abcdef"), Ok(5));
        n.shutdown(CLIENT, c).unwrap();
        assert_eq!(n.send(CLIENT, c, b"x"), Err(10058));
        for peek in [true, false] {
            assert_eq!(n.recv(SERVER, a, &mut buf, peek), Ok(8));
            assert_eq!(&buf, b"678abcde");
        }
        assert_eq!(n.recv(SERVER, a, &mut buf, false), Ok(0));
        assert_eq!(n.send(SERVER, a, b"pong"), Ok(4));
    }
    #[test]
    fn allocation_failure_preserves_listener_and_bind() {
        let mut n = Loopback::<3, 8>::empty();
        let l = n.bind(1, address(LOCAL, 100), 8).unwrap();
        n.listen(1, l, 3).unwrap();
        let c = n.bind(2, address(LOCAL, 0), 8).unwrap();
        let extra = n.bind(3, address(LOCAL, 0), 8).unwrap();
        assert_eq!(n.connect(2, c, address(LOCAL, 100)), Err(NO_BUFFERS));
        assert_eq!(n.status(1, l), Ok(0));
        assert_eq!(n.name(2, c, true), Err(NOT_CONNECTED));
        n.close(3, extra).unwrap();
        n.connect(2, c, address(LOCAL, 100)).unwrap();
        n.release(1);
        assert_eq!(n.status(2, c), Err(RESET));
    }
}
