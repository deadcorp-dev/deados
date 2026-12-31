//! Out-of-context accessibility events. The kernel session owns the hooks
//! and undelivered events; message retrieval runs their callbacks.
use crate::{Handle, SetLastError, native};
use deados_abi as abi;

type Callback = unsafe extern "system" fn(Handle, u32, Handle, i32, i32, u32, u32);
const SKIP_OWN: u32 = 3;
const IN_CONTEXT: u32 = 4;
const KNOWN_FLAGS: u32 = 0xf;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWinEventHook(
    first: u32,
    last: u32,
    module: Handle,
    callback: Option<Callback>,
    process: u32,
    thread: u32,
    flags: u32,
) -> Handle {
    let error = |code| {
        unsafe { SetLastError(code) };
        0
    };
    let Some(callback) = callback else {
        return error(1427);
    };
    if flags & !KNOWN_FLAGS != 0 {
        return error(1004);
    }
    if first > last {
        return error(1426);
    }
    if flags & IN_CONTEXT != 0 && module == 0 {
        return error(1428);
    }
    // Loading a hook DLL into other processes is not implemented.
    if flags & !SKIP_OWN != 0 {
        return error(50);
    }
    let request = abi::WinEventHook {
        first,
        last,
        process,
        thread,
        callback: callback as usize as u64,
        flags,
        reserved: 0,
    };
    match native(abi::WIN_EVENT, abi::WIN_EVENT_HOOK, (&raw const request) as u64, 0) {
        u64::MAX => error(50),
        code if code < u64::from(abi::WIN_EVENT_HANDLES) => error(code as u32),
        hook => hook as Handle,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnhookWinEvent(hook: Handle) -> i32 {
    if native(abi::WIN_EVENT, abi::WIN_EVENT_UNHOOK, hook as u64, 0) == 1 {
        return 1;
    }
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWinEventHookInstalled(code: u32) -> i32 {
    i32::from(native(abi::WIN_EVENT, abi::WIN_EVENT_INSTALLED, code.into(), 0) == 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NotifyWinEvent(code: u32, window: Handle, object: i32, child: i32) {
    // Windows discards a notification without an existing window.
    if window == 0 || window != crate::update::DESKTOP && unsafe { crate::IsWindow(window) } == 0 {
        return;
    }
    native(
        abi::WIN_EVENT,
        abi::WIN_EVENT_NOTIFY,
        u64::from(window as u32) | u64::from(code) << 32,
        u64::from(object as u32) | u64::from(child as u32) << 32,
    );
}
/// Run a retrieved callback on the observing thread. It can retrieve
/// messages, change hooks or raise further events.
pub(crate) unsafe fn deliver(packet: &abi::Message) {
    let callback: Callback = unsafe { core::mem::transmute(packet.wparam as usize) };
    unsafe {
        callback(
            packet.point.x as u32 as Handle,
            packet.message,
            packet.window as Handle,
            packet.lparam as i32,
            (packet.lparam >> 32) as i32,
            packet.point.y as u32,
            packet.time,
        );
    }
}
