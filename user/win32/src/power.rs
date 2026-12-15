//! Simple-string requests and boot-captured ACPI system tables.
use crate::{Handle, SetLastError, arch, ntdll, process};
pub(crate) fn call(op: u64, arg: u64, value: u64, bytes: u64) -> Option<u32> {
    let status = unsafe {
        ntdll::invoke(
            deados_abi::POWER_REQUEST_SERVICE,
            op,
            arg,
            value,
            bytes,
            0,
            0,
        )
    };
    if status < 0 {
        unsafe {
            SetLastError(if status as u32 == 0xc0000225 {
                1168
            } else {
                crate::files::status_error(status)
            })
        };
        return None;
    }
    Some(status as u32)
}
#[repr(C)]
pub struct Reason {
    version: u32,
    flags: u32,
    simple: *const u16,
    rest: [usize; if cfg!(target_pointer_width = "64") {
        2
    } else {
        3
    }],
}
const _: () = {
    assert!(size_of::<Reason>() == if size_of::<usize>() == 8 { 32 } else { 24 });
    assert!(core::mem::offset_of!(Reason, simple) == 8);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PowerCreateRequest(reason: *const Reason) -> Handle {
    if reason.is_null() || unsafe { (*reason).version != 0 || (*reason).flags != 1 } {
        unsafe { SetLastError(87) };
        return usize::MAX;
    }
    let text = unsafe { (*reason).simple };
    if text.is_null() {
        unsafe { SetLastError(87) };
        return usize::MAX;
    }
    let Some(value) = (unsafe { process::units(text, 127) }) else {
        unsafe { SetLastError(87) };
        return usize::MAX;
    };
    call(0, text as u64, value.len() as u64, 0).map_or(usize::MAX, |h| h as usize)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PowerSetRequest(handle: Handle, kind: u32) -> i32 {
    call(1, arch::signed(handle), u64::from(kind), 0).is_some() as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PowerClearRequest(handle: Handle, kind: u32) -> i32 {
    call(2, arch::signed(handle), u64::from(kind), 0).is_some() as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemFirmwareTable(
    provider: u32,
    id: u32,
    out: *mut u8,
    len: u32,
) -> u32 {
    if provider != u32::from_be_bytes(*b"ACPI") {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Some(bytes) = call(3, u64::from(id), out as u64, u64::from(len)) else {
        return 0;
    };
    if !out.is_null() && len < bytes {
        unsafe { SetLastError(122) }
    }
    bytes
}

/// This installation has no battery provider. Use the documented desktop
/// fallback when the firmware supplies no usable profile.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PowerDeterminePlatformRoleEx(version: u32) -> u32 {
    match call(5, 0, 0, 0) {
        Some(8) if version < 2 => 2,
        Some(role @ 1..=8) => role,
        _ => 1,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CallNtPowerInformation(
    level: u32,
    input: *const u8,
    input_bytes: u32,
    output: *mut u8,
    output_bytes: u32,
) -> i32 {
    const INVALID: i32 = 0xc000000du32 as i32;
    const SHORT: i32 = 0xc0000023u32 as i32;
    const UNSUPPORTED: i32 = 0xc00000bbu32 as i32;
    if level != 16 {
        return UNSUPPORTED;
    }
    if !input.is_null() || input_bytes != 0 || output.is_null() || output_bytes == 0 {
        return INVALID;
    }
    if output_bytes < 4 {
        return SHORT;
    }
    let status = unsafe { ntdll::invoke(deados_abi::POWER_REQUEST_SERVICE, 4, 0, 0, 0, 0, 0) };
    if status < 0 {
        return status;
    }
    unsafe { output.cast::<u32>().write_unaligned(status as u32) };
    0
}
