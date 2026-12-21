//! SIO_GET_EXTENSION_FUNCTION_POINTER. The GUIDs are from MSWSock.h.
//! Only the built-in IPv4 provider is installed.
use super::*;
use core::sync::atomic::{AtomicUsize, Ordering};
use deados_bindings::kernel32::Overlapped;

pub(super) unsafe fn lookup(
    id: usize,
    input: *const u32,
    input_len: u32,
    out: *mut u32,
    out_len: u32,
    done: *mut u32,
) -> i32 {
    call(-1, |net| {
        net.get(id)?;
        if input.is_null() || input_len < 16 || out.is_null() || out_len < size_of::<usize>() as u32
        {
            return Err(FAULT);
        }
        let guid = unsafe { input.cast::<[u32; 4]>().read_unaligned() };
        let function = match guid {
            [0xb5367df1, 0x11cfcbac, 0x8000ca95, 0x92a1485f] => extended::AcceptEx as *const (),
            [0xb5367df2, 0x11cfcbac, 0x8000ca95, 0x92a1485f] => {
                extended::GetAcceptExSockaddrs as *const ()
            }
            [0x25a207b9, 0x4660ddf3, 0xe576e98e, 0x3e06748c] => connect_ex as *const (),
            [0x7fda2e11, 0x436f8630, 0x36f531a0, 0x57c1eea6] => disconnect_ex as *const (),
            _ => return Err(INVALID),
        };
        unsafe {
            out.cast::<*const ()>().write_unaligned(function);
            done.write(size_of::<usize>() as u32);
        }
        Ok(0)
    })
}

// Loopback connects complete in the kernel call. Retain the event until
// completion and never publish success on a failed connection.
unsafe fn complete(ov: *mut Overlapped, operation: impl FnOnce() -> Result<()>) -> Result<i32> {
    if ov.is_null() {
        return operation().map(|()| 1);
    }
    let event = unsafe { extended::event_for(ov)? };
    let result = operation();
    unsafe {
        if result.is_ok() {
            (*ov).internal_high = 0;
            (*ov).offset = 0;
            (*ov).offset_high = 0;
            AtomicUsize::from_ptr(&raw mut (*ov).internal).store(0, Ordering::Release);
            SetEvent(event);
        }
        CloseHandle(event);
    }
    result.map(|()| 1)
}

unsafe extern "system" fn connect_ex(
    id: usize,
    address_ptr: *const SockAddrIn,
    length: i32,
    data: *const u8,
    bytes: u32,
    sent: *mut u32,
    ov: *mut Overlapped,
) -> i32 {
    call(0, |net| {
        let s = net.get(id)?;
        if s.kind != TCP || !data.is_null() && bytes != 0 {
            return Err(UNSUPPORTED);
        }
        if s.local.port == 0 || s.backlog != 0 {
            return Err(INVALID);
        }
        if s.remote.is_some() {
            return Err(10056);
        }
        if ov.is_null() {
            return Err(FAULT);
        }
        if net.transfers.iter().any(|t| t.uses(ov)) {
            return Err(INVALID);
        }
        let peer = unsafe { address(address_ptr, length)? };
        if peer.ip as u8 != 127 {
            return Err(UNSUPPORTED);
        }
        let stream = s.stream.ok_or(INVALID)?;
        if s.selection.selected() {
            transport::monitor(net)?;
        }
        let source = net.source(id)?;
        let s = net.get_mut(id)?;
        unsafe {
            complete(ov, || {
                stream.connect(peer)?;
                s.needs_context = true;
                s.socket_error = 0;
                s.local = source;
                s.remote = Some(peer);
                s.selection.notify(events::CONNECT | events::WRITE);
                if !data.is_null() && !sent.is_null() {
                    sent.write(0);
                }
                signal();
                Ok(())
            })
        }
    })
}

unsafe extern "system" fn disconnect_ex(
    id: usize,
    ov: *mut Overlapped,
    flags: u32,
    reserved: u32,
) -> i32 {
    call(0, |net| {
        let s = net.get(id)?;
        if reserved != 0 || flags & !2 != 0 || net.transfers.iter().any(|t| t.uses(ov)) {
            return Err(INVALID);
        }
        if flags != 0 || s.kind != TCP {
            return Err(UNSUPPORTED);
        }
        let peer = s.remote.ok_or(NOT_CONNECTED)?;
        if peer.ip as u8 != 127 || s.connecting {
            return Err(UNSUPPORTED);
        }
        let stream = s.stream.ok_or(NOT_CONNECTED)?;
        let s = net.get_mut(id)?;
        unsafe {
            complete(ov, || {
                stream.call(deados_abi::TCP_SHUTDOWN, 0, 0)?;
                stream.close();
                s.stream = None;
                s.remote = None;
                s.needs_context = false;
                s.stopped = 3;
                s.eof = true;
                signal();
                Ok(())
            })
        }
    })
}
