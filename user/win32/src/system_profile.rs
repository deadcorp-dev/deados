//! Queries for the desktop's single processor group, firmware and UTC clock.
use crate::{FileTime, SetLastError, arch};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize) {
    unsafe {
        low.write(arch::teb_word(arch::offsets::TEB_STACK_LIMIT));
        high.write(arch::teb_word(arch::offsets::TEB_STACK_BASE));
    }
}

// This platform has no processor hot-plug slots.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMaximumProcessorGroupCount() -> u16 {
    unsafe { crate::GetActiveProcessorGroupCount() }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMaximumProcessorCount(group: u16) -> u32 {
    unsafe { crate::GetActiveProcessorCount(group) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFirmwareType(out: *mut u32) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    // FIRMWARE_TYPE (winnt.h) describes the active boot path.
    let Some(kind) = crate::power::call(6, 0, 0, 0) else {
        return 0;
    };
    unsafe { out.write(kind) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LocalFileTimeToFileTime(
    local: *const FileTime,
    utc: *mut FileTime,
) -> i32 {
    // Both conversions have zero bias in the current UTC time provider.
    unsafe { crate::time::FileTimeToLocalFileTime(local, utc) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SleepEx(delay: u32, alertable: i32) -> u32 {
    if alertable == 0 {
        unsafe { crate::Sleep(delay) };
        return 0;
    }
    let status = unsafe { crate::WaitForSingleObjectEx(crate::GetCurrentProcess(), delay, 1) };
    if status == 0x102 {
        if delay == 0 {
            unsafe { crate::Sleep(0) };
        }
        0
    } else {
        status
    }
}

unsafe fn computer<T: From<u8>>(kind: u32, out: *mut T, len: *mut u32, short: u32) -> i32 {
    if kind >= 8 || len.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    // No domain membership or virtual cluster name.
    let name = if kind % 4 == 2 {
        &[][..]
    } else {
        crate::winsock::COMPUTER
    };
    let size = name.len() as u32;
    if unsafe { len.read() } <= size {
        unsafe {
            len.write(size + 1);
            SetLastError(short);
        }
        return 0;
    }
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    for (i, c) in name.iter().copied().chain([0]).enumerate() {
        let c = if kind % 4 == 0 {
            c.to_ascii_uppercase()
        } else {
            c
        };
        unsafe {
            out.add(i).write(T::from(c));
        }
    }
    unsafe { len.write(size) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetComputerNameExW(kind: u32, out: *mut u16, len: *mut u32) -> i32 {
    unsafe { computer(kind, out, len, 234) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetComputerNameW(out: *mut u16, len: *mut u32) -> i32 {
    unsafe { computer(0, out, len, 111) }
}

/// SHLWAPI OS feature queries on the NT 10 workstation profile. Windows
/// build 26100 reports NT4-or-greater and XP-or-greater as true despite
/// the legacy IsOS table. No domain, server or Terminal Services features.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn IsOS(feature: u32) -> i32 {
    match feature {
        1 | 3 | 7 | 18 | 20 => 1,
        30 => i32::from(cfg!(target_pointer_width = "32")),
        _ => 0,
    }
}

// The BIOS desktop profile has no system sleep transition provider.
// Do not issue a subscription token that can never receive an event.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterSuspendResumeNotification(
    recipient: crate::Handle,
    flags: u32,
) -> crate::Handle {
    let code = if recipient == 0 || !matches!(flags, 0 | 2) { 87 } else { 50 };
    unsafe { SetLastError(code) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterSuspendResumeNotification(_token: crate::Handle) -> i32 {
    unsafe { SetLastError(6) };
    0
}

// The stack grower does not reserve a recoverable overflow region.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadStackGuarantee(bytes: *mut u32) -> i32 {
    if bytes.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if unsafe { bytes.read() } == 0 {
        return 1;
    }
    unsafe { SetLastError(50) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetComputerNameExA(kind: u32, out: *mut u8, len: *mut u32) -> i32 {
    unsafe { computer(kind, out, len, 234) }
}
// No memory-pressure event source. Do not hand out an unsignallable handle.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateMemoryResourceNotification(kind: u32) -> crate::Handle {
    unsafe { SetLastError(if kind > 1 { 87 } else { 50 }) }
    0
}
