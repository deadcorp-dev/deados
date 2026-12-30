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
    // Convert ANSI arguments only when calling a known wide procedure.
    let mut unicode = core::ptr::fn_addr_eq(callback, DefWindowProcW as WindowProc);
    for i in 0..crate::CLASS_CAPACITY {
        let class = unsafe { &*(&raw const CLASSES).cast::<Class>().add(i) };
        if class
            .procedure
            .is_some_and(|p| core::ptr::fn_addr_eq(p, callback))
        {
            unicode = !class.ansi;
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

#[repr(C)]
struct NonClientMetrics<F = abi::LogicalFont> {
    size: u32,
    border: i32,
    scroll_width: i32,
    scroll_height: i32,
    caption_width: i32,
    caption_height: i32,
    caption: F,
    small_width: i32,
    small_height: i32,
    small: F,
    menu_width: i32,
    menu_height: i32,
    menu: F,
    status: F,
    message: F,
    padded_border: i32,
}
const _: () = {
    assert!(size_of::<NonClientMetrics>() == 504);
    assert!(core::mem::offset_of!(NonClientMetrics, caption) == 24);
    assert!(core::mem::offset_of!(NonClientMetrics, message) == 408);
    assert!(core::mem::offset_of!(NonClientMetrics, padded_border) == 500);
};

fn caption_font(font: abi::LogicalFont) -> abi::LogicalFont {
    if geometry::modern() {
        let mut face = [0; 32];
        face[..7].copy_from_slice(&wide::<7>("Selawik"));
        abi::LogicalFont {
            face,
            height: -12,
            weight: 400,
            ..font
        }
    } else {
        abi::LogicalFont {
            weight: 700,
            ..font
        }
    }
}

fn nonclient<F: Copy>(param: u32, font: F, caption: F) -> NonClientMetrics<F> {
    NonClientMetrics {
        size: param,
        border: 1,
        scroll_width: 16,
        scroll_height: 16,
        caption_width: unsafe { GetSystemMetrics(20) },
        caption_height: abi::CAPTION_HEIGHT,
        caption,
        small_width: abi::CAPTION_BUTTON_WIDTH,
        small_height: abi::CAPTION_HEIGHT,
        small: font,
        menu_width: abi::MENU_BAR_HEIGHT,
        menu_height: abi::MENU_BAR_HEIGHT,
        menu: font,
        status: font,
        message: font,
        padded_border: 0,
    }
}

pub(super) unsafe fn ansi_nonclient(param: u32, data: *mut c_void) -> i32 {
    type Metrics = NonClientMetrics<bitmap::FontA>;
    const _: () = {
        assert!(size_of::<Metrics>() == 344);
        assert!(core::mem::offset_of!(Metrics, message) == 280);
        assert!(core::mem::offset_of!(Metrics, padded_border) == 340);
    };
    if data.is_null() || !matches!(param, 340 | 344)
        || unsafe { data.cast::<u32>().read_unaligned() } != param
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    let font = desktop_font();
    let caption = caption_font(font);
    let metrics = nonclient(param, bitmap::FontA::from_logical(&font), bitmap::FontA::from_logical(&caption));
    unsafe {
        core::ptr::copy_nonoverlapping((&raw const metrics).cast::<u8>(), data.cast(), param as usize);
    }
    1
}

fn desktop_font() -> abi::LogicalFont {
    let mut face = [0; 32];
    face[..6].copy_from_slice(&wide::<6>("Tahoma"));
    abi::LogicalFont {
        height: -11,
        weight: 400,
        charset: 1,
        face,
        ..Default::default()
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SystemParametersInfoW(
    action: u32,
    param: u32,
    data: *mut c_void,
    flags: u32,
) -> i32 {
    let _ = flags;
    // SPI_GETMOUSE returns three integers. SPI_GETMOUSESPEED and
    // SPI_GETWHEELSCROLLLINES return one each.
    let values: &[i32] = match action {
        3 => &abi::MOUSE_PARAMETERS,
        0x70 => &[abi::MOUSE_SPEED],
        0x68 => &[abi::WHEEL_LINES],
        _ => &[],
    };
    if !values.is_empty() {
        if data.is_null() {
            unsafe { SetLastError(87) };
            return 0;
        }
        // SAFETY: the caller supplies the action-specific output buffer.
        unsafe {
            core::ptr::copy_nonoverlapping(values.as_ptr().cast::<u8>(), data.cast(), core::mem::size_of_val(values));
        }
        return 1;
    }
    // SPI_GETFONTSMOOTHING and SPI_GETFONTSMOOTHINGTYPE. The session
    // renders outline text with standard grayscale coverage.
    if matches!(action, 0x4a | 0x200a) {
        if data.is_null() {
            unsafe { SetLastError(87) };
            return 0;
        }
        // TRUE and FE_FONTSMOOTHINGSTANDARD are both 1.
        unsafe { data.cast::<u32>().write_unaligned(1) };
        return 1;
    }
    if matches!(action, 0x1f | 0x29) {
        if data.is_null() {
            unsafe { SetLastError(87) };
            return 0;
        }
        let font = desktop_font();
        if action == 0x1f {
            if param < size_of::<abi::LogicalFont>() as u32 {
                unsafe { SetLastError(87) };
                return 0;
            }
            unsafe { data.cast::<abi::LogicalFont>().write_unaligned(font) };
            return 1;
        }
        if !matches!(param, 500 | 504) || unsafe { data.cast::<u32>().read_unaligned() } != param {
            unsafe { SetLastError(87) };
            return 0;
        }
        let metrics = nonclient(param, font, caption_font(font));
        unsafe {
            core::ptr::copy_nonoverlapping(
                (&raw const metrics).cast::<u8>(),
                data.cast::<u8>(),
                param as usize,
            );
        }
        return 1;
    }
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetShellWindow() -> Handle {
    // Explorer owns the desktop icon surface. GetDesktopWindow returns
    // the session surface even before Explorer starts.
    u32::try_from(native(abi::SHELL_HOST, abi::SHELL_DESKTOP, 0, 0)).unwrap_or(0) as Handle
}
