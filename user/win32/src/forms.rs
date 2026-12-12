//! Default window procedures, window lookup and parameter-based UI.
use crate::*;
use alloc::vec::Vec;
use core::ffi::c_void;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DefWindowProcA(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    // The default creation handlers consume no string fields.
    if matches!(message, 1 | 0x81) {
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    unsafe { dialog_items::dispatch_ansi(DefWindowProcW, window, message, wparam, lparam) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CallWindowProcA(
    previous: Option<WindowProc>,
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    let Some(callback) = previous else {
        unsafe { SetLastError(87) };
        return 0;
    };
    // Registered classes in this runtime are Unicode. Standalone procedures
    // supplied by the A caller receive their original ANSI arguments.
    let mut unicode = core::ptr::fn_addr_eq(callback, DefWindowProcW as WindowProc);
    for i in 0..16 {
        let class = unsafe { &*(&raw const CLASSES).cast::<Class>().add(i) };
        if class
            .procedure
            .is_some_and(|p| core::ptr::fn_addr_eq(p, callback))
        {
            unicode = true;
            break;
        }
    }
    if unicode {
        unsafe { dialog_items::dispatch_ansi(callback, window, message, wparam, lparam) }
    } else {
        unsafe { callback(window, message, wparam, lparam) }
    }
}

unsafe fn matches_window(window: Handle, class: *const u16, title: *const u16) -> bool {
    if !class.is_null() {
        let Some(w) = (unsafe { window_record(window) }) else {
            return false;
        };
        if class.addr() <= 65535 {
            if class.addr() != w.class_index + 1 {
                return false;
            }
        } else {
            let c = unsafe { &*(&raw const CLASSES).cast::<Class>().add(w.class_index) };
            if unsafe { lstrcmpiW(c.name.as_ptr(), class) } != 0 {
                return false;
            }
        }
    }
    if title.is_null() {
        return true;
    }
    let mut buffer = [0; 513];
    unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    unsafe { lstrcmpiW(buffer.as_ptr(), title) == 0 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindWindowExW(
    parent: Handle,
    after: Handle,
    class: *const u16,
    title: *const u16,
) -> Handle {
    if parent == usize::MAX - 2 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let mut list = [0u32; abi::WINDOW_CAPACITY];
    if native(
        abi::ENUM_WINDOWS,
        list.as_mut_ptr() as u64,
        list.len() as u64,
        parent as u64,
    ) != 1
    {
        unsafe { SetLastError(1400) };
        return 0;
    }
    let mut searching = after == 0;
    for id in list.into_iter().take_while(|id| *id != 0) {
        let id = id as Handle;
        if parent != 0 && unsafe { GetAncestor(id, 1) } != parent {
            continue;
        }
        if !searching {
            searching = id == after;
            continue;
        }
        if unsafe { matches_window(id, class, title) } && unsafe { IsWindow(id) } != 0 {
            return id;
        }
    }
    if !searching {
        unsafe { SetLastError(1400) }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindWindowW(class: *const u16, title: *const u16) -> Handle {
    let saved = unsafe { GetLastError() };
    let found = unsafe { FindWindowExW(0, 0, class, title) };
    unsafe { SetLastError(saved) };
    found
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SystemParametersInfoW(
    action: u32,
    param: u32,
    data: *mut c_void,
    flags: u32,
) -> i32 {
    let _ = (param, flags);
    // SPI_GETWORKAREA uses the same primary work area as GetMonitorInfo.
    if action != 0x30 {
        unsafe { SetLastError(50) };
        return 0;
    }
    if data.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut info = deados_bindings::MonitorInfo {
        size: size_of::<deados_bindings::MonitorInfo>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromPoint(Point::default(), 1);
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return 0;
        }
        data.cast::<deados_bindings::Rect>()
            .write_unaligned(info.work);
    }
    1
}

unsafe fn resource_string(
    instance: Handle,
    value: *const u16,
    storage: &mut Vec<u16>,
) -> Option<*const u16> {
    if value.is_null() || value.addr() > 65535 {
        return Some(value);
    }
    let mut source: *const u16 = core::ptr::null();
    let length = unsafe { LoadStringW(instance, value.addr() as u32, (&raw mut source).cast(), 0) };
    if length <= 0 {
        return None;
    }
    if storage.try_reserve_exact(length as usize + 1).is_err() {
        unsafe { SetLastError(8) };
        return None;
    }
    storage.extend_from_slice(unsafe { core::slice::from_raw_parts(source, length as usize) });
    storage.push(0);
    Some(storage.as_ptr())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MessageBoxIndirectW(
    params: *const deados_bindings::MsgBoxParamsW,
) -> i32 {
    if params.is_null()
        || unsafe { (*params).size } as usize != size_of::<deados_bindings::MsgBoxParamsW>()
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    let p = unsafe { &*params };
    if p.callback.is_some() || !matches!(p.language, 0 | 0x409) || p.style & 0x80 != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let mut body = Vec::new();
    let mut title = Vec::new();
    let Some(text) = (unsafe { resource_string(p.instance as Handle, p.text, &mut body) }) else {
        return 0;
    };
    let Some(caption) = (unsafe { resource_string(p.instance as Handle, p.caption, &mut title) })
    else {
        return 0;
    };
    unsafe { MessageBoxW(p.owner as Handle, text, caption, p.style) }
}
