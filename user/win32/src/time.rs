//! UTC PC clock, calibrated performance counter and Gregorian conversions.
//! The current machine profile has no daylight-saving transitions or UTC bias.
use crate::{FileTime, SetLastError, SystemTime};
use core::ptr;
fn clock(operation: u64) -> u64 {
    unsafe { crate::arch::service(deados_abi::CLOCK_SERVICE, &[operation]) }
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
// This machine has no suspend state. Both interrupt clocks advance
// from the same calibrated boot epoch, independently of wall time.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryInterruptTimePrecise(output: *mut u64) {
    if output.is_null() {
        unsafe { SetLastError(87) };
        return;
    }
    let frequency = clock(2);
    let elapsed = u128::from(clock(1)) * u128::from(deados_time::SECOND) / u128::from(frequency);
    unsafe { output.write_unaligned(elapsed as u64) };
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryUnbiasedInterruptTimePrecise(output: *mut u64) {
    unsafe { QueryInterruptTimePrecise(output) };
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
pub use deados_bindings::{DynamicTimeZoneInformation, TimeZoneInformation};

const UTC_NAME: [u16; 27] = crate::wide("Coordinated Universal Time\0");
const UTC_KEY: [u16; 4] = crate::wide("UTC\0");
const TIME_ZONE_ID_UNKNOWN: u32 = 0;

/// Windows reports a write access violation for a null time-zone output.
/// Use the exception dispatcher rather than dereferencing a null Rust pointer.
fn null_zone_output() -> u32 {
    let details = [1usize, 0];
    unsafe { crate::RaiseException(0xc0000005, 0, 2, details.as_ptr()) };
    u32::MAX
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTimeZoneInformation(output: *mut TimeZoneInformation) -> u32 {
    if output.is_null() {
        return null_zone_output();
    }
    // Zero biases and transition dates describe the fixed UTC clock.
    let mut name = [0; 32];
    name[..UTC_NAME.len()].copy_from_slice(&UTC_NAME);
    let value = TimeZoneInformation {
        bias: 0,
        standard_name: name,
        standard_date: Default::default(),
        standard_bias: 0,
        daylight_name: name,
        daylight_date: Default::default(),
        daylight_bias: 0,
    };
    unsafe { output.write_unaligned(value) };
    TIME_ZONE_ID_UNKNOWN
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDynamicTimeZoneInformation(
    output: *mut DynamicTimeZoneInformation,
) -> u32 {
    if output.is_null() {
        return null_zone_output();
    }
    let mut key = [0; 128];
    key[..UTC_KEY.len()].copy_from_slice(&UTC_KEY);
    // NT 10 build 26100 writes the two display names through the NUL,
    // leaving their tails and the three trailing padding bytes untouched.
    // The output may be unaligned, so never form references into it.
    unsafe {
        (&raw mut (*output).bias).write_unaligned(0);
        (&raw mut (*output).standard_name)
            .cast::<[u16; 27]>()
            .write_unaligned(UTC_NAME);
        (&raw mut (*output).standard_date).write_unaligned(Default::default());
        (&raw mut (*output).standard_bias).write_unaligned(0);
        (&raw mut (*output).daylight_name)
            .cast::<[u16; 27]>()
            .write_unaligned(UTC_NAME);
        (&raw mut (*output).daylight_date).write_unaligned(Default::default());
        (&raw mut (*output).daylight_bias).write_unaligned(0);
        (&raw mut (*output).time_zone_key_name).write_unaligned(key);
        (&raw mut (*output).dynamic_daylight_time_disabled).write(0);
    }
    TIME_ZONE_ID_UNKNOWN
}

// The clock already computes FILETIME directly from the calibrated TSC
// on every call, without rounding to the scheduler interval.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemTimePreciseAsFileTime(output: *mut FileTime) {
    unsafe { GetSystemTimeAsFileTime(output) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTimeZoneInformationForYear(
    _: u16,
    zone: *const DynamicTimeZoneInformation,
    out: *mut TimeZoneInformation,
) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if !zone.is_null() {
        let key = unsafe { (&raw const (*zone).time_zone_key_name).read_unaligned() };
        if !key.starts_with(&UTC_KEY) {
            unsafe { SetLastError(50) };
            return 0;
        }
    }
    unsafe { GetTimeZoneInformation(out) };
    1
}
