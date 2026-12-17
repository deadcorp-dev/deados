//! UI Automation is separate from the MSAA provider. No UIA host is registered.
use crate::Handle;
use core::{ffi::c_void, ptr};
use deados_bindings::oleaut32::Variant;
const E_NOTIMPL: i32 = 0x80004001u32 as i32;
unsafe fn unavailable(result: *mut *mut c_void) -> i32 {
    if result.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe { result.write(ptr::null_mut()) };
    E_NOTIMPL
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaHostProviderFromHwnd(
    _window: Handle,
    provider: *mut *mut c_void,
) -> i32 {
    unsafe { unavailable(provider) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaGetReservedMixedAttributeValue(out: *mut *mut c_void) -> i32 {
    unsafe { unavailable(out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaGetReservedNotSupportedValue(out: *mut *mut c_void) -> i32 {
    unsafe { unavailable(out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaLookupId(_kind: i32, _guid: *const c_void) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaRaiseAutomationEvent(_provider: *mut c_void, _id: i32) -> i32 {
    E_NOTIMPL
}
#[cfg(target_pointer_width = "64")]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaRaiseAutomationPropertyChangedEvent(
    _provider: *mut c_void,
    _id: i32,
    _old: Variant,
    _new: Variant,
) -> i32 {
    E_NOTIMPL
}
// i386 stdcall passes each VARIANT by value in four stack words. Use the
// words directly so LLVM and rustc agree on the decorated @40 symbol.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Variant>() == 16);
#[cfg(target_pointer_width = "32")]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaRaiseAutomationPropertyChangedEvent(
    _provider: *mut c_void,
    _id: i32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
) -> i32 {
    E_NOTIMPL
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaReturnRawElementProvider(
    _window: Handle,
    _w: usize,
    _l: isize,
    _provider: *mut c_void,
) -> isize {
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UiaRaiseStructureChangedEvent(
    _provider: *mut c_void,
    _kind: i32,
    _runtime_id: *const i32,
    _length: i32,
) -> i32 {
    E_NOTIMPL
}
