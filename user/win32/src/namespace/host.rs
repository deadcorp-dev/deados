//! Taskbar geometry, legacy icon notifications and the registered
//! shell's private drawing and selection interface.
use super::*;
use deados_bindings::shell32::{HOST_CLICK, HOST_COUNT, HOST_DRAW, HOST_REGISTER, HOST_SELECTION};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHAppBarMessage(message: u32, data: *mut AppBarData) -> usize {
    if data.is_null() || unsafe { (*data).size as usize } != size_of::<AppBarData>() {
        return fail(87);
    }
    let mut r = Rect::default();
    if native(abi::SHELL_HOST, abi::SHELL_POS, (&raw mut r) as u64, 0) != 1 {
        return fail(1400);
    }
    match message {
        // Since Windows 7 ABM_GETSTATE omits ABS_ALWAYSONTOP.
        // Our bottom bar does not auto-hide.
        4 => 0,
        5 => {
            unsafe {
                (*data).edge = 3;
                (*data).rect = deados_bindings::Rect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                };
            }
            1
        }
        _ => fail(50),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconData) -> i32 {
    if data.is_null() {
        return fail(87) as i32;
    }
    let size = unsafe { (*data).size } as usize;
    let tip = core::mem::offset_of!(NotifyIconData, tip);
    if ![
        tip + 128,
        core::mem::offset_of!(NotifyIconData, guid),
        core::mem::offset_of!(NotifyIconData, balloon_icon),
        size_of::<NotifyIconData>(),
    ]
    .contains(&size)
    {
        return fail(87) as i32;
    }
    if message > 2 {
        return fail(50) as i32;
    }
    let flags = unsafe { (*data).flags };
    if flags & 0x20 != 0 || message != 2 && flags & !3 != 0 {
        return fail(50) as i32;
    }
    let Ok(window) = u32::try_from(unsafe { (*data).window } as usize) else {
        return fail(1400) as i32;
    };
    let mut packet = abi::ShellIcon {
        window,
        id: unsafe { (*data).id },
        flags: if message == 2 { 0 } else { flags },
        callback: if message != 2 && flags & 1 != 0 {
            unsafe { (*data).callback }
        } else {
            0
        },
        pixels: [0; 256],
    };
    if message != 2 && flags & 2 != 0 {
        let Some(image) = (unsafe { icon::pixels((*data).icon as Handle) }) else {
            return fail(1402) as i32;
        };
        packet.pixels = image;
    }
    if native(
        abi::SHELL_HOST,
        abi::SHELL_NOTIFY,
        message.into(),
        (&raw const packet) as u64,
    ) == 1
    {
        1
    } else {
        fail(87) as i32
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHDesktopService(
    operation: u32,
    parameter: usize,
    data: isize,
) -> usize {
    let result = match operation {
        HOST_REGISTER | HOST_COUNT | HOST_CLICK | HOST_SELECTION
        | deados_bindings::shell32::HOST_DESKTOP
        | deados_bindings::shell32::HOST_USB_DRIVES
        | deados_bindings::shell32::HOST_BRIGHTNESS
        | deados_bindings::shell32::HOST_APPEARANCE
        | deados_bindings::shell32::HOST_PROJECT
        | deados_bindings::shell32::HOST_SLEEP
        | deados_bindings::shell32::HOST_BLUETOOTH
        | deados_bindings::shell32::HOST_CAMERA
        | deados_bindings::shell32::HOST_INSTALL => native(
            abi::SHELL_HOST,
            operation.into(),
            parameter as u64,
            data as u64,
        ),
        deados_bindings::shell32::HOST_SHUTDOWN => {
            crate::shell_shutdown::request(parameter as u32, data as Handle).into()
        }
        deados_bindings::shell32::HOST_AUDIO => native(
            abi::SHELL_HOST,
            abi::SHELL_AUDIO,
            parameter as u64,
            data as u64,
        ),
        deados_bindings::shell32::HOST_TASK_PIXELS if data != 0 => native(
            abi::SHELL_HOST,
            abi::SHELL_TASK_ICON,
            parameter as u64,
            data as u64,
        ),
        HOST_DRAW | deados_bindings::shell32::HOST_TASK_ICON if data != 0 => {
            let [index, x, y] = unsafe { (data as *const [i32; 3]).read() };
            let mut pixels = [0u32; 256];
            if native(
                abi::SHELL_HOST,
                operation.into(),
                index as u32 as u64,
                pixels.as_mut_ptr() as u64,
            ) != 1
            {
                return 0;
            }
            native(
                abi::DRAW_ICON,
                parameter as u64,
                drawing::coordinates(x, y),
                pixels.as_ptr() as u64,
            )
        }
        _ => return fail(87),
    };
    if result == u64::MAX {
        fail(6)
    } else {
        result as usize
    }
}

// The session host receives refresh requests but has no PIDL subscription
// service. Never issue a registration that cannot deliver notifications.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHChangeNotifyRegister(
    _window: crate::Handle,
    _sources: i32,
    _events: i32,
    _message: u32,
    count: i32,
    entries: *const core::ffi::c_void,
) -> u32 {
    unsafe {
        crate::SetLastError(if count != 1 || entries.is_null() {
            87
        } else {
            50
        })
    };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHChangeNotifyDeregister(_cookie: u32) -> i32 {
    unsafe { crate::SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHOpenWithDialog(
    _owner: crate::Handle,
    info: *const core::ffi::c_void,
) -> i32 {
    if info.is_null() {
        return 0x80070057u32 as i32;
    }
    // No application chooser is available. Do not execute a default verb.
    0x80004001u32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetStockIconInfo(
    _id: i32,
    _flags: u32,
    info: *mut core::ffi::c_void,
) -> i32 {
    // The shell image list contains pixels only. The mandatory extractable
    // file location and icon resource index cannot be supplied.
    if info.is_null() {
        return 0x80070057u32 as i32;
    }
    0x80004001u32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHQueryUserNotificationState(out: *mut u32) -> i32 {
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    // The interactive shell has no quiet time or presentation policy.
    let window = unsafe { crate::GetForegroundWindow() };
    let mut r = crate::Rect::default();
    let full = window != 0
        && unsafe { crate::GetWindowRect(window, &mut r) } != 0
        && r.left == 0
        && r.top == 0
        && r.right == unsafe { crate::GetSystemMetrics(0) }
        && r.bottom == unsafe { crate::GetSystemMetrics(1) };
    unsafe { out.write(if full { 2 } else { 5 }) }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Shell_NotifyIconGetRect(
    id: *const core::ffi::c_void,
    rect: *mut Rect,
) -> i32 {
    if id.is_null() || rect.is_null() {
        INVALID
    } else {
        NOT_IMPL
    }
}
