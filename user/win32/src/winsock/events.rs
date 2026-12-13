//! Network event state is serialized by the same lock as the socket queues.
//! Enumeration consumes a record. The corresponding socket operation rearms
//! a level event, independently of whether that record was enumerated.
use super::*;

pub(super) const READ: u32 = 1;
pub(super) const WRITE: u32 = 2;
pub(super) const ACCEPT: u32 = 8;
pub(super) const CONNECT: u32 = 16;
pub(super) const CLOSE: u32 = 32;

#[derive(Default)]
pub(super) struct Selection {
    event: Handle,
    mask: u32,
    armed: u32,
    pending: u32,
}

impl Drop for Selection {
    fn drop(&mut self) {
        if self.event != 0 {
            unsafe { CloseHandle(self.event) };
        }
    }
}

impl Selection {
    pub(super) fn new(event: Handle, mask: u32) -> Result<Self> {
        let mut copy = 0;
        if mask != 0
            && unsafe { DuplicateHandle(usize::MAX, event, usize::MAX, &mut copy, 0, 0, 2) } == 0
        {
            return Err(unsafe { GetLastError() });
        }
        Ok(Self {
            event: copy,
            mask,
            armed: mask,
            pending: 0,
        })
    }
    pub(super) fn notify(&mut self, ready: u32) {
        let enabled = self.armed & ready;
        if enabled != 0 {
            self.pending |= enabled;
            self.armed &= !enabled;
            unsafe { SetEvent(self.event) };
        }
    }
    pub(super) fn rearm(&mut self, bits: u32) {
        self.armed |= self.mask & bits;
    }
    pub(super) fn selected(&self) -> bool {
        self.mask != 0
    }
    pub(super) fn inherited(&self) -> Result<Self> {
        Self::new(self.event, self.mask)
    }
}

impl Endpoint {
    pub(super) fn notify_read(&mut self) {
        self.selection.notify(if !self.queue.is_empty() {
            READ
        } else if self.eof {
            CLOSE
        } else {
            0
        });
    }
}

#[repr(C)]
pub struct NetworkEvents {
    bits: u32,
    errors: [i32; 10],
}
const _: () = assert!(size_of::<NetworkEvents>() == 44);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAEventSelect(id: usize, event: Handle, mask: u32) -> i32 {
    call(-1, |net| {
        let socket = net.get(id)?;
        if mask & !(READ | WRITE | ACCEPT | CONNECT | CLOSE) != 0 {
            return Err(UNSUPPORTED);
        }
        let writable = socket.writable(net);
        let selection = Selection::new(event, mask)?;
        let s = net.get_mut(id)?;
        s.selection = selection;
        s.nonblock = true;
        if writable {
            s.selection.notify(WRITE);
        }
        if !s.pending.is_empty() {
            s.selection.notify(ACCEPT);
        }
        s.notify_read();
        Ok(0)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAEnumNetworkEvents(
    id: usize,
    event: Handle,
    out: *mut NetworkEvents,
) -> i32 {
    call(-1, |net| {
        let s = net.get_mut(id)?;
        if out.is_null() {
            return Err(FAULT);
        }
        if event != 0 && unsafe { ResetEvent(event) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        unsafe {
            out.write(NetworkEvents {
                bits: core::mem::take(&mut s.selection.pending),
                errors: [0; 10],
            })
        };
        Ok(0)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSACreateEvent() -> Handle {
    unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSACloseEvent(h: Handle) -> i32 {
    unsafe { CloseHandle(h) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSASetEvent(h: Handle) -> i32 {
    unsafe { SetEvent(h) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAResetEvent(h: Handle) -> i32 {
    unsafe { ResetEvent(h) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAWaitForMultipleEvents(
    n: u32,
    h: *const Handle,
    all: i32,
    ms: u32,
    alert: i32,
) -> u32 {
    unsafe { WaitForMultipleObjectsEx(n, h, all, ms, alert) }
}
