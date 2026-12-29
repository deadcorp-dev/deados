//! Network event state is serialized by the same lock as the socket queues.
//! Enumeration consumes a record. The corresponding socket operation rearms
//! a level event, independently of whether that record was enumerated.
use super::*;

pub(super) const READ: u32 = 1;
pub(super) const WRITE: u32 = 2;
// A caller can include FD_OOB in a combined mask. Neither transport
// currently produces urgent data, so it never becomes ready.
const OOB: u32 = 4;
pub(super) const ACCEPT: u32 = 8;
pub(super) const CONNECT: u32 = 16;
pub(super) const CLOSE: u32 = 32;

#[derive(Default)]
pub(super) struct Selection {
    event: Handle,
    window: Option<(Handle, u32, usize)>,
    mask: u32,
    armed: u32,
    pending: u32,
    errors: [i32; 10],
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
            window: None,
            mask,
            armed: mask,
            pending: 0,
            errors: [0; 10],
        })
    }
    pub(super) fn notify(&mut self, ready: u32) {
        let enabled = self.armed & ready;
        if enabled != 0 {
            if let Some((window, message, socket)) = self.window {
                // Async selection posts one message per event. The high
                // word carries this event's error, not the last socket error.
                let mut bits = enabled;
                while bits != 0 {
                    let i = bits.trailing_zeros() as usize;
                    let bit = 1u32 << i;
                    let value = bit | (self.errors[i] as u32) << 16;
                    if unsafe { PostMessageW(window, message, socket, value as isize) } != 0 {
                        self.armed &= !bit;
                        self.errors[i] = 0;
                    }
                    bits &= !bit;
                }
                return;
            }
            self.pending |= enabled;
            self.armed &= !enabled;
            unsafe { SetEvent(self.event) };
        }
    }
    pub(super) fn failure(&mut self, bit: u32, error: u32) {
        if self.armed & bit != 0 {
            self.errors[bit.trailing_zeros() as usize] = error as i32;
            self.notify(bit);
        }
    }
    pub(super) fn rearm(&mut self, bits: u32) {
        self.armed |= self.mask & bits;
    }
    pub(super) fn selected(&self) -> bool {
        self.mask != 0
    }
    pub(super) fn inherited(&self, child: usize) -> Result<Self> {
        if let Some((window, message, _)) = self.window {
            return Ok(Self {
                window: Some((window, message, child)),
                mask: self.mask,
                armed: self.mask,
                ..Self::default()
            });
        }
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
    select_notifications(id, event, mask, None)
}

fn select_notifications(id: usize, event: Handle, mask: u32, target: Option<(Handle, u32)>) -> i32 {
    call(-1, |net| {
        let socket = net.get(id)?;
        if mask & !(READ | WRITE | OOB | ACCEPT | CONNECT | CLOSE) != 0 {
            return Err(UNSUPPORTED);
        }
        let writable = socket.writable();
        let selection = if let Some((window, message)) = target.filter(|_| mask != 0) {
            let mut pid = 0;
            if unsafe { GetWindowThreadProcessId(window, &mut pid) } == 0
                || pid != unsafe { GetCurrentProcessId() }
            {
                return Err(INVALID);
            }
            Selection {
                window: Some((window, message, id)),
                mask,
                armed: mask,
                ..Selection::default()
            }
        } else {
            Selection::new(event, mask)?
        };
        if socket.stream.is_some() && mask != 0 {
            transport::monitor(net)?;
        }
        let s = net.get_mut(id)?;
        s.selection = selection;
        s.nonblock = true;
        if writable {
            s.selection.notify(WRITE);
        }
        if let Some(stream) = s.stream {
            s.refresh(stream)
        } else {
            s.notify_read()
        }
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
                errors: core::mem::take(&mut s.selection.errors),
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAAsyncSelect(
    id: usize,
    window: Handle,
    message: u32,
    mask: u32,
) -> i32 {
    select_notifications(id, 0, mask, Some((window, message)))
}
