//! Local and adapter-backed IPv4 sockets. Socket handles never alias kernel handles.
//! Blocking calls release the lock and recheck handles after every wakeup.
//! While they wait, the kernel watches the streams that they need.
use crate::*;
mod address;
mod catalog;
mod compat;
mod dns;
mod events;
mod extended;
mod extensions;
mod protocols;
mod resolver;
mod services;
mod transport;
use alloc::{collections::VecDeque, vec::Vec};
use core::{ffi::c_void, ptr, slice};
use deados_bindings::{ConditionVariable, SrwLock, ws2_32::*};

const FAULT: u32 = 10014;
const INVALID: u32 = 10022;
const AGAIN: u32 = 10035;
const BAD_SOCKET: u32 = 10038;
const UNSUPPORTED: u32 = 10045;
const NOT_CONNECTED: u32 = 10057;
const KEEPALIVE_OPTION: (i32, i32) = (0xffff, 8);
const NOT_STARTED: u32 = 10093;
const LOCAL: u32 = u32::from_ne_bytes([127, 0, 0, 1]);
const BAD: usize = usize::MAX;
const TCP: i32 = 1;
const UDP: i32 = 2;
type Result<T> = core::result::Result<T, u32>;

static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut READY: ConditionVariable = ConditionVariable { ptr: 0 };
static mut NET: Net = Net {
    users: 0,
    monitoring: false,
    activity: 0,
    next: FIRST_SOCKET,
    port: 49152,
    sockets: Vec::new(),
    directory: services::Directory::new(),
    transfers: Vec::new(),
    resolutions: Vec::new(),
    aliases: Vec::new(),
    tickets: Vec::new(),
};
struct Net {
    users: u32,
    monitoring: bool,
    // The kernel signals this event for the monitor. Zero until it needs one.
    activity: Handle,
    next: usize,
    port: u16,
    sockets: Vec<Endpoint>,
    directory: services::Directory,
    transfers: Vec<extended::Transfer>,
    resolutions: Vec<resolver::Resolution>,
    aliases: Vec<(usize, usize)>,
    tickets: Vec<(usize, usize)>,
}
struct Packet {
    source: SockAddrIn,
    data: Vec<u8>,
    offset: usize,
}
const FIRST_SOCKET: usize = 0x51000000;

/// Aliases refer to a single endpoint. Keep its original binding identity
/// even if closing one socket changes which alias names the endpoint.
struct SocketPort(usize);
impl Drop for SocketPort {
    fn drop(&mut self) {
        let _ = completion::call(deados_abi::COMPLETION_SOCKET_CLOSE, self.0, 0, 0);
    }
}

pub(crate) fn bind_completion(id: usize, port: Handle, key: usize) -> Option<Result<()>> {
    if id < FIRST_SOCKET {
        return None;
    }
    locked(|net| {
        let socket = net.get_mut(id).ok()?;
        if socket.port.is_some() {
            return Some(Err(87));
        }
        let result = completion::call(
            deados_abi::COMPLETION_SOCKET_BIND,
            port,
            id as u64,
            key as u64,
        );
        Some(result.map(|_| socket.port = Some(SocketPort(id))))
    })
}

pub(crate) fn set_completion_modes(id: usize, modes: u8) -> Option<Result<()>> {
    if id < FIRST_SOCKET {
        return None;
    }
    locked(|net| {
        let socket = net.get_mut(id).ok()?;
        if modes & !3 != 0 {
            return Some(Err(87));
        }
        // A socket may receive notification modes before its association.
        // All aliases submit requests using the same endpoint state.
        socket.completion_modes |= modes;
        Some(Ok(()))
    })
}

#[derive(Clone, Copy)]
struct KeepAlive {
    enabled: bool,
    idle_ms: u32,
    interval_ms: u32,
}

struct Endpoint {
    id: usize,
    kind: i32,
    local: SockAddrIn,
    remote: Option<SockAddrIn>,
    stream: Option<transport::Stream>,
    // Keep an explicit wildcard bind reserved while the adapter owns I/O.
    binding: Option<transport::Stream>,
    connecting: bool,
    needs_context: bool,
    socket_error: u32,
    backlog: usize,
    queue: VecDeque<Packet>,
    bytes: usize,
    nonblock: bool,
    eof: bool,
    stopped: u8,
    reuse: i32,
    recv_size: i32,
    send_size: i32,
    recv_timeout: u32,
    send_timeout: u32,
    nodelay: i32,
    keepalive: KeepAlive,
    selection: events::Selection,
    port: Option<SocketPort>,
    completion_modes: u8,
}
impl Endpoint {
    fn set_keepalive(&mut self, value: KeepAlive) -> Result<()> {
        if self.connecting {
            return Err(INVALID);
        }
        if let Some(stream) = self.stream {
            stream.set_keepalive(value)?;
        }
        self.keepalive = value;
        Ok(())
    }

    fn close_streams(&self) {
        for stream in [self.stream, self.binding].into_iter().flatten() {
            stream.close();
        }
    }

    fn rollback_connect(&mut self, stream: transport::Stream) {
        stream.close();
        self.stream = self.binding.take();
        self.remote = None;
        if self.stream.is_some() {
            self.local.ip = 0;
        } else {
            self.local = SockAddrIn::default();
        }
    }

    fn writable(&self) -> bool {
        if let Some(stream) = self.stream {
            return self.stopped & 2 == 0
                && stream
                    .status()
                    .is_ok_and(|v| v & deados_abi::TCP_WRITABLE != 0);
        }
        self.stopped & 2 == 0 && self.kind == UDP
    }
}
impl Net {
    fn pos(&self, id: usize) -> Result<usize> {
        let id = self.aliases.iter().find(|a| a.0 == id).map_or(id, |a| a.1);
        self.sockets
            .iter()
            .position(|s| s.id == id)
            .ok_or(BAD_SOCKET)
    }
    fn get(&self, id: usize) -> Result<&Endpoint> {
        Ok(&self.sockets[self.pos(id)?])
    }
    fn get_mut(&mut self, id: usize) -> Result<&mut Endpoint> {
        let i = self.pos(id)?;
        Ok(&mut self.sockets[i])
    }
    fn open(&mut self, kind: i32) -> Result<usize> {
        if self.sockets.len() >= 256 {
            return Err(10024);
        }
        self.sockets.try_reserve(1).map_err(|_| 10055u32)?;
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or(10024u32)?;
        self.sockets.push(Endpoint {
            id,
            kind,
            local: SockAddrIn::default(),
            remote: None,
            stream: None,
            binding: None,
            connecting: false,
            needs_context: false,
            socket_error: 0,
            backlog: 0,
            queue: VecDeque::new(),
            bytes: 0,
            nonblock: false,
            eof: false,
            stopped: 0,
            reuse: 0,
            recv_size: 65536,
            send_size: 65536,
            recv_timeout: 0,
            send_timeout: 0,
            nodelay: 0,
            keepalive: KeepAlive {
                enabled: false,
                idle_ms: 7_200_000,
                interval_ms: 1_000,
            },
            selection: events::Selection::default(),
            port: None,
            completion_modes: 0,
        });
        Ok(id)
    }
    fn close(&mut self, id: usize) -> Result<i32> {
        let i = self.pos(id)?;
        extended::cancel(self, Some(id));
        if let Some(index) = self.aliases.iter().position(|a| a.0 == id) {
            self.aliases.swap_remove(index);
            return Ok(0);
        }
        // Keep the connection alive and redirect internal references when
        // the first socket closes before one of its duplicates.
        if let Some(index) = self.aliases.iter().position(|a| a.1 == id) {
            let new = self.aliases.swap_remove(index).0;
            self.sockets[i].id = new;
            for (_, origin) in self.aliases.iter_mut().chain(&mut self.tickets) {
                if *origin == id {
                    *origin = new;
                }
            }
            return Ok(0);
        }
        self.tickets.retain(|pair| pair.1 != id);
        self.sockets.swap_remove(i).close_streams();
        Ok(0)
    }
    fn bind(&mut self, id: usize, mut addr: SockAddrIn) -> Result<i32> {
        let s = self.get(id)?;
        if s.local.port != 0 {
            return Err(INVALID);
        }
        if addr.ip != 0 && addr.ip as u8 != 127 {
            return Err(10049);
        }
        if s.kind == TCP {
            let (stream, local) = transport::Stream::bind(addr, s.recv_size)?;
            let s = self.get_mut(id)?;
            s.local = local;
            s.stream = Some(stream);
            return Ok(0);
        }
        let kind = s.kind;
        let reuse = s.reuse != 0;
        let taken = |p| {
            self.sockets.iter().any(|e| {
                e.kind == kind
                    && e.local.port == p
                    && (addr.ip == 0 || e.local.ip == 0 || e.local.ip == addr.ip)
            })
        };
        if addr.port == 0 {
            loop {
                addr.port = self.port.to_be();
                self.port = self.port.checked_add(1).unwrap_or(49152);
                if !taken(addr.port) {
                    break;
                }
            }
        } else if !reuse && taken(addr.port) {
            return Err(10048);
        }
        self.get_mut(id)?.local = addr;
        Ok(0)
    }
    fn source(&mut self, id: usize) -> Result<SockAddrIn> {
        if self.get(id)?.local.port == 0 {
            self.bind(
                id,
                SockAddrIn {
                    family: 2,
                    ip: LOCAL,
                    ..Default::default()
                },
            )?;
        }
        let mut a = self.get(id)?.local;
        if a.ip == 0 {
            a.ip = LOCAL
        }
        Ok(a)
    }
}
fn locked<T>(f: impl FnOnce(&mut Net) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut NET));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
fn fail<T>(error: u32, value: T) -> T {
    unsafe { SetLastError(error) };
    value
}
fn call<T: Copy>(bad: T, f: impl FnMut(&mut Net) -> Result<T>) -> T {
    wait(bad, Some(0), false, |_, _| {}, f)
}
// Only operations already waiting when the probe budget expired see
// WSAENETRESET. A new request sees a disconnected stream.
fn initial_result<T>(result: Result<T>) -> Result<T> {
    match result {
        Err(10052) => Err(NOT_CONNECTED),
        other => other,
    }
}

/// Repeat `f` while it returns AGAIN. `streams` names what it waits for.
fn wait<T: Copy>(
    bad: T,
    timeout: Option<u32>,
    poll: bool,
    streams: impl Fn(&Net, &mut transport::Waits),
    mut f: impl FnMut(&mut Net) -> Result<T>,
) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let start = GetTickCount64();
        let mut waiting = false;
        let mut useless = 0;
        let result = loop {
            if NET.users == 0 {
                break Err(NOT_STARTED);
            }
            let r = f(&mut *(&raw mut NET));
            let r = if waiting { r } else { initial_result(r) };
            extended::progress(&mut *(&raw mut NET));
            if !matches!(r, Err(AGAIN)) {
                break r;
            }
            let left = timeout.map_or(u32::MAX, |ms| {
                ms.saturating_sub((GetTickCount64() - start) as u32)
            });
            if left == 0 {
                if poll {
                    break f(&mut *(&raw mut NET));
                }
                break Err(if timeout == Some(0) { AGAIN } else { 10060 });
            }
            waiting = true;
            // A remote process or the NIC can make progress without a local wake.
            let mut waits = transport::Waits::new();
            streams(&*(&raw const NET), &mut waits);
            match waits.rest(left, useless > 1) {
                Ok(ready) => useless = if ready { useless + 1 } else { 0 },
                Err(error) => break Err(error),
            }
        };
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result.unwrap_or_else(|e| fail(e, bad))
    }
}
fn signal() {
    unsafe { WakeAllConditionVariable(&raw mut READY) }
}
fn timeout(id: usize, send: bool) -> Option<u32> {
    locked(|n| {
        n.get(id).ok().and_then(|s| {
            let ms = if send { s.send_timeout } else { s.recv_timeout };
            if s.nonblock {
                Some(0)
            } else {
                (ms != 0).then_some(ms)
            }
        })
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAGetLastError() -> i32 {
    unsafe { GetLastError() as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSASetLastError(error: i32) {
    unsafe { SetLastError(error as u32) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAStartup(version: u16, data: *mut WsaData) -> i32 {
    if data.is_null() {
        return 10014;
    }
    let v = match version as u8 {
        0 => return 10092,
        1 => version.min(0x101),
        2 => version.min(0x202),
        _ => 0x202,
    };
    unsafe {
        data.write_bytes(0, 1);
        (*data).version = v;
        (*data).high = 0x202;
        (&mut (*data).description)[..11].copy_from_slice(b"WinSock 2.0");
        (&mut (*data).status)[..8].copy_from_slice(b"Running\0");
        if v as u8 == 1 {
            (*data).sockets = 256;
            (*data).datagram = 65507;
        }
    }
    locked(|n| {
        n.users += 1;
    });
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSACleanup() -> i32 {
    call(-1, |n| {
        n.users -= 1;
        if n.users == 0 {
            extended::cancel(n, None);
            for s in &n.sockets {
                s.close_streams();
            }
            n.sockets.clear();
            n.aliases.clear();
            n.tickets.clear();
            n.directory = services::Directory::new();
            resolver::cancel_all(n);
            signal()
        }
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn htonl(n: u32) -> u32 {
    n.to_be()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn htons(n: u16) -> u16 {
    n.to_be()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn ntohs(n: u16) -> u16 {
    u16::from_be(n)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn socket(family: i32, kind: i32, protocol: i32) -> usize {
    call(BAD, |n| {
        if family != 2 {
            return Err(10047);
        }
        if !matches!(kind, TCP | UDP) {
            return Err(10044);
        }
        if protocol != 0 && protocol != if kind == TCP { 6 } else { 17 } {
            return Err(10043);
        }
        n.open(kind)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn closesocket(id: usize) -> i32 {
    call(-1, |n| {
        let v = n.close(id)?;
        signal();
        Ok(v)
    })
}
unsafe fn address(addr: *const SockAddrIn, len: i32) -> Result<SockAddrIn> {
    if addr.is_null() || len < 16 {
        return Err(FAULT);
    }
    let a = unsafe { addr.read_unaligned() };
    if a.family != 2 {
        return Err(10047);
    }
    Ok(a)
}
unsafe fn output(addr: *mut SockAddrIn, len: *mut i32, a: SockAddrIn) -> Result<i32> {
    if addr.is_null() || len.is_null() || unsafe { *len } < 16 {
        return Err(FAULT);
    }
    unsafe {
        addr.write_unaligned(a);
        *len = 16;
    }
    Ok(0)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn bind(id: usize, addr: *const SockAddrIn, len: i32) -> i32 {
    call(-1, |n| n.bind(id, unsafe { address(addr, len)? }))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getsockname(id: usize, addr: *mut SockAddrIn, len: *mut i32) -> i32 {
    call(-1, |n| {
        let s = n.get(id)?;
        let a = s.local;
        if a.port == 0 || s.needs_context {
            return Err(INVALID);
        }
        unsafe { output(addr, len, a) }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn listen(id: usize, backlog: i32) -> i32 {
    call(-1, |n| {
        let s = n.get_mut(id)?;
        if s.kind != TCP {
            return Err(UNSUPPORTED);
        }
        if s.remote.is_some() {
            return Err(10056);
        }
        if s.local.port == 0 {
            return Err(INVALID);
        }
        let backlog = backlog.clamp(1, 256) as usize;
        let stream = s.stream.ok_or(INVALID)?;
        if s.selection.selected() {
            transport::monitor(n)?;
        }
        stream.call(deados_abi::TCP_LISTEN, backlog as u64, 0)?;
        n.get_mut(id)?.backlog = backlog;
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn connect(id: usize, addr: *const SockAddrIn, len: i32) -> i32 {
    let mut connecting = false;
    let limit = if timeout(id, true) == Some(0) {
        0
    } else {
        18000
    };
    let streams = |n: &Net, w: &mut transport::Waits| w.add(n, id, transport::CONNECTED);
    wait(-1, Some(limit), false, streams, |n| {
        let a = unsafe { address(addr, len)? };
        let s = n.get(id)?;
        if connecting {
            let stream = s.stream.ok_or(NOT_CONNECTED)?;
            return match stream.status() {
                Ok(_) => Ok(0),
                Err(AGAIN) => Err(AGAIN),
                Err(error) => {
                    n.get_mut(id)?.rollback_connect(stream);
                    Err(error)
                }
            };
        }
        if s.backlog != 0 {
            return Err(INVALID);
        }
        if s.kind == TCP && s.remote.is_some() {
            return Err(if s.connecting { 10037 } else { 10056 });
        }
        if a.ip as u8 != 127 {
            if s.kind != TCP || a.ip == 0 {
                return Err(10051);
            }
            if s.local.ip != 0 || (s.local.port != 0 && s.stream.is_none()) {
                return Err(UNSUPPORTED);
            }
            let asynchronous = s.nonblock;
            let (stream, local) = transport::Stream::open(a, s.stream, s.keepalive, s.nodelay != 0)?;
            if asynchronous && let Err(e) = transport::monitor(n) {
                stream.close();
                return Err(e);
            }
            let s = n.get_mut(id)?;
            s.socket_error = 0;
            s.connecting = asynchronous;
            s.selection.rearm(events::CONNECT | events::WRITE);
            s.local = local;
            s.remote = Some(a);
            s.binding = s.stream.replace(stream);
            connecting = true;
            return Err(AGAIN);
        }
        let source = n.source(id)?;
        if n.get(id)?.kind == UDP {
            n.get_mut(id)?.remote = Some(a);
            return Ok(0);
        }
        let s = n.get(id)?;
        let stream = s.stream.ok_or(INVALID)?;
        if s.selection.selected() {
            transport::monitor(n)?;
        }
        let result = stream.connect(a);
        let s = n.get_mut(id)?;
        if let Err(e) = result {
            if s.nonblock && e == 10061 {
                s.socket_error = e;
                s.selection.failure(events::CONNECT, e);
                signal();
                return Err(AGAIN);
            }
            return Err(e);
        }
        s.socket_error = 0;
        s.local = source;
        s.remote = Some(a);
        s.selection.notify(events::CONNECT | events::WRITE);
        signal();
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn accept(id: usize, addr: *mut SockAddrIn, len: *mut i32) -> usize {
    let streams = |n: &Net, w: &mut transport::Waits| w.add(n, id, transport::READ);
    wait(BAD, timeout(id, false), false, streams, |n| {
        let l = n.get(id)?;
        if l.backlog == 0 {
            return Err(INVALID);
        }
        if !addr.is_null() && (len.is_null() || unsafe { len.read_unaligned() } < 16) {
            return Err(FAULT);
        }
        if !l.readable() {
            return Err(AGAIN);
        }
        let selection = l.selection.inherited(n.next)?;
        let child = n.open(TCP)?;
        n.get_mut(child)?.selection = selection;
        let remote = match n.accept_stream(id, child, false) {
            Ok((_, remote)) => remote,
            Err(e) => {
                n.close(child)?;
                return Err(e);
            }
        };
        if !addr.is_null() {
            unsafe {
                addr.write_unaligned(remote);
                len.write_unaligned(16)
            }
        }
        Ok(child)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn shutdown(id: usize, how: i32) -> i32 {
    call(-1, |n| {
        if !(0..=2).contains(&how) {
            return Err(INVALID);
        }
        let s = n.get_mut(id)?;
        if s.remote.is_none() {
            return Err(NOT_CONNECTED);
        }
        if how != 0
            && let Some(stream) = s.stream
        {
            stream.call(deados_abi::TCP_SHUTDOWN, 0, 0)?;
        }
        s.stopped |= how as u8 + 1;
        signal();
        Ok(0)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn send(id: usize, data: *const u8, len: i32, flags: i32) -> i32 {
    unsafe { sendto(id, data, len, flags, ptr::null(), 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn sendto(
    id: usize,
    data: *const u8,
    len: i32,
    flags: i32,
    addr: *const SockAddrIn,
    size: i32,
) -> i32 {
    let streams = |n: &Net, w: &mut transport::Waits| w.add(n, id, transport::WRITE);
    wait(-1, timeout(id, true), false, streams, |n| unsafe {
        sendto_once(n, id, data, len, flags, addr, size)
    })
}
unsafe fn sendto_once(
    n: &mut Net,
    id: usize,
    data: *const u8,
    len: i32,
    flags: i32,
    addr: *const SockAddrIn,
    size: i32,
) -> Result<i32> {
    let s = n.get(id)?;
    if flags != 0 {
        return Err(UNSUPPORTED);
    }
    if len < 0 || (len != 0 && data.is_null()) {
        return Err(FAULT);
    }
    if s.stopped & 2 != 0 {
        return Err(10058);
    }
    let udp = s.kind == UDP;
    let dest = if udp && !addr.is_null() {
        unsafe { address(addr, size)? }
    } else {
        s.remote.ok_or(NOT_CONNECTED)?
    };
    if let Some(stream) = s.stream {
        if extended::queued_send(n, &n.transfers, s.id) {
            n.get_mut(id)?.selection.rearm(events::WRITE);
            return Err(AGAIN);
        }
        // A zero SO_SNDBUF requests direct submission. The transport
        // still limits the transfer to what the peer can accept.
        let count = if s.send_size == 0 {
            len
        } else {
            len.min(s.send_size)
        };
        let sent = stream.call(deados_abi::TCP_SEND, data as u64, count as u64);
        if sent == Err(AGAIN) {
            n.get_mut(id)?.selection.rearm(events::WRITE);
        }
        return sent.map(|n| n as i32);
    }
    if dest.ip as u8 != 127 {
        return Err(10051);
    }
    if udp && len > 65507 {
        return Err(10040);
    }
    if !udp {
        return Err(NOT_CONNECTED);
    }
    let source = n.source(id)?;
    let Some(dst) = n.sockets.iter_mut().find(|e| {
        e.kind == UDP
            && e.local.port == dest.port
            && (e.local.ip == 0 || e.local.ip == dest.ip)
            && e.remote
                .is_none_or(|a| a.ip == source.ip && a.port == source.port)
    }) else {
        return Ok(len);
    };
    let count = len as usize;
    if count > (dst.recv_size as usize).saturating_sub(dst.bytes) || dst.queue.len() >= 1024 {
        return Ok(len);
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(count).map_err(|_| 10055u32)?;
    if count != 0 {
        bytes.extend_from_slice(unsafe { slice::from_raw_parts(data, count) })
    }
    dst.queue.try_reserve(1).map_err(|_| 10055u32)?;
    dst.queue.push_back(Packet {
        source,
        data: bytes,
        offset: 0,
    });
    dst.bytes += count;
    dst.notify_read();
    signal();
    Ok(count as i32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn recv(id: usize, data: *mut u8, len: i32, flags: i32) -> i32 {
    unsafe { recvfrom(id, data, len, flags, ptr::null_mut(), ptr::null_mut()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn recvfrom(
    id: usize,
    data: *mut u8,
    len: i32,
    flags: i32,
    addr: *mut SockAddrIn,
    size: *mut i32,
) -> i32 {
    let streams = |n: &Net, w: &mut transport::Waits| w.add(n, id, transport::READ);
    wait(-1, timeout(id, false), false, streams, |n| unsafe {
        recvfrom_once(n, id, data, len, flags, addr, size)
    })
}
unsafe fn recvfrom_once(
    n: &mut Net,
    id: usize,
    data: *mut u8,
    len: i32,
    flags: i32,
    addr: *mut SockAddrIn,
    size: *mut i32,
) -> Result<i32> {
    let s = n.get_mut(id)?;
    if flags & !2 != 0 {
        return Err(UNSUPPORTED);
    }
    if len < 0 || (len != 0 && data.is_null()) {
        return Err(FAULT);
    }
    if s.stopped & 1 != 0 {
        return Err(10058);
    }
    let udp = s.kind == UDP;
    if !udp && s.remote.is_none() {
        return Err(NOT_CONNECTED);
    }
    if udp && s.local.port == 0 {
        return Err(INVALID);
    }
    if let Some(stream) = s.stream {
        let op = if flags & 2 != 0 {
            deados_abi::TCP_PEEK
        } else {
            deados_abi::TCP_RECV
        };
        let result = stream.call(op, data as u64, len as u64);
        s.selection.rearm(events::READ);
        if s.selection.selected() && result != Err(AGAIN) {
            // Report what is left. The kernel reports only what is new.
            s.refresh(stream);
        }
        return result.map(|n| n as i32);
    }
    let Some(p) = s.queue.front_mut() else {
        return if s.eof { Ok(0) } else { Err(AGAIN) };
    };
    if udp && !addr.is_null() {
        unsafe {
            output(addr, size, p.source)?;
        }
    }
    let available = p.data.len() - p.offset;
    let count = available.min(len as usize);
    if count > 0 {
        unsafe { ptr::copy_nonoverlapping(p.data.as_ptr().add(p.offset), data, count) }
    }
    if flags == 0 {
        p.offset += count;
        s.bytes -= if udp { available } else { count };
        if udp || count == available {
            s.queue.pop_front();
        }
        signal();
    }
    s.selection.rearm(events::READ);
    s.notify_read();
    if udp && count < available {
        return Err(10040);
    }
    Ok(count as i32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ioctlsocket(id: usize, cmd: i32, arg: *mut u32) -> i32 {
    call(-1, |n| {
        let s = n.get_mut(id)?;
        if arg.is_null() {
            return Err(FAULT);
        }
        unsafe {
            match cmd as u32 {
                0x8004667e if s.selection.selected() && arg.read_unaligned() == 0 => {
                    return Err(INVALID);
                }
                0x8004667e => s.nonblock = arg.read_unaligned() != 0,
                0x4004667f => arg.write_unaligned(match s.stream {
                    Some(stream) => stream.status()? as u32,
                    None => s.bytes as u32,
                }),
                _ => return Err(INVALID),
            }
        }
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getsockopt(
    id: usize,
    level: i32,
    name: i32,
    data: *mut u8,
    size: *mut i32,
) -> i32 {
    call(-1, |n| {
        let s = n.get_mut(id)?;
        if data.is_null() || size.is_null() || unsafe { *size } < 1 {
            return Err(FAULT);
        }
        // Build 26100 writes one byte for SO_KEEPALIVE, even for a BOOL buffer.
        if (level, name) == KEEPALIVE_OPTION {
            if s.kind != TCP {
                return Err(10042);
            }
            unsafe {
                data.write(u8::from(s.keepalive.enabled));
                *size = 1;
            }
            return Ok(0);
        }
        if unsafe { *size } < 4 {
            return Err(FAULT);
        }
        let v = match (level, name) {
            (65535, 0x1008) => s.kind,
            (65535, 0x1007) => core::mem::take(&mut s.socket_error) as i32,
            (65535, 2) => i32::from(s.backlog != 0),
            (65535, 4) => s.reuse,
            (65535, 0x1001) => s.send_size,
            (65535, 0x1002) => s.recv_size,
            (65535, 0x1005) => s.send_timeout as i32,
            (65535, 0x1006) => s.recv_timeout as i32,
            (6, 1) if s.kind == TCP => s.nodelay,
            // TCP_KEEPIDLE and TCP_KEEPINTVL report whole seconds.
            (6, 3) if s.kind == TCP => (s.keepalive.idle_ms / 1000) as i32,
            (6, 17) if s.kind == TCP => (s.keepalive.interval_ms / 1000) as i32,
            _ => return Err(10042),
        };
        unsafe {
            data.cast::<i32>().write_unaligned(v);
            *size = 4
        }
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn setsockopt(
    id: usize,
    level: i32,
    name: i32,
    data: *const u8,
    size: i32,
) -> i32 {
    call(-1, |n| {
        let s = n.get_mut(id)?;
        if (level, name) == (65535, 0x7010) {
            // SO_UPDATE_CONNECT_CONTEXT publishes the ConnectEx endpoint.
            if !s.needs_context {
                return Err(INVALID);
            }
            s.needs_context = false;
            return Ok(0);
        }
        if (level, name) == KEEPALIVE_OPTION {
            if s.kind != TCP {
                return Err(10042);
            }
            if data.is_null() || size < 1 {
                return Err(FAULT);
            }
            s.set_keepalive(KeepAlive {
                enabled: unsafe { data.read() } != 0,
                ..s.keepalive
            })?;
            return Ok(0);
        }
        if data.is_null() || size < 4 {
            return Err(FAULT);
        }
        let v = unsafe { data.cast::<i32>().read_unaligned() };
        match (level, name) {
            (65535, 4) => s.reuse = i32::from(v != 0),
            (65535, 0x1001) if v > 0 || (v == 0 && s.kind == TCP) => s.send_size = v,
            (65535, 0x1002) if v > 0 => {
                if let Some(stream) = s.stream {
                    stream.set_limit(v)?
                }
                s.recv_size = v;
            }
            (65535, 0x1005) => s.send_timeout = v as u32,
            (65535, 0x1006) => s.recv_timeout = v as u32,
            (6, 1) if s.kind == TCP => {
                if let Some(stream) = s.stream {
                    stream.set_nodelay(v != 0)?
                }
                s.nodelay = i32::from(v != 0);
            }
            _ => return Err(10042),
        }
        signal();
        Ok(0)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn __WSAFDIsSet(id: usize, set: *const FdSet) -> i32 {
    if set.is_null() {
        return 0;
    }
    unsafe {
        let sockets = (&raw const (*set).sockets).cast::<usize>();
        i32::from((0..(*set).count as usize).any(|i| *sockets.add(i) == id))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn select(
    _nfds: i32,
    read: *mut FdSet,
    write: *mut FdSet,
    except: *mut FdSet,
    time: *const TimeVal,
) -> i32 {
    let ms = if time.is_null() {
        None
    } else {
        let t = unsafe { &*time };
        if t.seconds < 0 || !(0..1000000).contains(&t.micros) {
            return fail(INVALID, -1);
        }
        Some(
            (t.seconds as u32)
                .saturating_mul(1000)
                .saturating_add((t.micros as u32).div_ceil(1000)),
        )
    };
    let sets = [read, write, except];
    let start = unsafe { GetTickCount64() };
    // The third set has no stream condition. The monitor signals its errors.
    let streams = |n: &Net, w: &mut transport::Waits| {
        for (&set, ready) in sets.iter().zip([transport::READ, transport::WRITABLE]) {
            if let Some(set) = unsafe { set.as_ref() } {
                for &id in &set.sockets[..set.count.min(64) as usize] {
                    w.add(n, id, ready);
                }
            }
        }
    };
    wait(-1, ms, true, streams, |n| {
        let mut total = 0;
        let mut any = false;
        let mut keep = [0u64; 3];
        for (k, &p) in sets.iter().enumerate() {
            if p.is_null() {
                continue;
            }
            let count = unsafe { (*p).count };
            if count > 64 {
                return Err(INVALID);
            }
            for i in 0..count as usize {
                any = true;
                let s = n.get(unsafe { (*p).sockets[i] })?;
                let ready = match k {
                    0 => s.readable(),
                    1 => s.writable(),
                    _ => s.socket_error != 0,
                };
                if ready {
                    total += 1;
                    keep[k] |= 1 << i
                }
            }
        }
        if !any {
            return Err(INVALID);
        }
        if total == 0 && ms.is_none_or(|ms| unsafe { GetTickCount64() } - start < u64::from(ms)) {
            return Err(AGAIN);
        }
        for (k, &p) in sets.iter().enumerate() {
            if p.is_null() {
                continue;
            }
            unsafe {
                let mut out = 0;
                for i in 0..(*p).count as usize {
                    if keep[k] & (1 << i) != 0 {
                        (*p).sockets[out] = (*p).sockets[i];
                        out += 1;
                    }
                }
                (*p).count = out as u32;
            }
        }
        Ok(total)
    })
}

// Winsock returns thread-owned scratch storage. Never move a live row.
struct Names {
    tid: u32,
    dotted: [u8; 16],
    name: [u8; 64],
    ip: u32,
    addresses: [*mut u8; 2],
    aliases: [*mut u8; 1],
    host: HostEnt,
    service: ServEnt,
    protocol: protocols::ProtoEnt,
    protocol_aliases: [*const u8; 2],
}
static mut NAMES: [Names; 32] = [const { unsafe { core::mem::zeroed() } }; 32];
fn names<T>(f: impl FnOnce(&mut Names) -> Result<T>) -> Result<T> {
    let tid = unsafe { GetCurrentThreadId() };
    // Only the owning thread accesses the result. Inspect just the tid
    // of other rows, under LOCK, without borrowing their returned fields.
    unsafe {
        let rows = (&raw mut NAMES).cast::<Names>();
        let i = (0..32)
            .find(|&i| (*rows.add(i)).tid == tid)
            .or_else(|| (0..32).find(|&i| (*rows.add(i)).tid == 0))
            .ok_or(10055u32)?;
        let row = &mut *rows.add(i);
        row.tid = tid;
        f(row)
    }
}
pub(crate) fn detach() {
    let tid = unsafe { GetCurrentThreadId() };
    locked(|_| unsafe {
        let rows = (&raw mut NAMES).cast::<Names>();
        for i in 0..32 {
            if (*rows.add(i)).tid == tid {
                rows.add(i).write_bytes(0, 1)
            }
        }
    });
}
unsafe fn text<'a>(s: *const u8) -> Result<&'a [u8]> {
    if s.is_null() {
        return Err(FAULT);
    }
    for i in 0..256 {
        if unsafe { *s.add(i) } == 0 {
            return Ok(unsafe { slice::from_raw_parts(s, i) });
        }
    }
    Err(INVALID)
}
// Berkeley numbers-and-dots notation permits one to four components.
fn parse(bytes: &[u8]) -> Option<u32> {
    let mut parts = bytes.split(|&c| c == b'.').peekable();
    let mut value = 0u32;
    let mut bits = 32;
    while let Some(part) = parts.next() {
        let (digits, radix) = match part {
            [b'0', b'x' | b'X', rest @ ..] => (rest, 16),
            [b'0', ..] => (part, 8),
            _ => (part, 10),
        };
        if digits.is_empty() {
            return None;
        }
        let mut v = 0u32;
        for &c in digits {
            v = v
                .checked_mul(radix)?
                .checked_add((c as char).to_digit(radix)?)?;
        }
        if parts.peek().is_none() {
            if u64::from(v) >= 1u64 << bits {
                return None;
            }
            return Some((value | v).to_be());
        }
        if bits == 8 || v > 255 {
            return None;
        }
        bits -= 8;
        value |= v << bits;
    }
    None
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn inet_addr(name: *const u8) -> u32 {
    unsafe { text(name) }
        .ok()
        .and_then(parse)
        .unwrap_or(u32::MAX)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn inet_ntoa(ip: u32) -> *mut u8 {
    locked(|_| {
        names(|r| {
            r.dotted = iphlp::dotted(ip.to_ne_bytes());
            Ok(r.dotted.as_mut_ptr())
        })
    })
    .unwrap_or(ptr::null_mut())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAAddressToStringA(
    addr: *mut SockAddrIn,
    size: u32,
    protocol: *mut c_void,
    dst: *mut u8,
    len: *mut u32,
) -> i32 {
    call(-1, |_| {
        if len.is_null() {
            return Err(FAULT);
        }
        if !protocol.is_null() {
            return Err(UNSUPPORTED);
        }
        let a = unsafe { address(addr, size as i32)? };
        let dotted = iphlp::dotted(a.ip.to_ne_bytes());
        let mut buf = [0u8; 22];
        let mut n = dotted.iter().position(|&x| x == 0).unwrap();
        buf[..n].copy_from_slice(&dotted[..n]);
        if a.port != 0 {
            buf[n] = b':';
            n += 1;
            let port = u16::from_be(a.port);
            for d in [10000, 1000, 100, 10, 1] {
                if port >= d {
                    buf[n] = b'0' + (port / d % 10) as u8;
                    n += 1;
                }
            }
        }
        unsafe {
            let cap = *len;
            *len = n as u32 + 1;
            if dst.is_null() || cap < *len {
                return Err(FAULT);
            }
            ptr::copy_nonoverlapping(buf.as_ptr(), dst, n + 1);
        }
        Ok(0)
    })
}
pub(crate) const COMPUTER: &[u8] = b"DeadOS";
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn gethostname(dst: *mut u8, len: i32) -> i32 {
    call(-1, |_| {
        if dst.is_null() || len <= COMPUTER.len() as i32 {
            return Err(FAULT);
        }
        unsafe {
            ptr::copy_nonoverlapping(COMPUTER.as_ptr(), dst, COMPUTER.len());
            *dst.add(COMPUTER.len()) = 0;
        }
        Ok(0)
    })
}
fn host(name: &[u8], ip: u32) -> Result<*mut HostEnt> {
    names(|r| {
        if name.len() >= r.name.len() {
            return Err(11001);
        }
        r.name[..name.len()].copy_from_slice(name);
        r.name[name.len()] = 0;
        r.ip = ip;
        r.addresses[0] = (&raw mut r.ip).cast();
        r.host = HostEnt {
            name: r.name.as_mut_ptr(),
            aliases: r.aliases.as_mut_ptr(),
            family: 2,
            length: 4,
            addresses: r.addresses.as_mut_ptr(),
        };
        Ok(&raw mut r.host)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn gethostbyname(name: *const u8) -> *mut HostEnt {
    if !locked(|n| n.users != 0) {
        return fail(NOT_STARTED, ptr::null_mut());
    }
    // Never hold the process-wide socket lock during a network lookup.
    let result = (|| {
        let name = if name.is_null() {
            COMPUTER
        } else {
            unsafe { text(name)? }
        };
        let (canonical, address) = if name.is_empty() || name.eq_ignore_ascii_case(COMPUTER) {
            (COMPUTER, LOCAL)
        } else if name.eq_ignore_ascii_case(b"localhost") {
            (b"localhost".as_slice(), LOCAL)
        } else {
            (name, resolver::ipv4(name, false)?)
        };
        locked(|net| {
            if net.users == 0 {
                return Err(NOT_STARTED);
            }
            host(canonical, address)
        })
    })();
    result.unwrap_or_else(|e| fail(e, ptr::null_mut()))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn gethostbyaddr(
    addr: *const u8,
    len: i32,
    family: i32,
) -> *mut HostEnt {
    call(ptr::null_mut(), |_| {
        if family != 2 {
            return Err(10047);
        }
        if addr.is_null() || len != 4 {
            return Err(FAULT);
        }
        let ip = unsafe { addr.cast::<u32>().read_unaligned() };
        if ip != LOCAL {
            return Err(11001);
        }
        host(b"localhost", ip)
    })
}
const SERVICES: &[(&[u8], u16, &[u8])] = &[
    (b"http\0", 80, b"tcp\0"),
    (b"https\0", 443, b"tcp\0"),
    (b"ftp\0", 21, b"tcp\0"),
    (b"domain\0", 53, b"tcp\0"),
    (b"domain\0", 53, b"udp\0"),
    (b"smtp\0", 25, b"tcp\0"),
    (b"ntp\0", 123, b"udp\0"),
    (b"pop3\0", 110, b"tcp\0"),
    (b"imap\0", 143, b"tcp\0"),
];
fn service(name: Option<&[u8]>, port: Option<u16>, proto: Option<&[u8]>) -> Result<*mut ServEnt> {
    for &(n, p, t) in SERVICES {
        if name.is_some_and(|s| !s.eq_ignore_ascii_case(&n[..n.len() - 1]))
            || port.is_some_and(|v| v != p.to_be())
            || proto.is_some_and(|s| !s.eq_ignore_ascii_case(&t[..t.len() - 1]))
        {
            continue;
        }
        return names(|r| {
            r.service = ServEnt {
                name: n.as_ptr().cast_mut(),
                aliases: r.aliases.as_mut_ptr(),
                port: p.to_be() as i16,
                protocol: t.as_ptr().cast_mut(),
            };
            Ok(&raw mut r.service)
        });
    }
    Err(11004)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getservbyname(name: *const u8, protocol: *const u8) -> *mut ServEnt {
    call(ptr::null_mut(), |_| unsafe {
        service(
            Some(text(name)?),
            None,
            if protocol.is_null() {
                None
            } else {
                Some(text(protocol)?)
            },
        )
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getservbyport(port: i32, protocol: *const u8) -> *mut ServEnt {
    call(ptr::null_mut(), |_| unsafe {
        service(
            None,
            Some(port as u16),
            if protocol.is_null() {
                None
            } else {
                Some(text(protocol)?)
            },
        )
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetHostNameW(dst: *mut u16, len: i32) -> i32 {
    call(-1, |_| {
        if dst.is_null() || len <= COMPUTER.len() as i32 {
            return Err(FAULT);
        }
        for (i, b) in COMPUTER.iter().copied().chain([0]).enumerate() {
            unsafe { dst.add(i).write(u16::from(b)) };
        }
        Ok(0)
    })
}

#[repr(C)]
pub struct PollFd {
    socket: usize,
    events: i16,
    returned: i16,
}

const _: () = {
    assert!(size_of::<PollFd>() == 2 * size_of::<usize>());
    assert!(core::mem::offset_of!(PollFd, returned) == size_of::<usize>() + 2);
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAPoll(fds: *mut PollFd, count: u32, timeout: i32) -> i32 {
    if count == 0 || count as usize > isize::MAX as usize / size_of::<PollFd>() {
        return fail(INVALID, -1);
    }
    if fds.is_null() {
        return fail(FAULT, -1);
    }
    let ms = u32::try_from(timeout).ok();
    let start = unsafe { GetTickCount64() };
    let streams = |net: &Net, w: &mut transport::Waits| {
        for item in unsafe { slice::from_raw_parts(fds, count as usize) } {
            for (event, ready) in [(0x100, transport::READ), (0x10, transport::WRITABLE)] {
                if item.events & event != 0 {
                    w.add(net, item.socket, ready);
                }
            }
        }
    };
    wait(-1, ms, true, streams, |net| {
        let mut valid = false;
        let mut ready = 0;
        for i in 0..count as usize {
            let item = unsafe { &mut *fds.add(i) };
            item.returned = 0;
            // MS Winsock supports RDNORM, RDBAND and WRNORM. There is
            // currently no out-of-band data source.
            if item.events & !0x310 != 0 {
                return Err(INVALID);
            }
            if let Ok(endpoint) = net.get(item.socket) {
                valid = true;
                if endpoint.readable() {
                    item.returned |= item.events & 0x100;
                }
                if endpoint.writable() {
                    item.returned |= item.events & 0x10;
                }
                if endpoint.socket_error != 0 {
                    item.returned |= 0x13;
                }
                if endpoint.eof {
                    item.returned |= 2;
                }
            } else {
                item.returned = 4;
            }
            ready += i32::from(item.returned != 0);
        }
        if !valid {
            return Err(BAD_SOCKET);
        }
        if ready == 0
            && ms.is_none_or(|t| unsafe { GetTickCount64() }.wrapping_sub(start) < u64::from(t))
        {
            return Err(AGAIN);
        }
        Ok(ready)
    })
}
