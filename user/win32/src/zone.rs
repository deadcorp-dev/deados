//! Gregorian UTC and explicit TIME_ZONE_INFORMATION transition rules.
use crate::*;
use deados_time::{SECOND, decode, encode};

fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}

fn shift(value: u64, minutes: i64) -> Option<u64> {
    value.checked_add_signed(minutes.checked_mul(60 * SECOND as i64)?)
}

// A zero year denotes the nth weekday, where 5 means the last.
fn transition(t: deados_bindings::SystemTime, year: u16) -> Option<u64> {
    let mut rule = SystemTime {
        year: t.year,
        month: t.month,
        weekday: t.day_of_week,
        day: t.day,
        hour: t.hour,
        minute: t.minute,
        second: t.second,
        milliseconds: t.milliseconds,
    };
    if rule.year == 0 {
        let nth = rule.day;
        if !(1..=5).contains(&nth) || rule.weekday > 6 {
            return None;
        }
        rule.year = year;
        rule.day = 1;
        let first = decode(encode(&rule)?)?.weekday;
        rule.day += (7 + rule.weekday - first) % 7 + 7 * (nth - 1);
        if nth == 5 && encode(&rule).is_none() {
            rule.day -= 7;
        }
    }
    encode(&rule)
}

fn convert(
    zone: Option<&TimeZoneInformation>,
    input: SystemTime,
    local: bool,
) -> Option<SystemTime> {
    let value = encode(&input)?;
    let Some(z) = zone else { return decode(value) };
    let bias = i64::from(z.bias);
    if z.daylight_date.month == 0 && z.standard_date.month == 0 {
        return decode(shift(value, if local { -bias } else { bias })?);
    }
    let std = bias + i64::from(z.standard_bias);
    let dst = bias + i64::from(z.daylight_bias);
    let year = if local {
        decode(shift(value, -std)?)?.year
    } else {
        input.year
    };
    let spring = transition(z.daylight_date, year)?;
    let fall = transition(z.standard_date, year)?;
    let (start, end) = if local {
        (shift(spring, std)?, shift(fall, dst)?)
    } else {
        // Ambiguous and skipped local times use the daylight bias.
        (
            shift(spring, (std - dst).min(0))?,
            shift(fall, (dst - std).max(0))?,
        )
    };
    let daylight = if start <= end {
        value >= start && value < end
    } else {
        value >= start || value < end
    };
    let offset = if daylight { dst } else { std };
    decode(shift(value, if local { -offset } else { offset })?)
}
unsafe fn apply(
    zone: *const TimeZoneInformation,
    input: *const SystemTime,
    output: *mut SystemTime,
    local: bool,
) -> i32 {
    if input.is_null() || output.is_null() {
        return fail(87);
    }
    let Some(result) = convert(
        unsafe { zone.as_ref() },
        unsafe { input.read_unaligned() },
        local,
    ) else {
        return fail(87);
    };
    unsafe { output.write_unaligned(result) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SystemTimeToTzSpecificLocalTime(
    zone: *const deados_bindings::TimeZoneInformation,
    input: *const SystemTime,
    output: *mut SystemTime,
) -> i32 {
    unsafe { apply(zone, input, output, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TzSpecificLocalTimeToSystemTime(
    zone: *const deados_bindings::TimeZoneInformation,
    input: *const SystemTime,
    output: *mut SystemTime,
) -> i32 {
    unsafe { apply(zone, input, output, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetLocalTime(input: *const SystemTime) -> i32 {
    if input.is_null() || encode(&unsafe { input.read_unaligned() }).is_none() {
        return fail(87);
    }
    // No token in the current desktop profile has SeSystemtimePrivilege.
    fail(1314)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Beep(frequency: u32, duration: u32) -> i32 {
    if !(37..=32767).contains(&frequency) {
        return fail(87);
    }
    if native(abi::ALERT_TONE, frequency as u64, duration as u64, 0) != 1 {
        return fail(50);
    }
    let mut left = duration;
    while left != 0 {
        let wait = left.min(0x7fff_ffff);
        unsafe { Sleep(wait) };
        left -= wait;
    }
    1
}
