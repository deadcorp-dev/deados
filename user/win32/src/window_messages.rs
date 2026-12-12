//! Same-queue sends and application-owned window properties.
use crate::*;
use files::WideName;

unsafe fn property(window: Handle, name: *const u16, value: Handle, op: u64) -> Handle {
    let length = if name.addr() <= 65535 {
        0
    } else {
        let Some(units) = (unsafe { process::units(name, 255) }) else {
            unsafe { SetLastError(87) };
            return 0;
        };
        if units.is_empty() {
            unsafe { SetLastError(87) };
            return 0;
        }
        units.len() as u64
    };
    let mut request = abi::PropertyRequest {
        name: name as u64,
        length,
        value: value as u64,
    };
    match native(
        abi::WINDOW_PROPERTY,
        window as u64,
        (&raw mut request) as u64,
        op,
    ) {
        0 if op == abi::PROP_SET => 1,
        0 => request.value as Handle,
        error => {
            unsafe { SetLastError(u32::try_from(error).unwrap_or(1400)) };
            0
        }
    }
}
unsafe fn property_a(window: Handle, name: *const u8, value: Handle, op: u64) -> Handle {
    if name.addr() <= 65535 {
        return unsafe { property(window, name.cast(), value, op) };
    }
    match unsafe { WideName::from_ansi(name) } {
        Ok(text) => unsafe { property(window, text.as_ptr(), value, op) },
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPropW(window: Handle, name: *const u16, value: Handle) -> i32 {
    unsafe { property(window, name, value, abi::PROP_SET) as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPropA(window: Handle, name: *const u8, value: Handle) -> i32 {
    unsafe { property_a(window, name, value, abi::PROP_SET) as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPropW(window: Handle, name: *const u16) -> Handle {
    unsafe { property(window, name, 0, abi::PROP_GET) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemovePropW(window: Handle, name: *const u16) -> Handle {
    unsafe { property(window, name, 0, abi::PROP_REMOVE) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemovePropA(window: Handle, name: *const u8) -> Handle {
    unsafe { property_a(window, name, 0, abi::PROP_REMOVE) }
}

unsafe fn same_thread(window: Handle, message: u32, asynchronous: bool) -> Option<WindowProc> {
    if window == 0xffff {
        unsafe { SetLastError(50) };
        return None;
    }
    let Some(info) = window_query::query(window) else {
        unsafe { SetLastError(1400) };
        return None;
    };
    if info.tid != unsafe { GetCurrentThreadId() } {
        unsafe { SetLastError(50) };
        return None;
    }
    if asynchronous
        && matches!(
            message,
            1 | 12
                | 13
                | 0x24
                | 0x2b
                | 0x2c
                | 0x2d
                | 0x39
                | 0x46
                | 0x47
                | 0x4a
                | 0x4e
                | 0x81
                | 0x83
                | 0xc2
                | 0xc4
                | 0x143
                | 0x148
                | 0x14a
                | 0x180
                | 0x181
                | 0x189
                | 0x214
                | 0x216
        )
    {
        unsafe { SetLastError(1159) };
        return None;
    }
    unsafe { procedure(window) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendNotifyMessageW(
    window: Handle,
    message: u32,
    wp: usize,
    lp: isize,
) -> i32 {
    let Some(proc) = (unsafe { same_thread(window, message, true) }) else {
        return 0;
    };
    unsafe { proc(window, message, wp, lp) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendMessageCallbackW(
    window: Handle,
    message: u32,
    wp: usize,
    lp: isize,
    callback: Option<unsafe extern "system" fn(Handle, u32, usize, isize)>,
    data: usize,
) -> i32 {
    let Some(callback) = callback else {
        unsafe { SetLastError(87) };
        return 0;
    };
    let Some(proc) = (unsafe { same_thread(window, message, true) }) else {
        return 0;
    };
    let result = unsafe { proc(window, message, wp, lp) };
    unsafe { callback(window, message, data, result) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendMessageTimeoutW(
    window: Handle,
    message: u32,
    wp: usize,
    lp: isize,
    flags: u32,
    timeout: u32,
    result: *mut usize,
) -> isize {
    // The timeout is ignored for a direct dispatch to the caller's own queue.
    let _ = timeout;
    if flags & !0x2b != 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let Some(proc) = (unsafe { same_thread(window, message, false) }) else {
        return 0;
    };
    let value = unsafe { proc(window, message, wp, lp) };
    if flags & 0x20 != 0 && unsafe { IsWindow(window) } == 0 {
        return 0;
    }
    if !result.is_null() {
        unsafe { result.write(value as usize) }
    }
    1
}
