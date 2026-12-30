//! Win32 diagnostic messages over the installed system debug sink.
use crate::{legacy_strings, ntdll::invoke};
use deados_abi::{DEBUG_STRING_SERVICE, DEBUG_STRING_UNITS};

fn emit<T: PartialEq + Default>(message: &[T]) {
    let end = message
        .iter()
        .position(|unit| *unit == T::default())
        .unwrap_or(message.len());
    if end != 0 {
        unsafe {
            invoke(
                DEBUG_STRING_SERVICE,
                message.as_ptr() as u64,
                end as u64,
                size_of::<T>() as u64,
                0,
                0,
                0,
            );
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OutputDebugStringA(text: *const u8) {
    let mut buffer = [0u8; DEBUG_STRING_UNITS + 1];
    if !unsafe { legacy_strings::lstrcpynA(buffer.as_mut_ptr(), text, buffer.len() as i32) }
        .is_null()
    {
        emit(&buffer);
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OutputDebugStringW(text: *const u16) {
    let mut buffer = [0u16; DEBUG_STRING_UNITS + 1];
    if !unsafe { legacy_strings::lstrcpynW(buffer.as_mut_ptr(), text, buffer.len() as i32) }
        .is_null()
    {
        emit(&buffer);
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsDebuggerPresent() -> i32 {
    // PEB.BeingDebugged occupies the third byte on both PE machines.
    i32::from(unsafe { crate::arch::peb().add(2).read_volatile() } != 0)
}

// The debug sink has no process attachment or debug event facility.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DebugActiveProcess(_pid: u32) -> i32 {
    unsafe { crate::SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DebugActiveProcessStop(_pid: u32) -> i32 {
    unsafe { crate::SetLastError(50) };
    0
}
