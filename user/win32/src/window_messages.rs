//! Same-queue sends and application-owned window properties.
use crate::*;
use files::WideName;

unsafe fn property(window: Handle, name: *const u16, value: Handle, op: u64) -> Handle {
    if window == 0 {
        unsafe { SetLastError(1400) };
        return 0;
    }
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
    unsafe { send_timeout(window, message, wp, lp, flags, timeout, result, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SendMessageTimeoutA(
    window: Handle,
    message: u32,
    wp: usize,
    lp: isize,
    flags: u32,
    timeout: u32,
    result: *mut usize,
) -> isize {
    unsafe { send_timeout(window, message, wp, lp, flags, timeout, result, true) }
}

unsafe fn send_timeout(
    window: Handle,
    message: u32,
    wp: usize,
    lp: isize,
    flags: u32,
    timeout: u32,
    result: *mut usize,
    ansi: bool,
) -> isize {
    // The timeout is ignored for a direct dispatch to the caller's own queue.
    let _ = timeout;
    if flags & !0x2b != 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    if unsafe { same_thread(window, message, false) }.is_none() {
        return 0;
    }
    let value = if ansi {
        unsafe { dialog_items::SendMessageA(window, message, wp, lp) }
    } else {
        unsafe { SendMessageW(window, message, wp, lp) }
    };
    if flags & 0x20 != 0 && unsafe { IsWindow(window) } == 0 {
        return 0;
    }
    if !result.is_null() {
        unsafe { result.write(value as usize) }
    }
    1
}

pub type PropEnumA = unsafe extern "system" fn(Handle, *mut u8, Handle) -> i32;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumPropsA(window: Handle, callback: Option<PropEnumA>) -> i32 {
    let Some(call) = callback else {
        unsafe { SetLastError(87) };
        return -1;
    };
    let mut req = abi::PropertyRequest {
        name: 0,
        length: 0,
        value: 0,
    };
    let mut result = -1;
    loop {
        let status = native(
            abi::WINDOW_PROPERTY,
            window as u64,
            (&raw mut req) as u64,
            abi::PROP_NEXT,
        );
        if status == 259 {
            return result;
        }
        if status != 0 {
            unsafe { SetLastError(u32::try_from(status).unwrap_or(1400)) };
            return -1;
        }
        let mut text = [0u8; 256];
        let name = if req.name < 0xc000 {
            req.name as *mut u8
        } else {
            let mut wide = [0; 255];
            let len = atoms::read_name(abi::READ_GLOBAL_ATOM, req.name as u32, &mut wide);
            if len == 0 {
                continue;
            }
            for (b, c) in text
                .iter_mut()
                .zip(char::decode_utf16(wide[..len].iter().copied()))
            {
                *b = c.map_or(b'?', nls::codepage::encode_scalar)
            }
            text.as_mut_ptr()
        };
        // Never hold a kernel lookup or atom reference over the user callback.
        result = unsafe { call(window, name, req.value as Handle) };
        if result == 0 {
            return 0;
        }
    }
}

// Synchronous sends dispatch on the caller's own queue. Posted
// messages never have a blocked sender on a different thread.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn InSendMessageEx(_: *const core::ffi::c_void) -> u32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn InSendMessage() -> i32 {
    0
}
