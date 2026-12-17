//! National language services for the installed en-US and invariant locales.
pub(crate) mod codepage;
mod collation;
mod locale_info;
mod named;
mod selection;
mod decimal;
mod fold;
pub use named::*;
mod string_type;

pub use codepage::{MultiByteToWideChar, WideCharToMultiByte};
pub use collation::{CompareStringA, CompareStringW, lstrcmpA, lstrcmpW, lstrcmpiA, lstrcmpiW};
pub use locale_info::{GetLocaleInfoA, GetLocaleInfoW};
pub use string_type::{GetStringTypeA, GetStringTypeExA, GetStringTypeExW, GetStringTypeW};

use crate::{GetLocalTime, SetLastError, SystemTime};
use core::ptr;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Locale {
    EnglishUs,
    Invariant,
}

impl Locale {
    fn resolve(lcid: u32) -> Result<Self, u32> {
        match lcid {
            0 | 0x9 | 0x400 | 0x409 | 0x800 | 0xc00 | 0x1000 => Ok(Self::EnglishUs),
            0x7f => Ok(Self::Invariant),
            _ => Err(87),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetACP() -> u32 {
    codepage::ACP
}

const US_TIME: &str = "h:mm:ss tt";
const INVARIANT_TIME: &str = "HH:mm:ss";

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
struct Sink {
    output: *mut u16,
    length: usize,
}
impl Sink {
    fn unit(&mut self, value: u16) {
        if !self.output.is_null() {
            unsafe { self.output.add(self.length).write(value) };
        }
        self.length += 1;
    }
    fn ascii(&mut self, value: &str) {
        for byte in value.bytes() {
            self.unit(u16::from(byte));
        }
    }
    fn number(&mut self, mut value: u16, width: usize) {
        let mut digits = [0u16; 5];
        let mut count = 0;
        loop {
            digits[count] = 48 + value % 10;
            value /= 10;
            count += 1;
            if value == 0 {
                break;
            }
        }
        for _ in count..width {
            self.unit(48);
        }
        for digit in digits[..count].iter().rev() {
            self.unit(*digit);
        }
    }
}
fn render(
    sink: &mut Sink,
    picture: &[u16],
    time: &SystemTime,
    date: bool,
    force24: bool,
) -> Result<(), u32> {
    let mut at = 0;
    let mut quoted = false;
    while at < picture.len() {
        let ch = picture[at];
        if ch == 39 {
            at += 1;
            if picture.get(at) == Some(&39) {
                sink.unit(39);
                at += 1;
            } else {
                quoted = !quoted;
            }
            continue;
        }
        if quoted {
            sink.unit(ch);
            at += 1;
            continue;
        }
        let start = at;
        while at < picture.len() && picture[at] == ch {
            at += 1;
        }
        let count = at - start;
        match (date, ch) {
            (true, 100) if count <= 2 => sink.number(time.day, count),
            (true, 100) => {
                let name = DAYS[time.weekday as usize];
                sink.ascii(if count == 3 { &name[..3] } else { name });
            }
            (true, 77) if count <= 2 => sink.number(time.month, count),
            (true, 77) => {
                let name = MONTHS[time.month as usize - 1];
                sink.ascii(if count == 3 { &name[..3] } else { name });
            }
            (true, 121) if count <= 2 => sink.number(time.year % 100, count),
            (true, 121) if count >= 4 => sink.number(time.year, 4),
            (true, 121) => return Err(50), // undocumented three-letter year picture
            (true, 103) => sink.ascii("A.D."),
            (false, 104 | 72) => {
                let hour = if ch == 72 || force24 {
                    time.hour
                } else {
                    (time.hour + 11) % 12 + 1
                };
                sink.number(hour, count.min(2));
            }
            (false, 109) => sink.number(time.minute, count.min(2)),
            (false, 115) => sink.number(time.second, count.min(2)),
            (false, 116) => {
                let marker = if time.hour < 12 { "AM" } else { "PM" };
                sink.ascii(if count == 1 { &marker[..1] } else { marker });
            }
            _ => {
                for &unit in &picture[start..at] {
                    sink.unit(unit);
                }
            }
        }
    }
    Ok(())
}
unsafe fn format(
    locale: u32,
    flags: u32,
    input: *const SystemTime,
    picture: *const u16,
    output: *mut u16,
    capacity: i32,
    date: bool,
) -> Result<i32, u32> {
    if capacity < 0 {
        return Err(87);
    }
    let invariant = locale == 0x7f;
    if !matches!(locale, 0x409 | 0x400 | 0x800 | 0x7f) {
        return Err(if locale > 0xffff || locale == 0 {
            87
        } else {
            50
        });
    }
    let options = flags & !0x80000000; // no user overrides exist in this profile
    if !picture.is_null() && flags & 0x80000000 != 0 {
        return Err(1004);
    }
    let known = if date { 0xff } else { 15 };
    if options & !known != 0 {
        return Err(1004);
    }
    if date {
        if (options & (1 | 2 | 8 | 0x80)).count_ones() > 1 || (!picture.is_null() && options != 0) {
            return Err(1004);
        }
        if options & (4 | 0x10 | 0x20 | 0x40) != 0 {
            return Err(50);
        }
    } else if options & 7 != 0 {
        return Err(50);
    }
    let mut time = SystemTime::default();
    if input.is_null() {
        unsafe { GetLocalTime(&mut time) };
    } else {
        time = unsafe { ptr::read_unaligned(input) };
    }
    if date {
        if time.year == 0 || time.year > 9999 {
            return Err(87);
        }
        if time.year < 1601 {
            return Err(50);
        }
        // Date formatting ignores time-of-day fields and recomputes weekday.
        let date_only = SystemTime {
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
            ..time
        };
        let encoded = deados_time::encode(&date_only).ok_or(87u32)?;
        time.weekday = deados_time::decode(encoded).ok_or(87u32)?.weekday;
    } else if time.hour > 23 || time.minute > 59 || time.second > 59 || time.milliseconds > 999 {
        return Err(87);
    }
    let default = if date {
        match options {
            2 => "dddd, MMMM d, yyyy",
            8 => "MMMM yyyy",
            0x80 => "MMMM d",
            _ if invariant => "MM/dd/yyyy",
            _ => "M/d/yyyy",
        }
    } else if invariant {
        INVARIANT_TIME
    } else {
        US_TIME
    };
    let mut default_wide = [0u16; 32];
    for (out, byte) in default_wide.iter_mut().zip(default.bytes()) {
        *out = u16::from(byte);
    }
    let picture = if picture.is_null() {
        &default_wide[..default.len()]
    } else {
        unsafe { crate::process::units(picture, 2048) }.ok_or(87u32)?
    };
    let mut sink = Sink {
        output: ptr::null_mut(),
        length: 0,
    };
    render(&mut sink, picture, &time, date, options & 8 != 0)?;
    let required = sink.length + 1;
    if capacity == 0 {
        return Ok(required as i32);
    }
    if (capacity as usize) < required || output.is_null() {
        return Err(122);
    }
    sink = Sink { output, length: 0 };
    render(&mut sink, picture, &time, date, options & 8 != 0)?;
    sink.unit(0);
    Ok(required as i32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDateFormatW(
    locale: u32,
    flags: u32,
    input: *const SystemTime,
    picture: *const u16,
    output: *mut u16,
    capacity: i32,
) -> i32 {
    match unsafe { format(locale, flags, input, picture, output, capacity, true) } {
        Ok(length) => length,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTimeFormatW(
    locale: u32,
    flags: u32,
    input: *const SystemTime,
    picture: *const u16,
    output: *mut u16,
    capacity: i32,
) -> i32 {
    match unsafe { format(locale, flags, input, picture, output, capacity, false) } {
        Ok(length) => length,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumCalendarInfoA(
    callback: Option<unsafe extern "system" fn(*mut u8) -> i32>,
    locale: u32,
    calendar: u32,
    kind: u32,
) -> i32 {
    let Some(call) = callback else {
        unsafe { SetLastError(87) };
        return 0;
    };
    if !matches!(calendar, 1 | u32::MAX) || !matches!(locale, 0x409 | 0x400 | 0x800 | 0x7f) {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut buf = [0; 128];
    let item = match kind & !0x80000000 {
        1 => {
            buf[0] = b'1';
            0
        }
        2 => {
            buf[..18].copy_from_slice(b"Gregorian Calendar");
            0
        }
        5 => 0x1f,
        6 => 0x20,
        k @ 7..=32 => k + 0x23,
        k @ 34..=45 => k + 0x22,
        _ => {
            unsafe { SetLastError(1004) };
            return 0;
        }
    };
    if item != 0 && unsafe { GetLocaleInfoA(locale, item, buf.as_mut_ptr(), 128) } == 0 {
        return 0;
    }
    unsafe { call(buf.as_mut_ptr()) };
    1
}
