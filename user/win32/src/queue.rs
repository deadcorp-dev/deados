//! Public USER message filtering and dispatcher-backed input waits.
use crate::*;
use core::sync::atomic::{AtomicU32, Ordering};

// Local tables belong to the GUI thread. Querying from another thread
// must not borrow a menu, cursor, icon or region while it is being edited.
pub(crate) static LOCAL_USER: AtomicU32 = AtomicU32::new(0);
pub(crate) static LOCAL_REGION: AtomicU32 = AtomicU32::new(0);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetGuiResources(process: Handle, flags: u32) -> u32 {
    if flags > 1 || process == Handle::MAX - 1 {
        unsafe { SetLastError(if matches!(flags, 0..=2 | 4) { 50 } else { 87 }) };
        return 0;
    }
    if process != Handle::MAX {
        let pid = unsafe { process_images::GetProcessId(process) };
        if pid == 0 {
            return 0;
        }
        if pid != unsafe { GetCurrentProcessId() } {
            unsafe { SetLastError(50) };
            return 0;
        }
    }
    let Ok(count) = u32::try_from(native(abi::GUI_RESOURCES, flags.into(), 0, 0)) else {
        unsafe { SetLastError(50) };
        return 0;
    };
    if flags == 1 {
        count + LOCAL_USER.load(Ordering::Relaxed)
    } else {
        let Some(local) = bitmap::resource_count() else { return 0 };
        count + local + LOCAL_REGION.load(Ordering::Relaxed)
    }
}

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
        if packet.padding == abi::WIN_EVENT_PACKET {
            unsafe { winevent::deliver(&packet) };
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
    if thread != unsafe { GetCurrentThreadId() } {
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
    if window == update::DESKTOP && region == 0 && flags & !3 == 0 {
        return unsafe { GetDC(window) };
    }
    if window == 0 || region != 0 || flags & !3 != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let result = native(abi::GET_DC, window as u64, u64::from(if flags & 1 != 0 { 1 } else { flags & 2 }), 0);
    if result == u64::MAX || result == 0 {
        unsafe { SetLastError(1400) };
        return 0;
    }
    result as Handle
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetMessageTime() -> i32 {
    native(abi::LAST_MESSAGE, 0, 0, 0) as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetMessageExtraInfo() -> isize {
    // The legacy keyboard and mouse drivers supply no extra message data.
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetDoubleClickTime() -> u32 {
    abi::DOUBLE_CLICK_MS
}

#[repr(C)]
pub struct LastInputInfo {
    size: u32,
    time: u32,
}
const _: () = {
    assert!(size_of::<LastInputInfo>() == 8);
    assert!(core::mem::offset_of!(LastInputInfo, time) == 4);
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLastInputInfo(out: *mut LastInputInfo) -> i32 {
    if out.is_null() || unsafe { (*out).size } != 8 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let time = native(abi::LAST_INPUT_TIME, 0, 0, 0);
    if time == u64::MAX {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { (*out).time = time as u32 };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetQueueStatus(mask: u32) -> u32 {
    if mask & !0x5dff != 0 {
        unsafe { SetLastError(1004) };
        return 0;
    }
    let status = native(abi::QUEUE_STATUS, u64::from(mask), 0, 0);
    if status == u64::MAX {
        unsafe { SetLastError(50) };
        return 0;
    }
    status as u32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MsgWaitForMultipleObjects(
    count: u32,
    handles: *const Handle,
    all: i32,
    timeout: u32,
    mask: u32,
) -> u32 {
    unsafe { MsgWaitForMultipleObjectsEx(count, handles, timeout, mask, u32::from(all != 0)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PostThreadMessageA(
    thread: u32,
    message: u32,
    wp: usize,
    lp: isize,
) -> i32 {
    unsafe { PostThreadMessageW(thread, message, wp, lp) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsGUIThread(convert: i32) -> i32 {
    if unsafe { GetCurrentThreadId() } == thread() {
        1
    } else if convert != 0 {
        // Only the existing desktop queue is available for this process.
        8 // ERROR_NOT_ENOUGH_MEMORY
    } else {
        0
    }
}

#[repr(C)]
pub struct GuiThreadInfo {
    size: u32,
    flags: u32,
    active: Handle,
    focus: Handle,
    capture: Handle,
    menu_owner: Handle,
    move_size: Handle,
    caret: Handle,
    caret_rect: Rect,
}
const _: () = {
    assert!(core::mem::offset_of!(GuiThreadInfo, active) == 8);
    assert!(core::mem::offset_of!(GuiThreadInfo, caret_rect) == 8 + 6 * size_of::<Handle>());
    assert!(size_of::<GuiThreadInfo>() == if cfg!(target_pointer_width = "64") { 72 } else { 48 });
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetGUIThreadInfo(id: u32, info: *mut GuiThreadInfo) -> i32 {
    if info.is_null() {
        unsafe { SetLastError(998) };
        return 0;
    }
    let size = size_of::<GuiThreadInfo>() as u32;
    if unsafe { (*info).size } != size || id == u32::MAX {
        unsafe { SetLastError(87) };
        return 0;
    }
    // Carets belong to the owning USER thread. Do not mix the caller's
    // input state with a different thread's foreground window.
    let current = unsafe { GetCurrentThreadId() };
    if current != thread() || (id != 0 && id != current) {
        unsafe { SetLastError(50) };
        return 0;
    }
    let active = unsafe { GetActiveWindow() };
    if id == 0 && (active == 0 || window_query::query(active).is_none_or(|w| w.tid != current)) {
        unsafe { SetLastError(50) };
        return 0;
    }
    let (caret, caret_rect, visible) = caret::snapshot().unwrap_or_default();
    unsafe {
        info.write(GuiThreadInfo {
            size,
            flags: u32::from(visible),
            active,
            focus: GetFocus(),
            capture: GetCapture(),
            menu_owner: 0,
            move_size: 0,
            caret,
            caret_rect,
        });
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCoalescableTimer(
    window: Handle,
    id: usize,
    milliseconds: u32,
    callback: Option<unsafe extern "system" fn(Handle, u32, usize, u32)>,
    tolerance: u32,
) -> usize {
    if !matches!(tolerance, 0 | u32::MAX)
        && (tolerance > 0x7fff_fff5 || milliseconds > 0x7fff_ffff - tolerance)
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    // Tolerance permits delaying the event. The session uses the normal deadline.
    unsafe { SetTimer(window, id, milliseconds, callback) }
}
