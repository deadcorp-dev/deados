//! UTC PC clock, calibrated performance counter and Gregorian conversions.
//! The current machine profile has no daylight-saving transitions or UTC bias.
use crate::{FileTime, SetLastError, SystemTime};
use core::{arch::asm, ptr};
fn clock(operation: u64) -> u64 {
    let result: u64;
    unsafe {
        asm!("syscall",inlateout("rax")deados_abi::CLOCK_SERVICE=>result,in("r10")operation,
             lateout("rcx")_,lateout("r11")_,options(nostack));
    }
    result
}
fn split(value: u64) -> FileTime {
    FileTime {
        low: value as u32,
        high: (value >> 32) as u32,
    }
}
fn join(value: FileTime) -> u64 {
    u64::from(value.low) | (u64::from(value.high) << 32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTickCount() -> u32 {
    unsafe { crate::GetTickCount64() as u32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryPerformanceCounter(output: *mut i64) -> i32 {
    unsafe { query(output, 1) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryPerformanceFrequency(output: *mut i64) -> i32 {
    unsafe { query(output, 2) }
}
unsafe fn query(output: *mut i64, operation: u64) -> i32 {
    if output.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { ptr::write_unaligned(output, clock(operation) as i64) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemTimeAsFileTime(output: *mut FileTime) {
    if output.is_null() {
        unsafe { SetLastError(87) };
        return;
    }
    unsafe { ptr::write_unaligned(output, split(clock(0))) };
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FileTimeToSystemTime(
    input: *const FileTime,
    output: *mut SystemTime,
) -> i32 {
    unsafe {
        if !input.is_null() && !output.is_null() {
            if let Some(time) = deados_time::decode(join(ptr::read_unaligned(input))) {
                ptr::write_unaligned(output, time);
                return 1;
            }
        }
        SetLastError(87);
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SystemTimeToFileTime(
    input: *const SystemTime,
    output: *mut FileTime,
) -> i32 {
    unsafe {
        if !input.is_null() && !output.is_null() {
            let time = ptr::read_unaligned(input);
            // Public SYSTEMTIME conversion accepts the documented 1601..30827 range.
            if time.year <= 30827 {
                if let Some(value) = deados_time::encode(&time) {
                    ptr::write_unaligned(output, split(value));
                    return 1;
                }
            }
        }
        SetLastError(87);
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FileTimeToLocalFileTime(
    input: *const FileTime,
    output: *mut FileTime,
) -> i32 {
    unsafe {
        if !input.is_null() && !output.is_null() {
            let value = ptr::read_unaligned(input);
            if join(value) <= i64::MAX as u64 {
                ptr::write_unaligned(output, value);
                return 1;
            }
        }
        SetLastError(87);
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemTime(output: *mut SystemTime) {
    if let Some(value) = deados_time::decode(clock(0)) {
        if !output.is_null() {
            unsafe { ptr::write_unaligned(output, value) };
            return;
        }
    }
    unsafe { SetLastError(87) };
}
#[repr(C)]
pub struct TimeZoneInformation {
    pub bias: i32,
    pub standard_name: [u16; 32],
    pub standard_date: SystemTime,
    pub standard_bias: i32,
    pub daylight_name: [u16; 32],
    pub daylight_date: SystemTime,
    pub daylight_bias: i32,
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTimeZoneInformation(output: *mut TimeZoneInformation) -> u32 {
    if output.is_null() {
        unsafe { SetLastError(87) };
        return u32::MAX;
    }
    let mut value: TimeZoneInformation = unsafe { core::mem::zeroed() };
    value.standard_name[..3].copy_from_slice(&[85, 84, 67]);
    unsafe { ptr::write_unaligned(output, value) };
    0 // TIME_ZONE_ID_UNKNOWN: UTC profile has no daylight-saving transition.
}
