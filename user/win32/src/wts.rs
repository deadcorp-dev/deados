//! Snapshot of the local console session. There is no remote desktop
//! service to deliver WM_WTSSESSION_CHANGE notifications.
use crate::{Handle, SetLastError, process_images::WTSGetActiveConsoleSessionId};
use core::{ffi::c_void, ptr};

fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WTSQuerySessionInformationW(
    server: Handle,
    session: u32,
    class: u32,
    out: *mut *mut c_void,
    bytes: *mut u32,
) -> i32 {
    if out.is_null() || bytes.is_null() {
        return fail(87);
    }
    unsafe {
        out.write(ptr::null_mut());
        bytes.write(0);
    }
    if server != 0 {
        return fail(50);
    }
    let id = WTSGetActiveConsoleSessionId();
    if session != u32::MAX && session != id {
        return fail(7022);
    }
    let (value, size) = match class {
        4 => (id, 4), // WTSSessionId
        8 => (0, 4),  // WTSConnectState, WTSActive
        16 => (0, 2), // WTSClientProtocolType, local console
        _ => return fail(50),
    };
    unsafe {
        let p = crate::HeapAlloc(crate::GetProcessHeap(), 0, size);
        if p.is_null() {
            return fail(8);
        }
        ptr::copy_nonoverlapping(value.to_le_bytes().as_ptr(), p.cast(), size);
        out.write(p.cast());
        bytes.write(size as u32);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WTSFreeMemory(p: *mut c_void) {
    if !p.is_null() {
        unsafe {
            crate::HeapFree(crate::GetProcessHeap(), 0, p);
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WTSRegisterSessionNotification(h: Handle, flags: u32) -> i32 {
    if flags > 1 {
        return fail(87);
    }
    if unsafe { crate::geometry::IsWindow(h) } == 0 {
        return fail(1400);
    }
    // No TermSrvReadyEvent or RPC binding on this single-session desktop.
    fail(1702)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WTSUnRegisterSessionNotification(h: Handle) -> i32 {
    if unsafe { crate::geometry::IsWindow(h) } == 0 {
        return fail(1400);
    }
    fail(1702)
}
