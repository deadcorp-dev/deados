//! Adapter and loopback TCP streams. Endpoint aliases share a token.
use super::*;
use deados_abi as abi;

#[derive(Clone, Copy)]
pub(super) struct Stream(u32, u64);

fn pack(addr: SockAddrIn) -> u64 {
    u64::from(addr.ip) | (u64::from(u16::from_be(addr.port)) << 32)
}
fn unpack(a: u64) -> SockAddrIn {
    SockAddrIn {
        family: 2,
        ip: a as u32,
        port: ((a >> 32) as u16).to_be(),
        ..Default::default()
    }
}

impl Stream {
    pub fn call(self, operation: u64, a: u64, b: u64) -> Result<u64> {
        let value = unsafe {
            crate::arch::service(abi::TCP_SERVICE, &[operation | self.1, self.0.into(), a, b])
        };
        if value & abi::TCP_ERROR != 0 {
            Err(value as u32)
        } else {
            Ok(value)
        }
    }

    pub fn open(
        addr: SockAddrIn,
        binding: Option<Self>,
        keepalive: KeepAlive,
        nodelay: bool,
    ) -> Result<(Self, SockAddrIn)> {
        let mut random = [0; 8];
        if !crate::random::fill(&mut random) {
            return Err(10050);
        }
        let nonce = u64::from_ne_bytes(random);
        let stream = Self(nonce as u32, 0);
        // Keep all 32 bits of the initial sequence number in the low half.
        let token = binding.map_or(0, |s| u64::from(s.0));
        let local = stream.call(abi::TCP_OPEN, pack(addr), (nonce >> 32) | (token << 32))?;
        let options = || {
            if keepalive.enabled {
                stream.set_keepalive(keepalive)?;
            }
            if nodelay { stream.set_nodelay(true) } else { Ok(()) }
        };
        if let Err(error) = options() {
            stream.close();
            return Err(error);
        }
        Ok((stream, unpack(local)))
    }

    pub fn bind(addr: SockAddrIn, limit: i32) -> Result<(Self, SockAddrIn)> {
        let token = Self(0, abi::TCP_LOOPBACK).call(abi::TCP_OPEN, pack(addr), limit as u64)?;
        let stream = Self(token as u32, abi::TCP_LOOPBACK);
        match stream.call(abi::TCP_NAME, 0, 0) {
            Ok(a) => Ok((stream, unpack(a))),
            Err(e) => {
                stream.close();
                Err(e)
            }
        }
    }

    pub fn connect(self, addr: SockAddrIn) -> Result<()> {
        self.call(abi::TCP_CONNECT, pack(addr), 0).map(|_| ())
    }

    fn accept(self, wait_data: bool) -> Result<(Self, SockAddrIn, SockAddrIn)> {
        let child = Self(
            self.call(abi::TCP_ACCEPT, u64::from(wait_data), 0)? as u32,
            abi::TCP_LOOPBACK,
        );
        let names = child.call(abi::TCP_NAME, 0, 0).and_then(|a| {
            child
                .call(abi::TCP_PEER, 0, 0)
                .map(|b| (child, unpack(a), unpack(b)))
        });
        if names.is_err() {
            child.close()
        }
        names
    }

    pub fn set_keepalive(self, value: KeepAlive) -> Result<()> {
        // Loopback peers share a kernel queue. Close and process teardown
        // signal peer loss directly, with no network path to probe.
        if self.1 != abi::TCP_LOOPBACK {
            let timing = u64::from(value.idle_ms) | (u64::from(value.interval_ms) << 32);
            self.call(abi::TCP_KEEPALIVE, if value.enabled { 2 } else { 0 }, timing)?;
        }
        Ok(())
    }

    pub fn set_nodelay(self, on: bool) -> Result<()> {
        // Loopback queues every send at once.
        if self.1 != abi::TCP_LOOPBACK {
            self.call(abi::TCP_NODELAY, u64::from(on), 0)?;
        }
        Ok(())
    }

    pub fn set_limit(self, size: i32) -> Result<()> {
        if self.1 == abi::TCP_LOOPBACK {
            self.call(abi::TCP_RECV_LIMIT, size as u64, 0)?;
        }
        Ok(())
    }

    pub fn status(self) -> Result<u64> {
        self.call(abi::TCP_STATUS, 0, 0)
    }

    pub fn close(self) {
        let _ = self.call(abi::TCP_CLOSE, 0, 0);
    }
}

impl Endpoint {
    pub(super) fn readable(&self) -> bool {
        if let Some(stream) = self.stream {
            return match stream.status() {
                Ok(value) => value as u32 != 0 || value & abi::TCP_EOF != 0,
                Err(error) => error != AGAIN,
            };
        }
        self.eof || !self.queue.is_empty()
    }
}

// An application may wait on the event through an ordinary Win32 wait,
// without issuing another Winsock call. A single process worker therefore
// services stream events and pending I/O independently of socket callers.
// The socket lock protects both the worker handover and endpoint lifetime.
pub(super) fn monitor(net: &mut Net) -> Result<()> {
    if net.monitoring {
        return Ok(());
    }
    let thread = unsafe {
        CreateThread(
            ptr::null(),
            0,
            Some(pump),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
        )
    };
    if thread == 0 {
        return Err(10055);
    }
    unsafe {
        CloseHandle(thread);
    }
    net.monitoring = true;
    Ok(())
}

unsafe extern "system" fn pump(_: *mut c_void) -> u32 {
    while locked(|net| {
        let mut active = false;
        let pending = !net.transfers.is_empty();
        for s in &mut net.sockets {
            if let Some(stream) = s.stream
                && (s.selection.selected() || s.connecting || pending)
            {
                active = true;
                s.refresh(stream);
            }
        }
        extended::progress(net);
        net.monitoring = active;
        active
    }) {
        unsafe { Sleep(10) };
    }
    0
}

impl Endpoint {
    pub(super) fn refresh(&mut self, stream: Stream) {
        let status = match stream.status() {
            Err(AGAIN) => return,
            Err(error) => {
                if self.connecting {
                    self.connecting = false;
                    self.socket_error = error;
                    self.selection.failure(events::CONNECT, error);
                    self.rollback_connect(stream);
                } else if !self.eof {
                    self.eof = true;
                    self.socket_error = error;
                    self.selection.failure(events::CLOSE, error);
                } else {
                    return;
                }
                signal();
                return;
            }
            Ok(status) => status,
        };
        if self.backlog != 0 {
            if status != 0 {
                self.selection.notify(events::ACCEPT)
            }
            return;
        }
        if self.connecting {
            self.connecting = false;
            self.selection.notify(events::CONNECT);
            signal();
        }
        if status & abi::TCP_WRITABLE != 0 && self.stopped & 2 == 0 {
            self.selection.notify(events::WRITE);
        }
        if status as u32 != 0 {
            self.selection.notify(events::READ);
        } else if status & abi::TCP_EOF != 0 {
            self.eof = true;
            self.selection.notify(events::CLOSE);
        }
    }
}

impl Net {
    // All fallible allocation and caller-buffer checks precede dequeue.
    // AcceptEx leaves the first connection pending until initial data or FIN.
    pub(super) fn accept_stream(
        &mut self,
        listener: usize,
        target: usize,
        wait_data: bool,
    ) -> Result<(SockAddrIn, SockAddrIn)> {
        let l = self.get(listener)?;
        if l.backlog == 0 {
            return Err(INVALID);
        }
        let source = l.stream.ok_or(INVALID)?;
        let nonblock = l.nonblock;
        let size = l.recv_size;
        let send_size = l.send_size;
        let keepalive = l.keepalive;
        let (stream, local, remote) = source.accept(wait_data)?;
        let l = self.get_mut(listener)?;
        l.selection.rearm(events::ACCEPT);
        if l.readable() {
            l.selection.notify(events::ACCEPT)
        }
        let s = self.get_mut(target)?;
        s.stream = Some(stream);
        s.local = local;
        s.remote = Some(remote);
        s.nonblock = nonblock || s.selection.selected();
        s.recv_size = size;
        s.send_size = send_size;
        s.keepalive = keepalive;
        s.refresh(stream);
        Ok((local, remote))
    }
}
