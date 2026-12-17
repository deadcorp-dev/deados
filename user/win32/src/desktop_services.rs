//! DDEML and shell window notifications require session services that
//! DeadOS does not provide. Never issue an instance, data or hook handle.
use crate::{Handle, SetLastError};
fn unsupported() -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AllowSetForegroundWindow(_process: u32) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterShellHookWindow(_window: Handle) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeregisterShellHookWindow(_window: Handle) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeInitializeW(
    _instance: *mut u32,
    _callback: usize,
    _flags: u32,
    _reserved: u32,
) -> u32 {
    0x400f
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeAccessData(_data: Handle, _size: *mut u32) -> *mut u8 {
    core::ptr::null_mut()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeCreateStringHandleW(
    _id: u32,
    _text: *const u16,
    _page: i32,
) -> Handle {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeQueryStringW(
    _id: u32,
    _string: Handle,
    _text: *mut u16,
    _capacity: u32,
    _page: i32,
) -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipboardFormatNameW(
    format: u32,
    name: *mut u16,
    capacity: i32,
) -> i32 {
    if name.is_null() || capacity <= 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut buffer = [0; 255];
    let len = crate::atoms::read_name(deados_abi::READ_USER_NAME, format, &mut buffer);
    if len == 0 { return 0; }
    let count = len.min(capacity as usize - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(buffer.as_ptr(), name, count);
        name.add(count).write(0);
    }
    count as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetIconInfo(_icon: Handle, _info: *mut core::ffi::c_void) -> i32 {
    unsupported()
}

// No DDEML instance can be initialized. A conversation or string
// supplied here therefore never refers to a live DDEML object.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeGetLastError(_instance: u32) -> u32 {
    0x4003
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeConnect(
    _instance: u32,
    _service: Handle,
    _topic: Handle,
    _context: *const core::ffi::c_void,
) -> Handle {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeDisconnect(_conversation: Handle) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeClientTransaction(
    _bytes: *const u8,
    _size: u32,
    _conversation: Handle,
    _item: Handle,
    _format: u32,
    _kind: u32,
    _timeout: u32,
    _result: *mut u32,
) -> Handle {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeFreeStringHandle(_instance: u32, _string: Handle) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DdeUninitialize(_instance: u32) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExitWindowsEx(_flags: u32, _reason: u32) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenInputDesktop(_flags: u32, _inherit: i32, _access: u32) -> Handle {
    // The default input desktop is a borrowed pseudo handle.
    unsupported() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadDesktop(desktop: Handle) -> i32 {
    let current = unsafe { crate::station::GetThreadDesktop(crate::GetCurrentThreadId()) };
    if current != 0 && desktop == current {
        return 1;
    }
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLayeredWindowAttributes(
    window: Handle,
    _key: *mut u32,
    _alpha: *mut u8,
    _flags: *mut u32,
) -> i32 {
    if unsafe { crate::IsWindow(window) } == 0 {
        unsafe { SetLastError(1400) };
        return 0;
    }
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UpdateLayeredWindow(
    window: Handle,
    _dest: Handle,
    _point: *const crate::Point,
    _size: *const crate::Size,
    _source: Handle,
    _origin: *const crate::Point,
    _key: u32,
    _blend: *const u8,
    _flags: u32,
) -> i32 {
    if unsafe { crate::IsWindow(window) } == 0 {
        unsafe { SetLastError(1400) };
        return 0;
    }
    unsupported()
}

#[repr(C)]
pub struct LayeredUpdate {
    size: u32,
    dest: Handle,
    point: *const crate::Point,
    extent: *const crate::Size,
    source: Handle,
    origin: *const crate::Point,
    key: u32,
    blend: *const u8,
    flags: u32,
    dirty: *const crate::Rect,
}
const _: () = {
    assert!(size_of::<LayeredUpdate>() == 10 * size_of::<usize>());
    assert!(core::mem::offset_of!(LayeredUpdate, dirty) == 9 * size_of::<usize>());
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UpdateLayeredWindowIndirect(
    window: Handle,
    info: *const LayeredUpdate,
) -> i32 {
    if info.is_null() || unsafe { info.cast::<u32>().read() } as usize != size_of::<LayeredUpdate>()
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    let i = unsafe { &*info };
    if !i.dirty.is_null() {
        return unsupported();
    }
    unsafe {
        UpdateLayeredWindow(
            window, i.dest, i.point, i.extent, i.source, i.origin, i.key, i.blend, i.flags,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChangeWindowMessageFilterEx(
    window: Handle,
    _message: u32,
    action: u32,
    change: *mut u32,
) -> i32 {
    if unsafe { crate::IsWindow(window) } == 0 {
        unsafe { SetLastError(1400) };
        return 0;
    }
    if action > 2 || !change.is_null() && unsafe { *change } != 8 {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsHungAppWindow(window: Handle) -> i32 {
    // The desktop has no queue responsiveness monitor.
    unsafe {
        SetLastError(if crate::IsWindow(window) == 0 {
            1400
        } else {
            50
        })
    }
    0
}
