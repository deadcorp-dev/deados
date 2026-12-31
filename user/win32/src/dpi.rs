//! Single 96-DPI display. Process awareness is set once and read by all
//! threads. Logical and physical coordinates coincide at this scale.
use crate::{Handle, Rect, SetLastError, WS_CAPTION, abi, geometry};
use core::sync::atomic::{AtomicIsize, Ordering};

static PROCESS: AtomicIsize = AtomicIsize::new(0);
const INVALID: i32 = 0x80070057u32 as i32;
const DENIED: i32 = 0x80070005u32 as i32;

fn awareness(context: isize) -> i32 {
    match context {
        -1 | -5 => 0,
        -2 => 1,
        -3 | -4 => 2,
        _ => -1,
    }
}
fn assign(context: isize) -> i32 {
    if PROCESS.load(Ordering::Acquire) != 0 {
        return DENIED;
    }
    if awareness(context) < 0 {
        return INVALID;
    }
    match PROCESS.compare_exchange(0, context, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => 0,
        Err(_) => DENIED,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn SetProcessDpiAwarenessContext(context: isize) -> i32 {
    let hr = assign(context);
    if hr != 0 {
        unsafe { SetLastError(hr as u32 & 0xffff) };
        return 0;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn SetProcessDPIAware() -> i32 {
    // The legacy entry point leaves a previously selected context intact.
    let _ = assign(-2);
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn SetProcessDpiAwareness(mode: i32) -> i32 {
    if !(0..=2).contains(&mode) {
        return INVALID;
    }
    assign(-1 - mode as isize)
}
fn process() -> isize {
    let v = PROCESS.load(Ordering::Acquire);
    if v == 0 { -1 } else { v }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessDpiAwareness(h: Handle, out: *mut i32) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    if h != 0 && h != Handle::MAX {
        return 0x80070032u32 as i32;
    }
    unsafe { out.write(awareness(process())) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetThreadDpiAwarenessContext() -> isize {
    process()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn IsProcessDPIAware() -> i32 {
    i32::from(awareness(process()) > 0)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetAwarenessFromDpiAwarenessContext(context: isize) -> i32 {
    awareness(context)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn AreDpiAwarenessContextsEqual(a: isize, b: isize) -> i32 {
    i32::from(a == b && awareness(a) >= 0)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn IsValidDpiAwarenessContext(context: isize) -> i32 {
    i32::from(awareness(context) >= 0)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32 {
    if dpi == 0 || dpi > i32::MAX as u32 {
        unsafe { crate::SetLastError(87) };
        return 0;
    }
    let base = unsafe { crate::GetSystemMetrics(index) };
    let scale = |units| crate::MulDiv(units, dpi as i32, 96).max(0);
    match index {
        // Screen coordinates and the classic non-scaling frame strokes.
        0 | 1 | 5..=8 | 19 | 32 | 33 | 45 | 46 | 75..=81 => base,
        4 | 15 => scale(base - 1) + 1,
        2 | 3 | 9..=12 | 20 | 21 | 28 | 29 | 34 | 35 | 49 | 50 => scale(base),
        92 => 0, // No padded border in the classic theme.
        _ => {
            unsafe { crate::SetLastError(if index < 0 { 87 } else { 50 }) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn GetDpiForSystem() -> u32 {
    96
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDpiForWindow(h: Handle) -> u32 {
    if unsafe { geometry::IsWindow(h) } != 0 {
        96
    } else {
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDpiForMonitor(
    monitor: Handle,
    kind: u32,
    x: *mut u32,
    y: *mut u32,
) -> i32 {
    if x.is_null() || y.is_null() {
        return INVALID;
    }
    if kind > 2 {
        return 0x800700a0u32 as i32;
    }
    if monitor != geometry::PRIMARY || geometry::screen().is_none() {
        return 0x80070006u32 as i32;
    }
    // No EDID or physical dimensions are available on this virtual panel.
    // Report its nominal density for each of the three query modes.
    unsafe {
        x.write(96);
        y.write(96);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetScaleFactorForMonitor(_monitor: Handle, scale: *mut u32) -> i32 {
    if scale.is_null() {
        return INVALID;
    }
    // Windows 26100 falls back to the primary scale for invalid handles.
    unsafe {
        scale.write(100);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AdjustWindowRectExForDpi(
    rect: *mut Rect,
    style: u32,
    menu: i32,
    ex_style: u32,
    dpi: u32,
) -> i32 {
    if rect.is_null() || dpi == 0 || dpi > i32::MAX as u32 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let caption = style & WS_CAPTION == WS_CAPTION;
    let border = if caption {
        abi::FRAME_BORDER
    } else {
        i32::from(style & 0x800000 != 0)
    } + if ex_style & 0x200 != 0 { 2 } else { 0 };
    let metric = |index| unsafe { GetSystemMetricsForDpi(index, dpi) };
    let top = border + if caption { metric(4) } else { 0 } + if menu != 0 { metric(15) } else { 0 };
    unsafe {
        let r = &mut *rect;
        let (Some(left), Some(top), Some(right), Some(bottom)) = (
            r.left.checked_sub(border),
            r.top.checked_sub(top),
            r.right.checked_add(border),
            r.bottom.checked_add(border),
        ) else {
            SetLastError(87);
            return 0;
        };
        *r = Rect {
            left,
            top,
            right,
            bottom,
        };
    }
    1
}

// USER dispatches on one GUI thread. Creation can reenter for a second
// window, so restore the outer WM_NCCREATE target on return.
static NC_CREATE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

pub(super) unsafe fn dispatch_nc_create(
    callback: crate::WindowProc,
    id: Handle,
    creation: isize,
) -> isize {
    let outer = NC_CREATE.swap(id, Ordering::Relaxed);
    let result = unsafe { callback(id, 0x81, 0, creation) };
    NC_CREATE.store(outer, Ordering::Relaxed);
    result
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnableNonClientDpiScaling(window: Handle) -> i32 {
    if window == 0 || unsafe { geometry::IsWindow(window) } == 0 {
        unsafe { SetLastError(1400) };
        return 0;
    }
    if NC_CREATE.load(Ordering::Relaxed) != window
        || unsafe { crate::GetCurrentThreadId() } != crate::queue::thread()
        || awareness(process()) != 2
        || !unsafe { crate::window_record(window) }.is_some_and(|w| w.style & 0x40000000 == 0)
    {
        unsafe { SetLastError(50) };
        return 0;
    }
    // The automatic frame metrics already match the sole, fixed 96-DPI
    // display. There are no monitor transitions or scale changes.
    1
}
