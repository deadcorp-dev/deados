//! The installed US keyboard layout has no IME or associated contexts.
use crate::Handle;
use core::ffi::c_void;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetContext(_: Handle) -> Handle {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmAssociateContext(_: Handle, _: Handle) -> Handle {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmReleaseContext(_: Handle, _: Handle) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetIMEFileNameA(_: Handle, _: *mut u8, _: u32) -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetCandidateListW(
    _: Handle,
    _: u32,
    _: *mut c_void,
    _: u32,
) -> u32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetCompositionStringW(
    _: Handle,
    _: u32,
    _: *mut c_void,
    _: u32,
) -> i32 {
    -1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmNotifyIME(_: Handle, _: u32, _: u32, _: u32) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCompositionWindow(_: Handle, _: *const c_void) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCandidateWindow(_: Handle, _: *const c_void) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCompositionStringW(
    _: Handle,
    _: u32,
    _: *const c_void,
    _: u32,
    _: *const c_void,
    _: u32,
) -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmAssociateContextEx(
    window: Handle,
    _context: Handle,
    flags: u32,
) -> i32 {
    let error = if unsafe { crate::geometry::IsWindow(window) } == 0 {
        1400
    } else if flags & !7 != 0 {
        87
    } else {
        50
    };
    unsafe { crate::SetLastError(error) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetCompositionStringA(
    context: Handle,
    index: u32,
    buffer: *mut c_void,
    bytes: u32,
) -> i32 {
    unsafe { ImmGetCompositionStringW(context, index, buffer, bytes) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCompositionStringA(
    context: Handle,
    index: u32,
    composition: *const c_void,
    length: u32,
    reading: *const c_void,
    reading_length: u32,
) -> i32 {
    unsafe {
        ImmSetCompositionStringW(context, index, composition, length, reading, reading_length)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetDefaultIMEWnd(_window: Handle) -> Handle {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetConversionStatus(
    _context: Handle,
    _conversion: *mut u32,
    _sentence: *mut u32,
) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetOpenStatus(_context: Handle, _open: i32) -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetOpenStatus(_context: Handle) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetVirtualKey(_window: Handle) -> u32 {
    0xe5
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetCandidateListA(
    context: Handle,
    index: u32,
    out: *mut c_void,
    bytes: u32,
) -> u32 {
    // No context is attached to the US layout, so no encoded list is returned.
    unsafe { ImmGetCandidateListW(context, index, out, bytes) }
}

// No installed input method. An empty description leaves the caller's
// text untouched. There is no composition font or IME capability mask.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetDescriptionW(_: Handle, _: *mut u16, _: u32) -> u32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetProperty(_: Handle, _: u32) -> u32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetCompositionFontW(_: Handle, _: *mut c_void) -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCompositionFontA(_: Handle, _: *const c_void) -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetCompositionFontW(_: Handle, _: *const c_void) -> i32 {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmCreateContext() -> Handle {
    unsafe { crate::SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmDestroyContext(_ctx: Handle) -> i32 {
    unsafe { crate::SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmGetCandidateListCountW(_ctx: Handle, _count: *mut u32) -> u32 {
    unsafe { crate::SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImmSetConversionStatus(_ctx: Handle, _mode: u32, _sentence: u32) -> i32 {
    unsafe { crate::SetLastError(6) };
    0
}
