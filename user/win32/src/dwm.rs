//! Desktop composition queries over USER's redirected window bounds.
//! DeadOS draws caption controls in USER, with no glass or cloak effects.
use crate::{GetWindowRect, Handle, IsWindow, Rect};
use core::ffi::c_void;

const INVALID: i32 = 0x80070057u32 as i32;
const BAD_HANDLE: i32 = 0x80070006u32 as i32;
const SHORT: i32 = 0x8007007au32 as i32;
const NOT_IMPL: i32 = 0x80004001u32 as i32;
const EXTENDED_FRAME_BOUNDS: u32 = 9;
const CLOAKED: u32 = 14;
const _: () = assert!(size_of::<Rect>() == 16);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmDefWindowProc(
    _: Handle,
    _: u32,
    _: usize,
    _: isize,
    _: *mut isize,
) -> i32 {
    // No compositor-owned buttons. Leave handling to the window procedure.
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmGetWindowAttribute(
    hwnd: Handle,
    attr: u32,
    out: *mut c_void,
    bytes: u32,
) -> i32 {
    if unsafe { IsWindow(hwnd) } == 0 {
        return BAD_HANDLE;
    }
    if out.is_null() {
        return INVALID;
    }
    match attr {
        EXTENDED_FRAME_BOUNDS => {
            if bytes < size_of::<Rect>() as u32 {
                return SHORT;
            }
            // No invisible resize margins in the current window manager.
            let mut bounds = core::mem::MaybeUninit::<Rect>::uninit();
            unsafe {
                if GetWindowRect(hwnd, bounds.as_mut_ptr()) == 0 {
                    return BAD_HANDLE;
                }
                out.cast::<Rect>().write_unaligned(bounds.assume_init());
            }
        }
        CLOAKED => {
            if bytes < 4 {
                return SHORT;
            }
            unsafe { out.cast::<u32>().write_unaligned(0) };
        }
        _ => return NOT_IMPL,
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmSetWindowAttribute(
    hwnd: Handle,
    attr: u32,
    value: *const c_void,
    bytes: u32,
) -> i32 {
    if unsafe { IsWindow(hwnd) } == 0 {
        return BAD_HANDLE;
    }
    if value.is_null() || bytes == 0 || matches!(attr, EXTENDED_FRAME_BOUNDS | CLOAKED) {
        return INVALID;
    }
    NOT_IMPL
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmExtendFrameIntoClientArea(
    hwnd: Handle,
    margins: *const [i32; 4],
) -> i32 {
    if unsafe { IsWindow(hwnd) } == 0 {
        return BAD_HANDLE;
    }
    if margins.is_null() {
        return INVALID;
    }
    if unsafe { margins.read_unaligned() } == [0; 4] {
        0
    } else {
        NOT_IMPL
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmGetCompositionTimingInfo(hwnd: Handle, info: *mut c_void) -> i32 {
    // SDK DWM_TIMING_INFO uses pack(1), seven 32-bit and 33 64-bit fields
    // (including two ratios). No per-output refresh counters are published.
    const TIMING_BYTES: u32 = 7 * 4 + 33 * 8;
    if hwnd != 0 || info.is_null() || unsafe { info.cast::<u32>().read_unaligned() } != TIMING_BYTES
    {
        return INVALID;
    }
    NOT_IMPL
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmEnableBlurBehindWindow(window:Handle,blur:*const c_void)->i32{
 if blur.is_null(){return INVALID}
 if unsafe{IsWindow(window)}==0{return BAD_HANDLE}
 NOT_IMPL
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmIsCompositionEnabled(enabled: *mut i32) -> i32 {
    if enabled.is_null() {
        return INVALID;
    }
    unsafe { enabled.write(0) }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmEnableComposition(action: u32) -> i32 {
    if action > 1 {
        return INVALID;
    }
    NOT_IMPL
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmGetColorizationColor(color: *mut u32, opaque: *mut i32) -> i32 {
    if color.is_null() || opaque.is_null() {
        return INVALID;
    }
    NOT_IMPL
}
fn iconic(window: Handle) -> i32 {
    if unsafe { IsWindow(window) } == 0 {
        return BAD_HANDLE;
    }
    NOT_IMPL
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmInvalidateIconicBitmaps(window: Handle) -> i32 {
    iconic(window)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmSetIconicThumbnail(
    window: Handle,
    bitmap: Handle,
    flags: u32,
) -> i32 {
    if bitmap == 0 || flags & !1 != 0 {
        return INVALID;
    }
    iconic(window)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DwmSetIconicLivePreviewBitmap(
    window: Handle,
    bitmap: Handle,
    _offset: *const i32,
    flags: u32,
) -> i32 {
    unsafe { DwmSetIconicThumbnail(window, bitmap, flags) }
}
