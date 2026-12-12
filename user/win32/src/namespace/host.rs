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
        HOST_REGISTER | HOST_COUNT | HOST_CLICK | HOST_SELECTION => native(
            abi::SHELL_HOST,
            operation.into(),
            parameter as u64,
            data as u64,
        ),
        HOST_DRAW if data != 0 => {
            let [index, x, y] = unsafe { (data as *const [i32; 3]).read() };
            let mut pixels = [0u32; 256];
            if native(
                abi::SHELL_HOST,
                operation.into(),
                index as u64,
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
