//! Public window enumeration/foreground queries over the shared USER owner.
use crate::*;
pub(crate) fn query(window: Handle) -> Option<abi::WindowInfo> {
    let mut data = abi::WindowInfo {
        pid: 0,
        tid: 0,
        visible: 0,
        minimized: 0,
        maximized: 0,
        owner_window: 0,
        title: [0; 64],
    };
    if window == update::DESKTOP {
        data.visible = 1;
        return Some(data);
    }
    (native(abi::WINDOW_INFO, window as u64, (&raw mut data) as u64, 0) == 1).then_some(data)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumWindows(
    callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
    lp: isize,
) -> i32 {
    unsafe { enumerate(0, None, callback, lp) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumChildWindows(
    parent: Handle,
    callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
    parameter: isize,
) -> i32 {
    let parent = if parent == update::DESKTOP { 0 } else { parent };
    unsafe { enumerate(parent, None, callback, parameter) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumThreadWindows(
    thread: u32,
    callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
    parameter: isize,
) -> i32 {
    unsafe { enumerate(0, Some(thread), callback, parameter) }
}
unsafe fn enumerate(
    parent: Handle,
    thread: Option<u32>,
    callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
    lp: isize,
) -> i32 {
    let Some(callback) = callback else {
        unsafe { SetLastError(87) };
        return 0;
    };
    let mut windows = [0u32; abi::WINDOW_CAPACITY];
    if native(
        abi::ENUM_WINDOWS,
        windows.as_mut_ptr() as u64,
        windows.len() as u64,
        parent as u64,
    ) != 1
    {
        unsafe { SetLastError(31) };
        return 0;
    }
    let mut matched = false;
    for window in windows.into_iter().take_while(|w| *w != 0) {
        let Some(info) = query(window as Handle) else {
            continue;
        };
        if thread.is_some_and(|tid| tid != info.tid) {
            continue;
        }
        matched = true;
        if unsafe { callback(window as Handle, lp) } == 0 {
            return 0;
        }
    }
    i32::from(matched || thread.is_none())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowThreadProcessId(window: Handle, pid: *mut u32) -> u32 {
    let Some(data) = query(window) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    if !pid.is_null() {
        unsafe {
            pid.write(data.pid);
        }
    }
    data.tid
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetForegroundWindow() -> Handle {
    native(abi::FOREGROUND_WINDOW, 0, 0, 0) as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetForegroundWindow(window: Handle) -> i32 {
    i32::from(native(abi::SET_FOREGROUND_WINDOW, window as u64, 0, 0) == 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsIconic(window: Handle) -> i32 {
    i32::from(query(window).is_some_and(|w| w.minimized != 0))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsZoomed(window: Handle) -> i32 {
    i32::from(query(window).is_some_and(|w| w.maximized != 0))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindow(window: Handle, command: u32) -> Handle {
    if command != 4 {
        unsafe { SetLastError(50) };
        return 0;
    }
    query(window).map_or_else(
        || {
            unsafe { SetLastError(1400) };
            0
        },
        |info| info.owner_window as Handle,
    )
}

// Only snapped windows are arranged. USER supports min/max/restore
// but has no snap operation. Invalid HWNDs set 87 on build 26100.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWindowArranged(hwnd: Handle) -> i32 {
    if hwnd == 0 || query(hwnd).is_none() {
        unsafe { SetLastError(87) };
    }
    0
}

// The framebuffer compositor has no protected capture path. Build 26100
// also returned WDA_NONE for an ordinary non-layered top-level window.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowDisplayAffinity(hwnd: Handle, affinity: *mut u32) -> i32 {
    if hwnd == 0 || query(hwnd).is_none() {
        unsafe { SetLastError(1400) };
        return 0;
    }
    if affinity.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { affinity.write(0) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowDisplayAffinity(hwnd: Handle, affinity: u32) -> i32 {
    let Some(window) = (unsafe { window_record(hwnd) }) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    if window.style & 0x40000000 != 0 || !matches!(affinity, 0 | 1 | 0x11) {
        unsafe { SetLastError(87) };
        return 0;
    }
    if affinity != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTopWindow(parent: Handle) -> Handle {
    unsafe extern "system" fn first(hwnd: Handle, p: isize) -> i32 {
        unsafe { (p as *mut Handle).write(hwnd) };
        0
    }
    let mut result: Handle = 0;
    unsafe { EnumChildWindows(parent, Some(first), (&raw mut result) as isize) };
    result
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AdjustWindowRect(r: *mut Rect, style: u32, menu: i32) -> i32 {
    unsafe { AdjustWindowRectEx(r, style, menu, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnionRect(dst: *mut Rect, a: *const Rect, b: *const Rect) -> i32 {
    if dst.is_null() || a.is_null() || b.is_null() {
        return 0;
    }
    let (a, b) = unsafe { (a.read(), b.read()) };
    let empty = |r: &Rect| r.left >= r.right || r.top >= r.bottom;
    let r = match (empty(&a), empty(&b)) {
        (true, true) => Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        (true, false) => b,
        (false, true) => a,
        _ => Rect {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        },
    };
    let valid = !empty(&r);
    unsafe { dst.write(r) };
    valid as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinHelpA(_: Handle, _: *const u8, _: u32, _: usize) -> i32 {
    unsafe { SetLastError(2) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLastActivePopup(window: Handle) -> Handle {
    let Some(info) = query(window) else {
        unsafe { SetLastError(1400) };
        return 0;
    };
    if info.owner_window == 0 {
        let active = unsafe { GetForegroundWindow() };
        if active != 0 && query(active).is_some_and(|w| w.owner_window as Handle == window) {
            return active;
        }
    }
    window
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitForInputIdle(_process: Handle, _timeout: u32) -> u32 {
    // No process-wide first-idle notification is available yet.
    unsafe { SetLastError(50) }
    u32::MAX
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumDesktopWindows(
    desktop: Handle,
    callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
    lp: isize,
) -> i32 {
    if desktop != 0 && desktop != unsafe { station::GetThreadDesktop(GetCurrentThreadId()) } {
        unsafe { SetLastError(6) };
        return 0;
    }
    unsafe { EnumWindows(callback, lp) }
}
