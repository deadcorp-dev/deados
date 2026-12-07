//! Gregorian calendar arithmetic for the documented FILETIME/SYSTEMTIME ABI.
//! FILETIME counts 100 ns units since 1601-01-01. Leap seconds are not encoded.
#![no_std]
use deados_abi::SystemTime;
pub const SECOND: u64 = 10_000_000;
const DAY: u64 = 86_400 * SECOND;
pub const fn leap(year: u16) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}
pub fn month_days(year: u16, month: u16) -> Option<u16> {
    Some(match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap(year) {
                29
            } else {
                28
            }
        }
        _ => return None,
    })
}
fn days_before_year(year: u16) -> u64 {
    let previous = u64::from(year - 1);
    previous * 365 + previous / 4 - previous / 100 + previous / 400
}
pub fn encode(time: &SystemTime) -> Option<u64> {
    if time.year < 1601
        || time.year > 30828
        || time.day == 0
        || time.day > month_days(time.year, time.month)?
        || time.hour > 23
        || time.minute > 59
        || time.second > 59
        || time.milliseconds > 999
    {
        return None;
    }
    let mut days = days_before_year(time.year) - days_before_year(1601);
    for month in 1..time.month {
        days += u64::from(month_days(time.year, month)?);
    }
    days += u64::from(time.day - 1);
    let value = days.checked_mul(DAY)?
        + (u64::from(time.hour) * 3600 + u64::from(time.minute) * 60 + u64::from(time.second))
            * SECOND
        + u64::from(time.milliseconds) * 10_000;
    (value <= i64::MAX as u64).then_some(value)
}
pub fn decode(value: u64) -> Option<SystemTime> {
    if value > i64::MAX as u64 {
        return None;
    }
    let epoch = days_before_year(1601);
    let days = value / DAY;
    // Binary search avoids a year-by-year walk for arbitrary valid FILETIMEs.
    let (mut low, mut high) = (1601u16, 30829u16);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if days_before_year(middle) - epoch <= days {
            low = middle;
        } else {
            high = middle;
        }
    }
    let mut remainder = days - (days_before_year(low) - epoch);
    let mut month = 1;
    while remainder >= u64::from(month_days(low, month)?) {
        remainder -= u64::from(month_days(low, month)?);
        month += 1;
    }
    let seconds = (value % DAY) / SECOND;
    Some(SystemTime {
        year: low,
        month,
        day: remainder as u16 + 1,
        weekday: ((days + 1) % 7) as u16,
        hour: (seconds / 3600) as u16,
        minute: (seconds / 60 % 60) as u16,
        second: (seconds % 60) as u16,
        milliseconds: ((value % SECOND) / 10_000) as u16,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn epoch_unix_epoch_and_signed_limit() {
        let first = decode(0).unwrap();
        assert_eq!(
            (first.year, first.month, first.day, first.weekday),
            (1601, 1, 1, 1)
        );
        let unix = decode(116_444_736_000_000_000).unwrap();
        assert_eq!(
            (unix.year, unix.month, unix.day, unix.weekday),
            (1970, 1, 1, 4)
        );
        let last = decode(i64::MAX as u64).unwrap();
        assert_eq!(
            (
                last.year,
                last.month,
                last.day,
                last.hour,
                last.minute,
                last.second,
                last.milliseconds
            ),
            (30828, 9, 14, 2, 48, 5, 477)
        );
        assert_eq!(encode(&last), Some(i64::MAX as u64 / 10_000 * 10_000));
        assert!(decode(1 << 63).is_none());
    }
    #[test]
    fn every_day_in_a_gregorian_cycle_roundtrips_with_correct_weekday() {
        for day in 0..146097 {
            let value = day * DAY + 863_999_990_000;
            let time = decode(value).unwrap();
            assert_eq!(encode(&time), Some(value));
            assert_eq!(time.weekday, ((day + 1) % 7) as u16);
        }
    }
    #[test]
    fn rejects_invalid_dates_and_ignores_input_weekday() {
        let mut time = SystemTime {
            year: 2000,
            month: 2,
            day: 29,
            weekday: 99,
            ..SystemTime::default()
        };
        assert!(encode(&time).is_some());
        time.year = 1900;
        assert!(encode(&time).is_none());
        time.year = 2000;
        time.milliseconds = 1000;
        assert!(encode(&time).is_none());
        time.milliseconds = 0;
        time.second = 60;
        assert!(encode(&time).is_none());
        time.second = 0;
        time.year = u16::MAX;
        assert!(encode(&time).is_none());
    }
}
