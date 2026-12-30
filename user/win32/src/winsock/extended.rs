//! Winsock 2 operations over the existing local endpoints.
use super::*;
use core::sync::atomic::{AtomicUsize, Ordering};
use deados_bindings::kernel32::Overlapped;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn ntohl(n: u32) -> u32 {
    u32::from_be(n)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getpeername(id: usize, out: *mut SockAddrIn, len: *mut i32) -> i32 {
    call(-1, |net| {
        let socket = net.get(id)?;
        if socket.connecting || socket.needs_context {
            return Err(NOT_CONNECTED);
        }
        let peer = socket.remote.ok_or(NOT_CONNECTED)?;
        unsafe { output(out, len, peer) }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSASocketA(
    family: i32,
    kind: i32,
    protocol: i32,
    provider: *const c_void,
    group: u32,
    flags: u32,
) -> usize {
    // The local provider uses only the common, non-string catalogue fields.
    unsafe { WSASocketW(family, kind, protocol, provider, group, flags) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSASocketW(
    family: i32,
    kind: i32,
    protocol: i32,
    provider: *const c_void,
    group: u32,
    flags: u32,
) -> usize {
    if group != 0 || flags & !0x81 != 0 {
        return fail(UNSUPPORTED, BAD);
    }
    if !provider.is_null() {
        return unsafe { catalog::from_info(provider, family, kind, protocol) };
    }
    unsafe { socket(family, kind, protocol) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn inet_ntop(
    family: i32,
    addr: *const u8,
    dest: *mut u8,
    len: usize,
) -> *const u8 {
    if addr.is_null() || dest.is_null() {
        return fail(FAULT, ptr::null());
    }
    let mut buffer = [0; 46];
    let size = match family {
        2 => {
            let dotted = iphlp::dotted(unsafe { addr.cast::<[u8; 4]>().read_unaligned() });
            let n = dotted.iter().position(|&b| b == 0).unwrap();
            buffer[..n].copy_from_slice(&dotted[..n]);
            n
        }
        23 => {
            use core::fmt::Write;
            struct Address<'a>(&'a mut [u8], usize);
            impl Write for Address<'_> {
                fn write_str(&mut self, s: &str) -> core::fmt::Result {
                    let end = self.1 + s.len();
                    self.0
                        .get_mut(self.1..end)
                        .ok_or(core::fmt::Error)?
                        .copy_from_slice(s.as_bytes());
                    self.1 = end;
                    Ok(())
                }
            }
            let mut out = Address(&mut buffer, 0);
            let ip = core::net::Ipv6Addr::from(unsafe { addr.cast::<[u8; 16]>().read_unaligned() });
            if write!(out, "{ip}").is_err() {
                return fail(INVALID, ptr::null());
            }
            out.1
        }
        _ => return fail(10047, ptr::null()),
    };
    if len <= size {
        return fail(INVALID, ptr::null());
    }
    unsafe { ptr::copy_nonoverlapping(buffer.as_ptr(), dest, size + 1) };
    dest
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Buffer {
    length: u32,
    data: *mut u8,
}

const _: () = {
    assert!(size_of::<Buffer>() == 2 * size_of::<usize>());
    assert!(core::mem::offset_of!(Buffer, data) == size_of::<usize>());
};

unsafe fn buffers<'a>(list: *const Buffer, count: u32) -> Result<(&'a [Buffer], usize)> {
    if count == 0 {
        return Err(INVALID);
    }
    if list.is_null() || count as usize > isize::MAX as usize / size_of::<Buffer>() {
        return Err(FAULT);
    }
    let bufs = unsafe { slice::from_raw_parts(list, count as usize) };
    let mut size = 0usize;
    for b in bufs {
        if b.length != 0 && b.data.is_null() {
            return Err(FAULT);
        }
        size = size
            .checked_add(b.length as usize)
            .filter(|&n| n <= i32::MAX as usize)
            .ok_or(10040u32)?;
    }
    Ok((bufs, size))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSASend(
    id: usize,
    list: *const Buffer,
    count: u32,
    done: *mut u32,
    flags: u32,
    ov: *mut c_void,
    cb: *const c_void,
) -> i32 {
    unsafe { WSASendTo(id, list, count, done, flags, ptr::null(), 0, ov, cb) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSASendTo(
    id: usize,
    list: *const Buffer,
    count: u32,
    done: *mut u32,
    flags: u32,
    to: *const SockAddrIn,
    to_len: i32,
    ov: *mut c_void,
    cb: *const c_void,
) -> i32 {
    if !cb.is_null() {
        return fail(UNSUPPORTED, -1);
    }
    if !ov.is_null() {
        let target = if to.is_null() {
            None
        } else {
            match unsafe { address(to, to_len) } {
                Ok(v) => Some(v),
                Err(e) => return fail(e, -1),
            }
        };
        return unsafe {
            submit(
                id,
                list,
                count,
                done,
                flags,
                ov.cast(),
                Action::Send(target, 0),
            )
        };
    }
    if done.is_null() {
        return fail(FAULT, -1);
    }
    let (bufs, size) = match unsafe { buffers(list, count) } {
        Ok(v) => v,
        Err(e) => return fail(e, -1),
    };
    // Preserve a UDP message boundary across all source buffers.
    let mut packet = Vec::new();
    let data = if bufs.len() == 1 {
        bufs[0].data.cast_const()
    } else {
        if packet.try_reserve_exact(size).is_err() {
            return fail(10055, -1);
        }
        for b in bufs {
            if b.length != 0 {
                packet
                    .extend_from_slice(unsafe { slice::from_raw_parts(b.data, b.length as usize) });
            }
        }
        packet.as_ptr()
    };
    let n = unsafe { sendto(id, data, size as i32, flags as i32, to, to_len) };
    if n < 0 {
        return -1;
    }
    unsafe { done.write(n as u32) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSARecv(
    id: usize,
    list: *const Buffer,
    count: u32,
    done: *mut u32,
    flags: *mut u32,
    ov: *mut c_void,
    cb: *const c_void,
) -> i32 {
    unsafe {
        WSARecvFrom(
            id,
            list,
            count,
            done,
            flags,
            ptr::null_mut(),
            ptr::null_mut(),
            ov,
            cb,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSARecvFrom(
    id: usize,
    list: *const Buffer,
    count: u32,
    done: *mut u32,
    flags: *mut u32,
    from: *mut SockAddrIn,
    from_len: *mut i32,
    ov: *mut c_void,
    cb: *const c_void,
) -> i32 {
    if !cb.is_null() {
        return fail(UNSUPPORTED, -1);
    }
    if !ov.is_null() && !flags.is_null() {
        return unsafe {
            submit(
                id,
                list,
                count,
                done,
                flags.read(),
                ov.cast(),
                Action::Receive(from, from_len),
            )
        };
    }
    if done.is_null() || flags.is_null() {
        return fail(FAULT, -1);
    }
    let (bufs, size) = match unsafe { buffers(list, count) } {
        Ok(v) => v,
        Err(e) => return fail(e, -1),
    };
    let mut scratch = Vec::new();
    let dest = if bufs.len() == 1 {
        bufs[0].data
    } else {
        if scratch.try_reserve_exact(size).is_err() {
            return fail(10055, -1);
        }
        scratch.resize(size, 0u8);
        scratch.as_mut_ptr()
    };
    let n = unsafe { recvfrom(id, dest, size as i32, flags.read() as i32, from, from_len) };
    // recvfrom still copies the fitting prefix on a truncated datagram.
    if n < 0 && unsafe { GetLastError() } != 10040 {
        return -1;
    }
    if bufs.len() > 1 {
        let mut left = if n < 0 {
            &scratch[..]
        } else {
            &scratch[..n as usize]
        };
        for b in bufs {
            let take = left.len().min(b.length as usize);
            if take != 0 {
                unsafe { ptr::copy_nonoverlapping(left.as_ptr(), b.data, take) };
            }
            left = &left[take..];
            if left.is_empty() {
                break;
            }
        }
    }
    if n < 0 {
        return -1;
    }
    unsafe {
        done.write(n as u32);
        flags.write(0);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAIoctl(
    id: usize,
    code: u32,
    input: *const u32,
    input_len: u32,
    out: *mut u32,
    out_len: u32,
    done: *mut u32,
    ov: *mut c_void,
    cb: *const c_void,
) -> i32 {
    if !ov.is_null() || !cb.is_null() {
        return fail(UNSUPPORTED, -1);
    }
    if done.is_null() {
        return fail(FAULT, -1);
    }
    if code == 0xc8000006 {
        return unsafe { extensions::lookup(id, input, input_len, out, out_len, done) };
    }
    if code == 0x9800_0004 {
        // SIO_KEEPALIVE_VALS takes three ULONGs on both ABIs.
        return call(-1, |net| {
            let socket = net.get_mut(id)?;
            if socket.kind != TCP || input.is_null() || input_len < 12 {
                unsafe { done.write(0) };
                return Err(if socket.kind != TCP {
                    UNSUPPORTED
                } else {
                    FAULT
                });
            }
            let [on, idle_ms, interval_ms] = unsafe { input.cast::<[u32; 3]>().read_unaligned() };
            unsafe { done.write(0) };
            // Build 26100 enables only for 1. Disabling preserves both
            // timers for a subsequent SO_KEEPALIVE enable.
            let value = if on == 1 {
                KeepAlive {
                    enabled: true,
                    idle_ms,
                    interval_ms,
                }
            } else {
                KeepAlive {
                    enabled: false,
                    ..socket.keepalive
                }
            };
            socket.set_keepalive(value)?;
            Ok(0)
        });
    }
    let (arg, n) = match code {
        0x8004667e if input_len >= 4 => (input.cast_mut(), 0),
        0x4004667f if out_len >= 4 => (out, 4),
        0x8004667e | 0x4004667f => return fail(FAULT, -1),
        _ => return fail(UNSUPPORTED, -1),
    };
    if unsafe { ioctlsocket(id, code as i32, arg) } < 0 {
        return -1;
    }
    unsafe { done.write(n) };
    0
}

// The initiating thread may release its WSABUF array after submission.
// Only receive destinations, OVERLAPPED and address outputs remain borrowed.
const PENDING: usize = 0x103;
enum Action {
    Accept(usize, u32),
    // Keep the accepted prefix across partial stream writes. UDP still
    // submits the entire vector as a single datagram.
    Send(Option<SockAddrIn>, usize),
    Receive(*mut SockAddrIn, *mut i32),
}
pub(super) struct Transfer {
    id: usize,
    flags: i32,
    action: Action,
    descriptors: Vec<Buffer>,
    bytes: Vec<u8>,
    ov: *mut Overlapped,
    delivery: Delivery,
}
impl Transfer {
    pub(super) fn uses(&self, ov: *mut Overlapped) -> bool {
        self.ov == ov
    }
}
pub(super) enum Delivery {
    Event(Handle),
    Port(usize),
}

impl Delivery {
    pub(super) unsafe fn begin(socket: &Endpoint, ov: *mut Overlapped) -> Result<Self> {
        if let Some(port) = &socket.port {
            // Reserve before performing any network I/O. The kernel also
            // captures hEvent and handles low-bit suppression in this path.
            completion::call(
                deados_abi::COMPLETION_SOCKET_BEGIN,
                port.0,
                ov as u64,
                u64::from(socket.completion_modes),
            )?;
            Ok(Self::Port(port.0))
        } else {
            unsafe { event_for(ov).map(Self::Event) }
        }
    }

    pub(super) unsafe fn finish(&self, ov: *mut Overlapped, result: Result<i32>, inline: bool) {
        let bytes = result.unwrap_or(0) as u32;
        unsafe { self.publish(ov, result.err(), bytes, inline) };
    }

    unsafe fn publish(&self, ov: *mut Overlapped, error: Option<u32>, bytes: u32, inline: bool) {
        let status: u32 = match error {
            None => 0,
            Some(995) => 0xc0000120,
            Some(1236) => 0xc0000241,
            Some(10040) => 0x80000005,
            Some(_) => 0xc0000001,
        };
        // Finish the provider fields before publishing the status or
        // waking another thread. Never touch the request after publication.
        unsafe {
            (*ov).offset = 0;
            (*ov).offset_high = error.unwrap_or(0);
        }
        match *self {
            Self::Port(id) => {
                let op = if inline {
                    deados_abi::COMPLETION_SOCKET_INLINE
                } else {
                    deados_abi::COMPLETION_SOCKET_FINISH
                };
                let value = (u64::from(status) << 32) | u64::from(bytes);
                let _ = completion::call(op, id, ov as u64, value);
            }
            Self::Event(event) if !inline || error.is_none() => unsafe {
                (*ov).internal_high = bytes as usize;
                AtomicUsize::from_ptr(&raw mut (*ov).internal)
                    .store(status as usize, Ordering::Release);
                SetEvent(event);
            },
            _ => {}
        }
    }
}

impl Drop for Delivery {
    fn drop(&mut self) {
        if let Self::Event(event) = *self {
            unsafe { CloseHandle(event) };
        }
    }
}

pub(super) unsafe fn event_for(ov: *mut Overlapped) -> Result<Handle> {
    let event = unsafe { (*ov).event as usize } & !1;
    if event == 0 {
        return Err(UNSUPPORTED);
    }
    let mut copy = 0;
    if unsafe { DuplicateHandle(usize::MAX, event, usize::MAX, &mut copy, 0, 0, 2) } == 0 {
        return Err(6);
    }
    if unsafe { ResetEvent(copy) } == 0 {
        unsafe { CloseHandle(copy) };
        return Err(6);
    }
    Ok(copy)
}
impl Transfer {
    fn poll(&mut self, n: &mut Net) -> Result<i32> {
        if n.get(self.id).is_err() {
            return Err(995);
        }
        let len = self.bytes.len() as i32;
        match &mut self.action {
            Action::Accept(target, local) => unsafe {
                accept_into(n, self.id, *target, self.descriptors[0], *local)
            },
            Action::Send(target, sent) => {
                let remaining = &self.bytes[*sent..];
                let count = unsafe {
                    sendto_once(
                        n,
                        self.id,
                        remaining.as_ptr(),
                        remaining.len() as i32,
                        self.flags,
                        target.as_ref().map_or(ptr::null(), ptr::from_ref),
                        16,
                    )?
                };
                *sent += count as usize;
                if *sent < self.bytes.len() {
                    return Err(AGAIN);
                }
                Ok(len)
            }
            Action::Receive(from, size) => {
                let result = unsafe {
                    recvfrom_once(
                        n,
                        self.id,
                        self.bytes.as_mut_ptr(),
                        len,
                        self.flags,
                        *from,
                        *size,
                    )
                };
                let mut left = match result {
                    Ok(count) => &self.bytes[..count as usize],
                    Err(10040) => &self.bytes[..],
                    Err(e) => return Err(e),
                };
                for b in &self.descriptors {
                    let take = left.len().min(b.length as usize);
                    if take != 0 {
                        unsafe { ptr::copy_nonoverlapping(left.as_ptr(), b.data, take) };
                        left = &left[take..]
                    }
                    if left.is_empty() {
                        break;
                    }
                }
                result
            }
        }
    }
}
pub(super) fn cancel(net: &mut Net, socket: Option<usize>) {
    let closing_stream = socket
        .and_then(|id| net.get(id).ok())
        .is_some_and(|s| s.kind == TCP && !net.aliases.iter().any(|&(_, origin)| origin == s.id));
    net.transfers.retain(|t| {
        if socket.is_some_and(|id| {
            t.id != id && !matches!(t.action, Action::Accept(target, _) if target == id)
        }) {
            return true;
        }
        // On final close a partly consumed stream send reports the prefix
        // already accepted by the transport, even though the operation failed.
        if closing_stream
            && let Action::Send(_, sent) = t.action
            && sent != 0
        {
            unsafe { t.delivery.publish(t.ov, Some(1236), sent as u32, false) };
        } else {
            unsafe { t.delivery.finish(t.ov, Err(995), false) };
        }
        false
    });
}

// Socket aliases share the order of the underlying byte stream. A later
// send must not use newly available space before an earlier send does.
pub(super) fn queued_send(net: &Net, pending: &[Transfer], endpoint: usize) -> bool {
    pending.iter().any(|t| {
        matches!(t.action, Action::Send(..)) && net.get(t.id).is_ok_and(|s| s.id == endpoint)
    })
}

// Sending a packet can finish a receive, which can make a blocked send
// writable again. Every additional pass retires at least one request.
pub(super) fn progress(net: &mut Net) {
    while !net.transfers.is_empty() {
        let mut pending = core::mem::take(&mut net.transfers);
        let before = pending.len();
        let mut i = 0;
        while i < pending.len() {
            let (earlier, rest) = pending.split_at_mut(i);
            let t = &mut rest[0];
            if matches!(t.action, Action::Send(..))
                && net
                    .get(t.id)
                    .is_ok_and(|s| s.kind == TCP && queued_send(net, earlier, s.id))
            {
                i += 1;
                continue;
            }
            let result = t.poll(net);
            if result == Err(AGAIN) {
                i += 1;
                continue;
            }
            unsafe { t.delivery.finish(t.ov, result, false) };
            pending.remove(i);
        }
        net.transfers = pending;
        if before == net.transfers.len() {
            break;
        }
    }
}
unsafe fn submit(
    id: usize,
    list: *const Buffer,
    count: u32,
    done: *mut u32,
    flags: u32,
    ov: *mut Overlapped,
    action: Action,
) -> i32 {
    let result = locked(|net| unsafe {
        if net.users == 0 {
            return Err(NOT_STARTED);
        }
        net.get(id)?;
        if net.transfers.iter().any(|t| t.ov == ov) {
            return Err(INVALID);
        }
        let (bufs, len) = buffers(list, count)?;
        if net.transfers.len() >= 64 || len > 16 * 1024 * 1024 {
            return Err(10055);
        }
        net.transfers.try_reserve(1).map_err(|_| 10055u32)?;
        let mut bytes = Vec::new();
        let mut descriptors = Vec::new();
        bytes.try_reserve_exact(len).map_err(|_| 10055u32)?;
        match action {
            Action::Send(..) => {
                // Once the first bytes are accepted we need a worker to
                // finish the rest, even if the submitting thread goes idle.
                if len != 0 && net.get(id)?.stream.is_some() {
                    transport::monitor(net)?;
                }
                for b in bufs {
                    if b.length != 0 {
                        bytes.extend_from_slice(slice::from_raw_parts(b.data, b.length as usize))
                    }
                }
            }
            Action::Accept(target, _) => {
                if net
                    .transfers
                    .iter()
                    .any(|t| matches!(t.action, Action::Accept(id, _) if id == target))
                {
                    return Err(INVALID);
                }
                descriptors.try_reserve_exact(1).map_err(|_| 10055u32)?;
                descriptors.push(bufs[0]);
            }
            Action::Receive(..) => {
                descriptors
                    .try_reserve_exact(bufs.len())
                    .map_err(|_| 10055u32)?;
                descriptors.extend_from_slice(bufs);
                bytes.resize(len, 0)
            }
        }
        let mut t = Transfer {
            id,
            flags: flags as i32,
            action,
            descriptors,
            bytes,
            ov,
            delivery: Delivery::begin(net.get(id)?, ov)?,
        };
        match initial_result(t.poll(net)) {
            Err(AGAIN) => {
                if net.get(id).is_ok_and(|s| s.stream.is_some())
                    && let Err(e) = transport::monitor(net)
                {
                    t.delivery.finish(ov, Err(e), true);
                    return Err(e);
                }
                if matches!(t.delivery, Delivery::Event(_)) {
                    (*ov).internal = PENDING;
                    (*ov).internal_high = 0;
                }
                net.transfers.push(t);
                Err(997)
            }
            Err(e) => {
                t.delivery.finish(ov, Err(e), true);
                Err(e)
            }
            Ok(n) => {
                if !done.is_null() {
                    done.write(n as u32)
                }
                t.delivery.finish(ov, Ok(n), true);
                progress(net);
                Ok(0)
            }
        }
    });
    result.unwrap_or_else(|e| fail(e, -1))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAGetOverlappedResult(
    id: usize,
    ov: *mut Overlapped,
    bytes: *mut u32,
    wait: i32,
    flags: *mut u32,
) -> i32 {
    if ov.is_null() || bytes.is_null() || flags.is_null() {
        return fail(FAULT, 0);
    }
    if !call(false, |n| n.get(id).map(|_| true)) {
        return 0;
    }
    unsafe {
        let status = AtomicUsize::from_ptr(&raw mut (*ov).internal);
        if status.load(Ordering::Acquire) == PENDING && wait != 0 {
            let event = (*ov).event as usize & !1;
            if event == 0 {
                // There may be multiple transfers on a port-bound socket.
                // Do not dequeue a packet belonging to another waiter.
                while status.load(Ordering::Acquire) == PENDING {
                    Sleep(1);
                }
            } else if WaitForSingleObject(event, u32::MAX) != 0 {
                return 0;
            }
        }
        match status.load(Ordering::Acquire) {
            PENDING => fail(996, 0),
            0 => {
                bytes.write((*ov).internal_high as u32);
                flags.write((*ov).offset);
                1
            }
            _ => fail(
                if (*ov).offset_high == 0 {
                    INVALID
                } else {
                    (*ov).offset_high
                },
                0,
            ),
        }
    }
}

// AcceptEx and GetAcceptExSockaddrs share a private IPv4 address layout.
// The socket supplied by the caller keeps its identity and event registration.
unsafe fn accept_into(
    net: &mut Net,
    listener: usize,
    target: usize,
    data: Buffer,
    local: u32,
) -> Result<i32> {
    let socket = net.get(target)?;
    if socket.kind != TCP || socket.local.port != 0 || socket.remote.is_some() {
        return Err(INVALID);
    }
    let listen = net.get(listener)?;
    if listen.kind != TCP || listen.backlog == 0 {
        return Err(INVALID);
    }
    let (origin, remote) = net.accept_stream(listener, target, data.length != 0)?;
    unsafe {
        let addr = data.data.add(data.length as usize + 16);
        addr.cast::<SockAddrIn>().write_unaligned(origin);
        addr.add(local as usize)
            .cast::<SockAddrIn>()
            .write_unaligned(remote);
        if data.length == 0 {
            return Ok(0);
        }
        recvfrom_once(
            net,
            target,
            data.data,
            data.length as i32,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AcceptEx(
    listener: usize,
    target: usize,
    out: *mut u8,
    len: u32,
    local: u32,
    remote: u32,
    done: *mut u32,
    ov: *mut Overlapped,
) -> i32 {
    if out.is_null()
        || ov.is_null()
        || local < 32
        || remote < 32
        || u64::from(len) + u64::from(local) + u64::from(remote) > isize::MAX as u64
    {
        return fail(FAULT, 0);
    }
    let buf = Buffer {
        length: len,
        data: out,
    };
    i32::from(
        unsafe {
            submit(
                listener,
                &buf,
                1,
                done,
                0,
                ov,
                Action::Accept(target, local),
            )
        } == 0,
    )
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAcceptExSockaddrs(
    out: *mut u8,
    len: u32,
    local: u32,
    remote: u32,
    a: *mut *mut SockAddrIn,
    an: *mut i32,
    b: *mut *mut SockAddrIn,
    bn: *mut i32,
) {
    if out.is_null()
        || local < 32
        || remote < 32
        || a.is_null()
        || b.is_null()
        || an.is_null()
        || bn.is_null()
        || u64::from(len) + u64::from(local) + u64::from(remote) > isize::MAX as u64
    {
        return;
    }
    unsafe {
        let first = out.add(len as usize + 16);
        a.write(first.cast());
        b.write(first.add(local as usize).cast());
        an.write(16);
        bn.write(16);
    }
}

#[repr(C)]
pub struct Message {
    name: *const SockAddrIn,
    name_len: i32,
    buffers: *const Buffer,
    count: u32,
    control: Buffer,
    flags: u32,
}
const _: () = {
    assert!(size_of::<Message>() == 7 * size_of::<usize>());
    assert!(core::mem::offset_of!(Message, control) == 4 * size_of::<usize>());
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSASendMsg(
    id: usize,
    msg: *const Message,
    flags: u32,
    done: *mut u32,
    ov: *mut c_void,
    cb: *const c_void,
) -> i32 {
    if msg.is_null() {
        return fail(FAULT, -1);
    }
    let m = unsafe { &*msg };
    if m.control.length != 0 {
        return fail(UNSUPPORTED, -1);
    }
    unsafe {
        WSASendTo(
            id, m.buffers, m.count, done, flags, m.name, m.name_len, ov, cb,
        )
    }
}

// The local stack has no installable provider catalog.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSCGetProviderInfo(
    _: *const u8,
    _: i32,
    _: *mut u8,
    _: *mut usize,
    _: u32,
    error: *mut i32,
) -> i32 {
    if error.is_null() {
        return fail(FAULT, -1);
    }
    unsafe { error.write(UNSUPPORTED as i32) };
    -1
}
