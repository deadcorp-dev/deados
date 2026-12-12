//! Public USER message filtering and dispatcher-backed input waits.
use crate::*;
pub(super) fn thread() -> u32 {
    native(abi::GUI_THREAD, 0, 0, 0) as u32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PeekMessageW(
    message: *mut Message,
    window: Handle,
    first: u32,
    last: u32,
    flags: u32,
) -> i32 {
    unsafe { retrieve(message, window, first, last, Some(flags)).max(0) }
}

pub(super) unsafe fn retrieve(
    message: *mut Message,
    window: Handle,
    first: u32,
    last: u32,
    peek: Option<u32>,
) -> i32 {
    if message.is_null() {
        unsafe { SetLastError(998) };
        return -1;
    }
    if window != 0 && window != usize::MAX && unsafe { IsWindow(window) } == 0 {
        unsafe { SetLastError(1400) };
        return -1;
    }
    let filter = abi::MessageFilter {
        window: window as u32,
        first,
        last,
        flags: peek.unwrap_or(1),
    };
    let op = if peek.is_some() {
        abi::PEEK_MESSAGE
    } else {
        abi::RECEIVE
    };
    loop {
        let mut packet = abi::Message::default();
        let status = native(
            op,
            (&raw mut packet) as u64,
            message as u64,
            (&raw const filter) as u64,
        ) as i32;
        if status < 0 {
            unsafe { SetLastError(998) };
            return -1;
        }
        if peek.is_some() && status == 0 {
            return 0;
        }
        if packet.padding == abi::ASYNC_SHOW {
            unsafe {
                ShowWindow(packet.window as Handle, packet.wparam as i32);
            }
            continue;
        }
        unsafe {
            publish_message(message, packet);
            hooks::retrieved(message, filter.flags & 1 != 0);
        }
        return status;
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PostThreadMessageW(
    thread: u32,
    message: u32,
    wp: usize,
    lp: isize,
) -> i32 {
    if thread != self::thread() {
        unsafe { SetLastError(1444) };
        return 0;
    }
    unsafe { PostMessageW(0, message, wp, lp) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MsgWaitForMultipleObjectsEx(
    count: u32,
    handles: *const Handle,
    timeout: u32,
    mask: u32,
    flags: u32,
) -> u32 {
    if count as usize >= abi::MAX_WAIT_OBJECTS || flags & !7 != 0 || mask & !0xffff != 0 {
        unsafe { SetLastError(87) };
        return u32::MAX;
    }
    if unsafe { GetCurrentThreadId() } != thread() {
        unsafe { SetLastError(50) };
        return u32::MAX;
    }
    let mut options = abi::WAIT_MESSAGES | (u64::from(mask) << 16);
    if flags & 1 != 0 {
        options |= abi::WAIT_ALL;
    }
    if flags & 2 != 0 {
        options |= abi::WAIT_ALERTABLE;
    }
    if flags & 4 != 0 {
        options |= abi::WAIT_INPUT_AVAILABLE;
    }
    unsafe { synchronization::wait_many(count, handles, timeout, options) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShowWindowAsync(window: Handle, show: i32) -> i32 {
    if window == 0 || unsafe { window_record(window) }.is_none() {
        unsafe { SetLastError(1400) };
        return 0;
    }
    if !matches!(show, 0..=7 | 9) {
        unsafe { SetLastError(50) };
        return 0;
    }
    let packet = abi::Message {
        window: window as u64,
        padding: abi::ASYNC_SHOW,
        wparam: show as u64,
        ..Default::default()
    };
    if native(abi::POST, (&raw const packet) as u64, 0, 0) != 1 {
        unsafe { SetLastError(1816) };
        return 0;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetActiveWindow(window: Handle) -> Handle {
    let previous = unsafe { GetActiveWindow() };
    if window == 0
        || unsafe { GetWindowThreadProcessId(window, core::ptr::null_mut()) }
            != unsafe { GetCurrentThreadId() }
    {
        unsafe { SetLastError(1400) };
        return 0;
    }
    if unsafe { SetForegroundWindow(window) } == 0 {
        unsafe { SetLastError(5) };
        return 0;
    }
    previous
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BringWindowToTop(window: Handle) -> i32 {
    let root = unsafe { GetAncestor(window, 2) };
    if root == 0 {
        return 0;
    }
    if root != window && native(abi::RAISE_CHILD, window as u64, 0, 0) != 1 {
        unsafe { SetLastError(1400) };
        return 0;
    }
    unsafe { SetForegroundWindow(root) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowDC(window: Handle) -> Handle {
    unsafe { GetDCEx(window, 0, 1) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDCEx(window: Handle, region: Handle, flags: u32) -> Handle {
    if window == 0 || region != 0 || flags & !3 != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let result = native(abi::GET_DC, window as u64, u64::from(flags & 1), 0);
    if result == u64::MAX || result == 0 {
        unsafe { SetLastError(1400) };
        return 0;
    }
    result as Handle
}
